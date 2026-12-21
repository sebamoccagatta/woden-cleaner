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
//! - The normal binary can only simulate. `execute` (production) consumes a
//!   plan only after every production precondition holds and issues a
//!   production `DestructivePermit` bound to it; that needs a `Grant`, which
//!   only a `ProductionCategory` value (none exists) or, in test builds, a
//!   fixture root can provide. Fixture deletion (`execute_in_fixture`) exists
//!   only in test builds.
//!
//! Lock order: the journal's instance lock (`cleanup.lock`, production runs
//! only), then the gate, then `registry`, then (inside `CandidateSource`) the
//! scan manager's own locks. The scan manager never calls into this module.
//! No file-system work happens while `registry` is held.

use std::collections::hash_map::RandomState;
use std::collections::{HashSet, VecDeque};
use std::hash::{BuildHasher, Hash, Hasher};
use std::io;
use std::panic::{self, AssertUnwindSafe};
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::executor::{self, Cancellation, Controls, ExecutionMode, ExecutionReport};
use super::executor::{ExecutionState, Mode, OutcomeReason};
use super::journal::MAX_FILE_BYTES;
use super::permit::{DestructivePermit, Grant};
use super::plan::{MAX_ID_LEN, MAX_PLAN_ITEMS, MAX_SELECTION, Plan, PlanItem, PlanPreview};
use super::plan::{PlanState, Rejected};
use super::policy::{self, BlockReason};
use super::port::{CleanupPlatform, JournalError, RunJournal};
use super::production::{self, ProductionBlock};
use crate::activity::{Activity, Gate, Token};
use crate::scanner::{FileIdentity, Found, ScanError, ScanManager, ScanPlatform};

/// Retired plan ids remembered, so a late request learns why its plan is gone.
const MAX_RETIRED: usize = 16;
/// Longest plan id or confirmation code accepted before comparing.
const MAX_TOKEN_LEN: usize = 64;
/// Time a consumed production plan has until its first destructive
/// operation is authorized (D-9). Separate from `PLAN_TTL`, which only
/// limits how long a plan waits for its confirmation. Not a per-file expiry:
/// once an operation was authorized it is never checked again.
pub const START_WINDOW: Duration = Duration::from_secs(60);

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
    /// A file of the plan belongs to no enabled production category.
    CategoryNotEnabled,
    /// A file of the plan is outside its category's strict production rule
    /// (location, depth or name).
    ProductionRuleNotMet,
    /// The plan mixes categories or roots (D-6).
    MixedCategories,
    /// The plan has no recorded root identity, or more than one.
    RootUnverified,
    /// Another instance (or process) holds the journal's instance lock.
    OtherInstanceRunning,
    /// The persistent journal cannot take the execution (unavailable, or the
    /// plan's record could exceed its cap).
    JournalUnavailable,
    /// No more executions can be recorded safely.
    JournalExhausted,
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
    /// Tests only: the next worker fails to start.
    #[cfg(test)]
    fail_next_spawn: AtomicBool,
    /// Tests only: replaces `START_WINDOW` (to test an expired start).
    #[cfg(test)]
    start_window: Mutex<Duration>,
    /// Tests only: replaces the monotonic clock of production runs (the
    /// permit's start deadline and every check of it), so a deadline can
    /// pass at a chosen point without waiting.
    #[cfg(test)]
    monotonic: Mutex<Monotonic>,
}

/// Monotonic clock of a production run.
pub type Monotonic = Arc<dyn Fn() -> Instant + Send + Sync>;

impl<P: CleanupPlatform, S: CandidateSource> CleanupManager<P, S> {
    pub fn new(platform: P, source: Arc<S>, gate: Arc<Gate>) -> Self {
        Self {
            platform: Arc::new(platform),
            source,
            gate,
            registry: Arc::new(Mutex::new(Registry::default())),
            sequence: AtomicU64::new(0),
            #[cfg(test)]
            fail_next_spawn: AtomicBool::new(false),
            #[cfg(test)]
            start_window: Mutex::new(START_WINDOW),
            #[cfg(test)]
            monotonic: Mutex::new(Arc::new(Instant::now)),
        }
    }

    #[cfg(not(test))]
    fn monotonic(&self) -> Monotonic {
        Arc::new(Instant::now)
    }

    #[cfg(test)]
    fn monotonic(&self) -> Monotonic {
        Arc::clone(&lock(&self.monotonic))
    }

    #[cfg(test)]
    pub fn set_monotonic(&self, clock: Monotonic) {
        *lock(&self.monotonic) = clock;
    }

    #[cfg(not(test))]
    fn start_window(&self) -> Duration {
        START_WINDOW
    }

    #[cfg(test)]
    fn start_window(&self) -> Duration {
        *lock(&self.start_window)
    }

    #[cfg(test)]
    pub fn set_start_window(&self, window: Duration) {
        *lock(&self.start_window) = window;
    }

    /// Starts a worker thread. A failure drops `work` (and everything it
    /// owns) without running it.
    fn spawn(&self, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
        #[cfg(test)]
        if self.fail_next_spawn.swap(false, Ordering::SeqCst) {
            drop(work);
            return Err(io::Error::other("worker not started (test)"));
        }
        thread::Builder::new()
            .name("woden-cleanup".to_owned())
            .spawn(work)
            .map(drop)
    }

    #[cfg(test)]
    pub fn fail_next_spawn(&self) {
        self.fail_next_spawn.store(true, Ordering::SeqCst);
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
            let verdict = policy::evaluate(&policy::Facts::of(&found))
                .and_then(|rule| {
                    // The closed production table must also let the location
                    // into plans (defense in depth; same result today).
                    if production::mode_of(found.eligibility, found.location).allows_simulation() {
                        Ok(rule)
                    } else {
                        Err(BlockReason::CategoryDeferred)
                    }
                })
                .and_then(|rule| {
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
        self.record_root_identities(&mut items);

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

    /// Records the identity of each root that has a strict production rule,
    /// opening it once (read-only). A root that cannot be read stays `None`:
    /// the production verdict then reports it unverified.
    fn record_root_identities(&self, items: &mut [PlanItem]) {
        let mut roots: Vec<(Arc<str>, Option<FileIdentity>)> = Vec::new();
        for item in items
            .iter_mut()
            .filter(|item| production::has_production_rule(item.location))
        {
            let known = roots.iter().find(|(root, _)| *root == item.root);
            let identity = match known {
                Some((_, identity)) => *identity,
                None => {
                    let identity = self
                        .platform
                        .inspect_root(&item.root)
                        .ok()
                        .map(|facts| facts.identity);
                    roots.push((Arc::clone(&item.root), identity));
                    identity
                }
            };
            item.root_identity = identity;
        }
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
        let spawned = self.spawn(move || {
            // Released last, after the outcome is published.
            let _token = token;
            let result = panic::catch_unwind(AssertUnwindSafe(|| {
                let controls = Controls {
                    cancel: &worker.cancel,
                    processed: &worker.processed,
                    clock_ms: &now_ms,
                    monotonic: &Instant::now,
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
            monotonic: &Instant::now,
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
        let token = self.begin_cleanup()?;
        let mut registry = lock(&self.registry);
        let plan = self.ready_plan(&mut registry, plan_id, confirmation)?;
        if !plan.transition(PlanState::Executing) {
            return Err(CleanupError::Internal);
        }
        let snapshot = plan.clone();
        Ok((token, snapshot))
    }

    fn begin_cleanup(&self) -> Result<Token, CleanupError> {
        match self.gate.begin(Activity::Cleanup) {
            Ok(token) => Ok(token),
            Err(Activity::Cleanup) => Err(CleanupError::AlreadyRunning),
            Err(Activity::Scan) => Err(CleanupError::ScanRunning),
        }
    }

    /// The current plan, if it is `plan_id`, still `Ready` (not expired),
    /// confirmed with its own code and built from the current scan session.
    /// The caller holds the gate, which keeps a new scan from replacing the
    /// session meanwhile. Expired or stale plans are retired; any other
    /// failure leaves the plan untouched.
    fn ready_plan<'r>(
        &self,
        registry: &'r mut Registry,
        plan_id: &str,
        confirmation: &str,
    ) -> Result<&'r mut Plan, CleanupError> {
        let current = registry
            .plan
            .as_ref()
            .is_some_and(|plan| plan.id == plan_id);
        if !current {
            return Err(registry.gone(plan_id));
        }
        let (state, matches, session_ok) = {
            let Some(plan) = registry.plan.as_mut() else {
                return Err(CleanupError::Internal);
            };
            plan.refresh(Instant::now());
            (
                plan.state,
                plan.confirmation == confirmation,
                self.source.current_session().as_deref() == Some(plan.session_id.as_str()),
            )
        };
        if state != PlanState::Ready {
            if state == PlanState::Expired {
                registry.retire_current();
            }
            return Err(state_error(state));
        }
        if !matches {
            return Err(CleanupError::ConfirmationMismatch);
        }
        if !session_ok {
            if let Some(plan) = registry.plan.as_mut() {
                plan.transition(PlanState::Superseded);
            }
            registry.retire_current();
            return Err(CleanupError::StaleSession);
        }
        registry.plan.as_mut().ok_or(CleanupError::Internal)
    }

    /// Real deletion of a consumed plan, on a worker thread, under a
    /// production permit. Preparing the future `execute_cleanup` command: it
    /// is not registered, and in the normal binary it always ends in
    /// `categoryNotEnabled` before consuming anything, because no production
    /// category exists.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn execute<J: RunJournal>(
        &self,
        plan_id: &str,
        confirmation: &str,
        journal: J,
    ) -> Result<ExecutionStatus, CleanupError> {
        self.execute_granted(plan_id, confirmation, journal, &|item| {
            production::authorize(item.location).map(Grant::Category)
        })
    }

    /// `execute` with a fixture grant instead of a production category
    /// (test builds only): every other step is the production code.
    #[cfg(test)]
    pub fn execute_with_fixture_grant<J: RunJournal>(
        &self,
        plan_id: &str,
        confirmation: &str,
        journal: J,
        fixture_root: &str,
    ) -> Result<ExecutionStatus, CleanupError> {
        self.execute_granted(plan_id, confirmation, journal, &|item| {
            if production::has_production_rule(item.location)
                && crate::safety::is_within(&item.path, fixture_root)
            {
                Ok(Grant::Fixture {
                    root: fixture_root.to_owned(),
                })
            } else {
                Err(ProductionBlock::CategoryNotEnabled)
            }
        })
    }

    /// The production consumption (`docs/CLEANUP-PRODUCTION-DESIGN.md`,
    /// "Futuro `execute_cleanup`"): lengths, journal capacity, instance lock,
    /// gate, then under the registry lock the plan checks and the production
    /// preconditions; only then `Executing`, the permit and the worker. Any
    /// failure before the transition leaves the plan untouched (except an
    /// expired or stale plan, retired as usual) and releases what was taken.
    fn execute_granted<J: RunJournal>(
        &self,
        plan_id: &str,
        confirmation: &str,
        journal: J,
        grant_for: &dyn Fn(&PlanItem) -> Result<Grant, ProductionBlock>,
    ) -> Result<ExecutionStatus, CleanupError> {
        if !bounded(plan_id) || !bounded(confirmation) {
            return Err(CleanupError::InvalidArgument);
        }
        // Preconditions in the documented order (plan, confirmation,
        // session, grant, rule, root, single category), checked once without
        // changing anything, so a refusal reports the first failing one. The
        // lock order (instance lock, gate, registry) forbids taking the
        // instance lock while holding the registry, so the decisive check is
        // repeated below, atomically with the transition.
        {
            let mut registry = lock(&self.registry);
            let plan = self.ready_plan(&mut registry, plan_id, confirmation)?;
            production_scope(plan, grant_for)?;
        }
        // Blocking file-system work, with no lock of ours held.
        journal.check_capacity().map_err(journal_error)?;
        let instance = journal.lock().map_err(journal_error)?;
        // Authoritative check: another instance may have filled the journal
        // between the first check and the lock. While the lock is held no
        // other instance creates records, so only external use of the volume
        // (free space) can still change before `create`, which checks again.
        journal.check_capacity().map_err(journal_error)?;
        let token = self.begin_cleanup()?;
        let monotonic = self.monotonic();
        let (plan, permit) = {
            let mut registry = lock(&self.registry);
            let plan = self.ready_plan(&mut registry, plan_id, confirmation)?;
            let (grant, root, root_identity) = production_scope(plan, grant_for)?;
            if !plan.transition(PlanState::Executing) {
                return Err(CleanupError::Internal);
            }
            let snapshot = plan.clone();
            let permit = DestructivePermit::production(
                &snapshot,
                grant,
                &root,
                root_identity,
                monotonic() + self.start_window(),
            );
            (snapshot, permit)
        };
        let run = Arc::new(Run {
            plan_id: plan.id.clone(),
            mode: ExecutionMode::Production,
            total: u32::try_from(plan.items.len()).unwrap_or(u32::MAX),
            cancel: Cancellation::new(),
            processed: AtomicU32::new(0),
            outcome: Mutex::new(None),
        });
        lock(&self.registry).run = Some(Arc::clone(&run));

        let platform = Arc::clone(&self.platform);
        let registry = Arc::clone(&self.registry);
        let worker = Arc::clone(&run);
        let fallback = plan.clone();
        let spawned = self.spawn(move || {
            let result = panic::catch_unwind(AssertUnwindSafe(|| {
                let controls = Controls {
                    cancel: &worker.cancel,
                    processed: &worker.processed,
                    clock_ms: &now_ms,
                    monotonic: &*monotonic,
                };
                // The deadline holds until the first destructive operation
                // is authorized; the executor decides that together with
                // cancellation, after its `intent` is durable. Checked here
                // too, before creating the record (an expired authorization
                // leaves no record). Never once an operation was authorized.
                if permit.start_expired(monotonic()) {
                    return executor::not_started(
                        &plan,
                        ExecutionMode::Production,
                        OutcomeReason::StartExpired,
                        &controls,
                    );
                }
                let Ok(mut record) = journal.create(&plan.id) else {
                    return executor::not_started(
                        &plan,
                        ExecutionMode::Production,
                        OutcomeReason::JournalUnavailable,
                        &controls,
                    );
                };
                let mode = Mode::Delete {
                    permit: &permit,
                    journal: &mut record,
                };
                executor::execute(platform.as_ref(), &plan, mode, &controls)
            }));
            *lock(&worker.outcome) = Some(match result {
                Ok(report) => RunOutcome::Finished(report),
                Err(_) => RunOutcome::Panicked,
            });
            mark_executed(&registry, &worker.plan_id);
            // Released after the outcome is published: the gate, then the
            // instance lock (the record and the permit went with the closure
            // above).
            drop(token);
            drop(instance);
        });
        if spawned.is_err() {
            // The closure was dropped unrun: the gate token, the instance
            // lock and the permit are released; no record exists and nothing
            // was deleted. The plan stays spent.
            let controls = Controls {
                cancel: &run.cancel,
                processed: &run.processed,
                clock_ms: &now_ms,
                monotonic: &Instant::now,
            };
            let report = executor::not_started(
                &fallback,
                ExecutionMode::Production,
                OutcomeReason::WorkerUnavailable,
                &controls,
            );
            *lock(&run.outcome) = Some(RunOutcome::Finished(report));
            mark_executed(&self.registry, &run.plan_id);
        }
        Ok(status_of(&run))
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

/// The production preconditions of a `Ready` plan, without any I/O:
///
/// - every file has a grant (none: `categoryNotEnabled`) and all share the
///   same one (some without, or different ones: `mixedCategories`, D-6);
/// - every file is inside its strict rule's static scope (location, depth,
///   closed list of names);
/// - every file sits under one root, whose identity the plan recorded;
/// - the record of a run of this plan fits the record cap.
///
/// Returns the grant, the root and its recorded identity.
fn production_scope(
    plan: &Plan,
    grant_for: &dyn Fn(&PlanItem) -> Result<Grant, ProductionBlock>,
) -> Result<(Grant, String, FileIdentity), CleanupError> {
    let grants: Vec<Option<Grant>> = plan.items.iter().map(|item| grant_for(item).ok()).collect();
    let mut granted = grants.iter().flatten();
    let Some(first) = granted.next() else {
        return Err(CleanupError::CategoryNotEnabled);
    };
    if grants.iter().any(Option::is_none) || granted.any(|other| !first.same_as(other)) {
        return Err(CleanupError::MixedCategories);
    }
    if !plan
        .items
        .iter()
        .all(|item| production::within_rule_scope(item.location, item.depth, &item.name))
    {
        return Err(CleanupError::ProductionRuleNotMet);
    }
    let root_item = plan.items.first().ok_or(CleanupError::Internal)?;
    if plan.items.iter().any(|item| item.root != root_item.root) {
        return Err(CleanupError::MixedCategories);
    }
    let identity = root_item
        .root_identity
        .ok_or(CleanupError::RootUnverified)?;
    if plan
        .items
        .iter()
        .any(|item| item.root_identity != Some(identity))
    {
        return Err(CleanupError::RootUnverified);
    }
    if executor::journal_bound(plan) > MAX_FILE_BYTES {
        return Err(CleanupError::JournalUnavailable);
    }
    let grant = grants
        .into_iter()
        .flatten()
        .next()
        .ok_or(CleanupError::Internal)?;
    Ok((grant, root_item.root.to_string(), identity))
}

fn journal_error(error: JournalError) -> CleanupError {
    match error {
        JournalError::LockHeld => CleanupError::OtherInstanceRunning,
        JournalError::Exhausted => CleanupError::JournalExhausted,
        JournalError::Unavailable => CleanupError::JournalUnavailable,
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
