//! Plan registry and execution lifecycle (`docs/CLEANUP.md`, "Estados y
//! concurrencia").
//!
//! - Plans are built only from ids of a finished scan session, resolved and
//!   authorized here. One plan is current at a time; a new one supersedes it.
//! - Consuming a plan is atomic: the file-system gate is taken first, then,
//!   under the registry lock, the plan must be `Ready`, unexpired, belong to
//!   the current scan session and match its confirmation code. Only then does
//!   it become `Executing`. A second confirmation of the same plan fails.
//! - One execution at a time, never alongside a scan (shared `Gate`).
//! - Production can only simulate. Real deletion exists only in test builds,
//!   through a `DestructivePermit` bound to a fixture root.
//!
//! Lock order: the gate, then `registry`, then (inside `CandidateSource`) the
//! scan manager's own locks. The scan manager never calls into this module.

use std::collections::hash_map::RandomState;
use std::collections::{HashSet, VecDeque};
use std::hash::{BuildHasher, Hash, Hasher};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::executor::{self, Cancellation, Controls, ExecutionMode, ExecutionReport};
use super::executor::{ExecutionState, Mode};
use super::plan::{MAX_ID_LEN, MAX_PLAN_ITEMS, MAX_SELECTION, Plan, PlanItem, PlanPreview};
use super::plan::{PlanState, Rejected};
use super::policy::{self, BlockReason};
use super::port::CleanupPlatform;
use crate::activity::{Activity, Gate, Token};
use crate::scanner::{Found, ScanError, ScanManager, ScanPlatform};

/// Retired plan ids remembered, so a late request learns why its plan is gone.
const MAX_RETIRED: usize = 16;
/// Longest plan id or confirmation code accepted before comparing.
const MAX_TOKEN_LEN: usize = 64;

/// Where plans get their entries from: the scan manager in the app, a stub in
/// tests. Only ids cross this boundary.
pub trait CandidateSource: Send + Sync + 'static {
    fn current_session(&self) -> Option<String>;
    fn resolve(&self, session_id: &str, ids: &[String]) -> Result<Vec<Option<Found>>, ScanError>;
}

impl<P: ScanPlatform> CandidateSource for ScanManager<P> {
    fn current_session(&self) -> Option<String> {
        ScanManager::current_session(self)
    }

    fn resolve(&self, session_id: &str, ids: &[String]) -> Result<Vec<Option<Found>>, ScanError> {
        ScanManager::resolve(self, session_id, ids)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanupError {
    InvalidArgument,
    /// The scan session is unknown, replaced, or not the current one.
    StaleSession,
    /// The scan session has not finished yet.
    ScanInProgress,
    /// A scan holds the file-system gate.
    ScanRunning,
    /// Another execution is running.
    AlreadyRunning,
    /// No requested id passed the destructive policy.
    NothingAuthorized,
    UnknownPlan,
    PlanExpired,
    PlanConsumed,
    PlanInvalidated,
    PlanSuperseded,
    /// The confirmation does not belong to this plan.
    ConfirmationMismatch,
    /// No execution was started for this plan.
    NoExecution,
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Running,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionStatus {
    pub plan_id: String,
    pub mode: ExecutionMode,
    pub state: RunState,
    pub processed: u32,
    pub total: u32,
    /// Present once the execution has finished.
    pub report: Option<ExecutionReport>,
}

struct Run {
    plan_id: String,
    mode: ExecutionMode,
    total: u32,
    /// Accepted only while the executor has not settled the final state.
    cancel: Cancellation,
    processed: AtomicU32,
    /// Published once; `cancel` checks it under this lock, so a finished run
    /// never accepts a cancellation.
    outcome: Mutex<Option<RunOutcome>>,
}

enum RunOutcome {
    Finished(ExecutionReport),
    /// The worker panicked (unwind builds only; release aborts the process).
    Panicked,
}

#[derive(Default)]
struct Registry {
    plan: Option<Plan>,
    retired: VecDeque<(String, PlanState)>,
    run: Option<Arc<Run>>,
}

impl Registry {
    fn retire(&mut self, plan: &Plan) {
        if self.retired.len() >= MAX_RETIRED {
            self.retired.pop_front();
        }
        self.retired.push_back((plan.id.clone(), plan.state));
    }

    fn retire_current(&mut self) {
        if let Some(plan) = self.plan.take() {
            self.retire(&plan);
        }
    }

    /// Error explaining why `plan_id` names no current plan.
    fn gone(&self, plan_id: &str) -> CleanupError {
        self.retired
            .iter()
            .rev()
            .find(|(id, _)| id == plan_id)
            .map_or(CleanupError::UnknownPlan, |(_, state)| state_error(*state))
    }
}

fn state_error(state: PlanState) -> CleanupError {
    match state {
        PlanState::Ready => CleanupError::Internal,
        PlanState::Executing | PlanState::Executed => CleanupError::PlanConsumed,
        PlanState::Invalidated => CleanupError::PlanInvalidated,
        PlanState::Superseded => CleanupError::PlanSuperseded,
        PlanState::Expired => CleanupError::PlanExpired,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

fn bounded(token: &str) -> bool {
    !token.is_empty() && token.len() <= MAX_TOKEN_LEN
}

pub struct CleanupManager<P: CleanupPlatform, S: CandidateSource> {
    platform: Arc<P>,
    source: Arc<S>,
    gate: Arc<Gate>,
    registry: Arc<Mutex<Registry>>,
    sequence: AtomicU64,
}

impl<P: CleanupPlatform, S: CandidateSource> CleanupManager<P, S> {
    pub fn new(platform: P, source: Arc<S>, gate: Arc<Gate>) -> Self {
        Self {
            platform: Arc::new(platform),
            source,
            gate,
            registry: Arc::new(Mutex::new(Registry::default())),
            sequence: AtomicU64::new(0),
        }
    }

    /// Builds a plan from candidate ids of a finished session. Every id is
    /// resolved and authorized by the backend; nothing else is accepted.
    pub fn create_plan(
        &self,
        session_id: &str,
        ids: &[String],
    ) -> Result<PlanPreview, CleanupError> {
        if ids.is_empty() || ids.len() > MAX_SELECTION || !bounded(session_id) {
            return Err(CleanupError::InvalidArgument);
        }
        if self.gate.current() == Some(Activity::Cleanup) {
            return Err(CleanupError::AlreadyRunning);
        }

        let mut seen = HashSet::with_capacity(ids.len());
        let mut duplicates = 0u32;
        let mut unique = Vec::with_capacity(ids.len());
        let mut rejected = Vec::new();
        for id in ids {
            if !seen.insert(id.as_str()) {
                duplicates += 1;
            } else if id.is_empty() || id.len() > MAX_ID_LEN {
                rejected.push(Rejected {
                    candidate_id: truncate_id(id),
                    name: None,
                    reason: BlockReason::UnknownCandidate,
                });
            } else {
                unique.push(id.clone());
            }
        }

        let resolved = self
            .source
            .resolve(session_id, &unique)
            .map_err(scan_error)?;
        let mut items = Vec::with_capacity(unique.len().min(MAX_PLAN_ITEMS));
        let mut identities = HashSet::with_capacity(unique.len());
        for (id, found) in unique.into_iter().zip(resolved) {
            let Some(found) = found else {
                rejected.push(Rejected {
                    candidate_id: id,
                    name: None,
                    reason: BlockReason::UnknownCandidate,
                });
                continue;
            };
            let verdict = policy::evaluate(&policy::Facts::of(&found)).and_then(|rule| {
                PlanItem::new(id.clone(), &found, rule).ok_or(BlockReason::UnknownMetadata)
            });
            match verdict {
                Ok(item) if identities.insert(item.identity) => items.push(item),
                Ok(_) => duplicates += 1,
                Err(reason) => rejected.push(Rejected {
                    candidate_id: id,
                    name: Some(found.name.clone()),
                    reason,
                }),
            }
        }
        if items.is_empty() {
            return Err(CleanupError::NothingAuthorized);
        }

        let mut registry = lock(&self.registry);
        if let Some(current) = registry.plan.as_mut() {
            if current.state == PlanState::Executing {
                return Err(CleanupError::AlreadyRunning);
            }
            current.transition(PlanState::Superseded);
        }
        registry.retire_current();
        let (id, confirmation) = self.new_ids();
        let plan = Plan {
            id,
            session_id: session_id.to_owned(),
            confirmation,
            items: items.into(),
            rejected,
            duplicates,
            created: Instant::now(),
            created_at_ms: now_ms(),
            state: PlanState::Ready,
        };
        let preview = plan.preview();
        registry.plan = Some(plan);
        Ok(preview)
    }

    /// The current plan's preview (an expired plan reports itself expired).
    pub fn plan(&self, plan_id: &str) -> Result<PlanPreview, CleanupError> {
        if !bounded(plan_id) {
            return Err(CleanupError::UnknownPlan);
        }
        let mut registry = lock(&self.registry);
        let Some(plan) = registry.plan.as_mut().filter(|plan| plan.id == plan_id) else {
            return Err(registry.gone(plan_id));
        };
        plan.refresh(Instant::now());
        Ok(plan.preview())
    }

    /// Discards a plan that has not been consumed.
    pub fn invalidate(&self, plan_id: &str) -> Result<(), CleanupError> {
        if !bounded(plan_id) {
            return Err(CleanupError::UnknownPlan);
        }
        let mut registry = lock(&self.registry);
        let Some(plan) = registry.plan.as_mut().filter(|plan| plan.id == plan_id) else {
            return Err(registry.gone(plan_id));
        };
        plan.refresh(Instant::now());
        match plan.state {
            PlanState::Ready => {
                plan.transition(PlanState::Invalidated);
                registry.retire_current();
                Ok(())
            }
            PlanState::Expired => {
                registry.retire_current();
                Ok(())
            }
            state => Err(state_error(state)),
        }
    }

    /// Consumes the plan and revalidates every file without deleting
    /// anything, on a worker thread. The only execution production offers.
    pub fn simulate(
        &self,
        plan_id: &str,
        confirmation: &str,
    ) -> Result<ExecutionStatus, CleanupError> {
        let (token, plan) = self.consume(plan_id, confirmation)?;
        let run = Arc::new(Run {
            plan_id: plan.id.clone(),
            mode: ExecutionMode::Simulation,
            total: u32::try_from(plan.items.len()).unwrap_or(u32::MAX),
            cancel: Cancellation::new(),
            processed: AtomicU32::new(0),
            outcome: Mutex::new(None),
        });
        lock(&self.registry).run = Some(Arc::clone(&run));

        let platform = Arc::clone(&self.platform);
        let registry = Arc::clone(&self.registry);
        let worker = Arc::clone(&run);
        let spawned = thread::Builder::new()
            .name("woden-cleanup".to_owned())
            .spawn(move || {
                // Released last, after the outcome is published.
                let _token = token;
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    let controls = Controls {
                        cancel: &worker.cancel,
                        processed: &worker.processed,
                        clock_ms: &now_ms,
                    };
                    executor::execute(platform.as_ref(), &plan, Mode::Simulate, &controls)
                }));
                *lock(&worker.outcome) = Some(match result {
                    Ok(report) => RunOutcome::Finished(report),
                    Err(_) => RunOutcome::Panicked,
                });
                mark_executed(&registry, &worker.plan_id);
            });
        if spawned.is_err() {
            // The closure (and the gate token in it) was dropped.
            *lock(&run.outcome) = Some(RunOutcome::Panicked);
            mark_executed(&self.registry, &run.plan_id);
        }
        Ok(status_of(&run))
    }

    /// Real deletion inside a test fixture, synchronously. Absent from
    /// production builds.
    #[cfg(test)]
    pub fn execute_in_fixture(
        &self,
        plan_id: &str,
        confirmation: &str,
        permit: &super::port::DestructivePermit,
        journal: &mut dyn super::journal::Journal,
        cancel: &Cancellation,
    ) -> Result<ExecutionReport, CleanupError> {
        let (token, plan) = self.consume(plan_id, confirmation)?;
        let processed = AtomicU32::new(0);
        let controls = Controls {
            cancel,
            processed: &processed,
            clock_ms: &now_ms,
        };
        let report = executor::execute(
            self.platform.as_ref(),
            &plan,
            Mode::Delete { permit, journal },
            &controls,
        );
        mark_executed(&self.registry, &plan.id);
        drop(token);
        Ok(report)
    }

    #[cfg(test)]
    pub fn platform_for_tests(&self) -> &P {
        &self.platform
    }

    /// Moves the current plan's creation back in time (tests of expiry).
    #[cfg(test)]
    pub fn age_current_plan(&self, by: std::time::Duration) {
        if let Some(plan) = lock(&self.registry).plan.as_mut()
            && let Some(earlier) = plan.created.checked_sub(by)
        {
            plan.created = earlier;
        }
    }

    /// Progress or result of the latest execution of `plan_id`.
    pub fn execution(&self, plan_id: &str) -> Result<ExecutionStatus, CleanupError> {
        let run = self.run_for(plan_id)?;
        Ok(status_of(&run))
    }

    /// Requests cooperative cancellation. Files already handled stay as they
    /// are; an operation already started finishes; nothing is rolled back. A
    /// finished run (or one whose final state is already settled) refuses
    /// the request and keeps reporting its own state.
    pub fn cancel(&self, plan_id: &str) -> Result<ExecutionStatus, CleanupError> {
        let run = self.run_for(plan_id)?;
        {
            let outcome = lock(&run.outcome);
            if outcome.is_none() {
                run.cancel.request();
            }
        }
        Ok(status_of(&run))
    }

    fn run_for(&self, plan_id: &str) -> Result<Arc<Run>, CleanupError> {
        if !bounded(plan_id) {
            return Err(CleanupError::NoExecution);
        }
        lock(&self.registry)
            .run
            .as_ref()
            .filter(|run| run.plan_id == plan_id)
            .cloned()
            .ok_or(CleanupError::NoExecution)
    }

    /// Atomically turns a `Ready` plan into `Executing` while holding the
    /// gate. Every check happens before the transition; a failed check leaves
    /// a still-valid plan untouched.
    fn consume(&self, plan_id: &str, confirmation: &str) -> Result<(Token, Plan), CleanupError> {
        if !bounded(plan_id) || !bounded(confirmation) {
            return Err(CleanupError::InvalidArgument);
        }
        let token = match self.gate.begin(Activity::Cleanup) {
            Ok(token) => token,
            Err(Activity::Cleanup) => return Err(CleanupError::AlreadyRunning),
            Err(Activity::Scan) => return Err(CleanupError::ScanRunning),
        };
        let mut registry = lock(&self.registry);
        let Some(plan) = registry.plan.as_mut().filter(|plan| plan.id == plan_id) else {
            return Err(registry.gone(plan_id));
        };
        plan.refresh(Instant::now());
        if plan.state != PlanState::Ready {
            let error = state_error(plan.state);
            if plan.state == PlanState::Expired {
                registry.retire_current();
            }
            return Err(error);
        }
        if plan.confirmation != confirmation {
            return Err(CleanupError::ConfirmationMismatch);
        }
        // Holding the gate keeps a new scan from replacing the session now.
        if self.source.current_session().as_deref() != Some(plan.session_id.as_str()) {
            plan.transition(PlanState::Superseded);
            registry.retire_current();
            return Err(CleanupError::StaleSession);
        }
        if !plan.transition(PlanState::Executing) {
            return Err(CleanupError::Internal);
        }
        let snapshot = plan.clone();
        Ok((token, snapshot))
    }

    /// Opaque, unpredictable plan id and confirmation code (see the scan
    /// manager's ids). Neither is a security token: they bind a confirmation
    /// to one plan and keep stale screens from acting.
    fn new_ids(&self) -> (String, String) {
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed);
        let mut first = RandomState::new().build_hasher();
        sequence.hash(&mut first);
        SystemTime::now().hash(&mut first);
        let high = first.finish();
        let mut second = RandomState::new().build_hasher();
        high.hash(&mut second);
        sequence.hash(&mut second);
        let low = second.finish();
        let code = RandomState::new().hash_one(low);
        (
            format!("plan-{high:016x}{low:016x}"),
            format!("{code:016x}"),
        )
    }
}

/// The consumed plan is spent, whatever the outcome: it never runs again.
fn mark_executed(registry: &Mutex<Registry>, plan_id: &str) {
    let mut registry = lock(registry);
    let current = registry.plan.as_mut().filter(|plan| plan.id == plan_id);
    if let Some(plan) = current {
        plan.transition(PlanState::Executed);
        registry.retire_current();
    }
}

fn status_of(run: &Run) -> ExecutionStatus {
    let outcome = lock(&run.outcome);
    let (state, report) = match outcome.as_ref() {
        None if run.cancel.is_requested() => (RunState::Cancelling, None),
        None => (RunState::Running, None),
        Some(RunOutcome::Panicked) => (RunState::Failed, None),
        Some(RunOutcome::Finished(report)) => (
            match report.state {
                ExecutionState::Completed => RunState::Completed,
                ExecutionState::Cancelled => RunState::Cancelled,
                ExecutionState::Failed => RunState::Failed,
            },
            Some(report.clone()),
        ),
    };
    ExecutionStatus {
        plan_id: run.plan_id.clone(),
        mode: run.mode,
        state,
        processed: run.processed.load(Ordering::Relaxed),
        total: run.total,
        report,
    }
}

fn scan_error(error: ScanError) -> CleanupError {
    match error {
        ScanError::StaleSession => CleanupError::StaleSession,
        ScanError::InProgress => CleanupError::ScanInProgress,
        ScanError::InvalidArgument => CleanupError::InvalidArgument,
        ScanError::AlreadyRunning => CleanupError::ScanRunning,
        ScanError::CleanupRunning => CleanupError::AlreadyRunning,
        ScanError::Internal => CleanupError::Internal,
    }
}

/// Rejected ids are echoed back bounded, so a huge id cannot grow a reply.
fn truncate_id(id: &str) -> String {
    id.chars().take(MAX_ID_LEN).collect()
}

#[cfg(test)]
pub fn wait_for_execution<P: CleanupPlatform, S: CandidateSource>(
    manager: &CleanupManager<P, S>,
    plan_id: &str,
    timeout: std::time::Duration,
) -> Option<ExecutionStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        let status = manager.execution(plan_id).ok()?;
        let done = !matches!(status.state, RunState::Running | RunState::Cancelling);
        if done || Instant::now() >= deadline {
            return Some(status);
        }
        thread::sleep(std::time::Duration::from_millis(2));
    }
}
