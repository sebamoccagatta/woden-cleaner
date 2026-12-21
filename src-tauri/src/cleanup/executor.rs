//! The only module allowed to act destructively on candidates
//! (`docs/CLEANUP.md`, "Confirmación y ejecución").
//!
//! Every file is revalidated on its own, right before acting and through its
//! own handle: the root is rebuilt from the known folder, every folder below
//! it is opened relative to its parent's handle without following reparse
//! points, and the file's identity, path, attributes, links, sizes and times
//! must still be exactly what the plan recorded. The destructive policy is
//! then applied again to those fresh facts. Anything that differs or cannot
//! be read is skipped, never assumed.
//!
//! Cancellation is cooperative and serialized with the final state (see
//! `Cancellation`). It is checked before each file, after every blocking open
//! and revalidation (whose result is then discarded) and right before acting.
//! An operation counts as *started* at the atomic authorization after its
//! `intent` record is durable: from
//! there it runs to its end and is reported; nothing is rolled back.
//!
//! `Mode::Simulate` performs all of that with handles that share everything
//! and reports what would happen. For locations with a strict production
//! rule it also reads the file's header through the same handle and attaches
//! that rule's verdict as information (it never changes the outcome). A
//! simulation cannot guarantee exclusive access nor predict every file in
//! use.
//!
//! `Mode::Delete` needs a `DestructivePermit`. With a production permit the
//! run must belong to the permit's plan (checked before `begin`) and its
//! first operation must be authorized before the start deadline (decided
//! with cancellation in `Cancellation::authorize_start`, after that
//! operation's `intent` is durable), and every file must also be admitted by the
//! permit (its position, once, with the recorded identity), be opened with
//! `Access::DeleteWithHeader`, sit under the permit's root (identity checked
//! from the held root handle) and pass the strict production rule, header
//! read through the very handle that may delete it, and the permit's grant
//! authorized again. Anything else is skipped with its reason. The normal
//! binary cannot build any permit, so it can only simulate.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::journal::{Journal, Record, RecordedIdentity};
use super::plan::{Plan, PlanItem};
use super::policy::{self, BlockReason, Facts};
use super::port::TargetRequest;
use super::port::{Access, CleanupPlatform, DeleteError, DestructivePermit, Observed};
use super::production::{self, ProductionBlock, ProductionVerdict, ThumbnailFacts};
use crate::safety::{AttributeVerdict, classify_file, is_within, join, same_path};
use crate::safety::{validate_component, validate_root};
use crate::scanner::{CategoryId, Eligibility, FileTimes, FsError, safe_bytes};

/// 100 ns ticks per day.
const DAY: i64 = 864_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionMode {
    /// Full revalidation, nothing deleted. The only mode production can run.
    Simulation,
    /// Real deletion inside a test fixture (test builds only).
    FixtureDeletion,
    /// Real deletion under a production permit. Unreachable in the normal
    /// binary (no permit can be built); exercised in tests with a fixture
    /// grant.
    Production,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionState {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// Simulation: every check passed; a real run would try to delete it.
    WouldDelete,
    Deleted,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutcomeReason {
    Cancelled,
    Vanished,
    /// Open by another program, or locked.
    InUse,
    AccessDenied,
    ReparsePoint,
    /// Size, times or attributes differ from the plan.
    ChangedSincePlan,
    IdentityChanged,
    PathChanged,
    /// The authorized root could not be rebuilt or no longer matches.
    RootChanged,
    HardLinked,
    AttributesNotAllowed,
    /// The destructive policy no longer authorizes it (see `blocked`).
    PolicyRejected,
    NotLocal,
    /// Something could not be read or proven.
    Unverifiable,
    /// Outside the only folder a permit allows (test builds).
    OutsideFixture,
    /// The persistent record could not be written: nothing more is deleted.
    JournalUnavailable,
    /// The system refused the deletion itself (in use, mapped image...).
    DeleteRefused,
    /// The file was marked, a change showed up and the mark could not be
    /// withdrawn: it may have been deleted.
    DeleteUncertain,
    /// Not the position, candidate or identity the production permit
    /// recorded, or the run does not belong to the permit's plan.
    PermitMismatch,
    /// The strict production rule, the permit's root or its grant refused
    /// the file (see `production`).
    ProductionRejected,
    /// The deadline to start passed before the first operation was
    /// authorized: that file and the rest were never acted on.
    StartExpired,
    /// The worker could not be started after the plan was consumed.
    WorkerUnavailable,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemOutcome {
    pub candidate_id: String,
    pub name: String,
    pub category: CategoryId,
    pub outcome: Outcome,
    pub reason: Option<OutcomeReason>,
    pub blocked: Option<BlockReason>,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    /// For locations with a strict production rule: what that rule says.
    /// In a simulation it is information only and never changes `outcome`;
    /// in a production run a refusal skips the file (`productionRejected`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production: Option<ProductionVerdict>,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionTotals {
    pub selected: u32,
    pub would_delete: u32,
    pub deleted: u32,
    pub skipped: u32,
    pub failed: u32,
    /// Logical size of the files deleted (or that would be, in a simulation).
    pub logical_bytes: u64,
    /// Space they occupied according to the file system: an estimate of what
    /// a deletion frees, not a measurement.
    pub allocated_bytes: u64,
    /// Volume free space observed before and after a real run. Other
    /// programs change it too; `null` in simulations.
    pub free_space_before: Option<u64>,
    pub free_space_after: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionReport {
    pub plan_id: String,
    pub scan_session_id: String,
    pub mode: ExecutionMode,
    pub state: ExecutionState,
    pub started_at: u64,
    pub finished_at: u64,
    pub items: Vec<ItemOutcome>,
    pub totals: ExecutionTotals,
    /// Why the whole execution stopped early, if it did.
    pub failure: Option<OutcomeReason>,
    /// `false` when a record could not be written (the run then stops).
    pub journal_complete: bool,
}

/// How an execution acts on files that pass every check.
pub enum Mode<'a> {
    Simulate,
    #[cfg_attr(not(test), allow(dead_code))]
    Delete {
        permit: &'a DestructivePermit,
        journal: &'a mut dyn Journal,
    },
}

/// Cooperative cancellation shared by an execution and whoever started it.
///
/// A request is accepted only while the execution is open. The executor
/// closes it exactly once, when it settles the final state, under the same
/// lock as `request`: a request accepted before that point always ends the
/// execution as `Cancelled` (never `Completed`), and one arriving after it is
/// refused, so a finished execution never reports itself as cancelling.
#[derive(Debug, Default)]
pub struct Cancellation {
    state: Mutex<CancelState>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum CancelState {
    #[default]
    Open,
    Requested,
    Closed {
        cancelled: bool,
    },
}

impl Cancellation {
    pub fn new() -> Self {
        Self::default()
    }

    /// `true` if the request was accepted (the execution had not closed).
    pub fn request(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match *state {
            CancelState::Open | CancelState::Requested => {
                *state = CancelState::Requested;
                true
            }
            CancelState::Closed { .. } => false,
        }
    }

    /// An accepted request (pending, or already settled as cancelled).
    pub fn is_requested(&self) -> bool {
        matches!(
            *self.state.lock().unwrap_or_else(PoisonError::into_inner),
            CancelState::Requested | CancelState::Closed { cancelled: true }
        )
    }

    /// Linearization point for starting one operation. No I/O occurs under
    /// this lock: only the state and, while `deadline` applies, a read of the
    /// monotonic clock. A successful authorization precedes any later
    /// request; an accepted request prevents every subsequent authorization.
    ///
    /// `deadline` is the start deadline of a production run that has not
    /// authorized any operation yet (`None` afterwards and outside
    /// production). When both conditions forbid the start, cancellation
    /// takes precedence: an accepted request always ends the run as
    /// `Cancelled` (C-01).
    fn authorize_start(
        &self,
        deadline: Option<std::time::Instant>,
        now: &dyn Fn() -> std::time::Instant,
    ) -> Result<(), OutcomeReason> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !matches!(*state, CancelState::Open) {
            return Err(OutcomeReason::Cancelled);
        }
        if deadline.is_some_and(|deadline| now() >= deadline) {
            return Err(OutcomeReason::StartExpired);
        }
        Ok(())
    }

    /// Settles the execution: later requests are refused. Returns whether a
    /// request had been accepted before.
    fn close(&self) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let cancelled = match *state {
            CancelState::Open => false,
            CancelState::Requested => true,
            CancelState::Closed { cancelled } => cancelled,
        };
        *state = CancelState::Closed { cancelled };
        cancelled
    }
}

/// Shared with whoever started the execution.
pub struct Controls<'a> {
    /// Checked before each file, after each open and before each action;
    /// already deleted files stay deleted.
    pub cancel: &'a Cancellation,
    /// Files with a result so far, for progress polls.
    pub processed: &'a AtomicU32,
    /// Milliseconds since the Unix epoch.
    pub clock_ms: &'a (dyn Fn() -> u64 + Sync),
    /// Monotonic clock the start deadline is measured with (the permit's
    /// deadline comes from the same clock). Controlled in tests.
    pub monotonic: &'a (dyn Fn() -> std::time::Instant + Sync),
}

fn new_report(plan: &Plan, mode: ExecutionMode, started_at: u64) -> ExecutionReport {
    ExecutionReport {
        plan_id: plan.id.clone(),
        scan_session_id: plan.session_id.clone(),
        mode,
        state: ExecutionState::Completed,
        started_at,
        finished_at: 0,
        items: Vec::with_capacity(plan.items.len()),
        totals: ExecutionTotals {
            selected: u32::try_from(plan.items.len()).unwrap_or(u32::MAX),
            ..ExecutionTotals::default()
        },
        failure: None,
        journal_complete: true,
    }
}

/// A consumed plan that never started acting (deadline passed, record not
/// created, worker not started): every item skipped for `reason`, nothing
/// recorded, the cancellation closed. Nothing was deleted.
pub fn not_started(
    plan: &Plan,
    mode: ExecutionMode,
    reason: OutcomeReason,
    controls: &Controls<'_>,
) -> ExecutionReport {
    controls.cancel.close();
    let report = new_report(plan, mode, (controls.clock_ms)());
    stop_all(report, plan, 0, reason, controls.clock_ms)
}

/// Upper bound, in bytes, of the record a real execution of `plan` writes:
/// `begin`, one `intent` and one `outcome` per item (with every optional
/// field at its longest) and `finish`. Compared with the record cap before a
/// plan is consumed, so a run never stops for lack of room in its record.
pub fn journal_bound(plan: &Plan) -> u64 {
    // Enum names, booleans and numbers an `outcome` may carry beyond what is
    // measured below (reason, blocked, production verdict, sizes): every
    // serialized variant name is under 32 bytes.
    const OUTCOME_MARGIN: u64 = 512;
    const FIXED_MARGIN: u64 = 4096;
    let max_identity = RecordedIdentity {
        volume_serial: u64::MAX,
        file_id: "f".repeat(32),
    };
    let begin = super::journal::encode(&Record::Begin {
        plan_id: &plan.id,
        scan_session_id: &plan.session_id,
        mode: ExecutionMode::FixtureDeletion,
        started_at: u64::MAX,
        files: u32::MAX,
        estimated_logical_bytes: u64::MAX,
        estimated_allocated_bytes: u64::MAX,
    })
    .map_or(FIXED_MARGIN, |line| line.len() as u64);
    let finish = super::journal::encode(&Record::Finish {
        state: ExecutionState::Completed,
        finished_at: u64::MAX,
        deleted: u32::MAX,
        skipped: u32::MAX,
        failed: u32::MAX,
        deleted_logical_bytes: u64::MAX,
        deleted_allocated_bytes: u64::MAX,
        free_space_before: Some(u64::MAX),
        free_space_after: Some(u64::MAX),
    })
    .map_or(FIXED_MARGIN, |line| line.len() as u64);
    let items: u64 = plan
        .items
        .iter()
        .map(|item| {
            let intent = super::journal::encode(&Record::Intent {
                index: u32::MAX,
                candidate_id: &item.candidate_id,
                name: &item.name,
                identity: max_identity.clone(),
            })
            .map_or(u64::MAX / 2, |line| line.len() as u64);
            // The longest reason name stands for every other one an
            // `outcome` may carry (`cancelled`, `startExpired`...).
            let outcome = ItemOutcome {
                candidate_id: item.candidate_id.clone(),
                name: item.name.clone(),
                category: item.category,
                outcome: Outcome::Skipped,
                reason: Some(OutcomeReason::ProductionRejected),
                blocked: Some(BlockReason::UnknownMetadata),
                logical_bytes: u64::MAX,
                allocated_bytes: u64::MAX,
                production: None,
            };
            let outcome = super::journal::encode(&Record::Outcome {
                index: u32::MAX,
                outcome: &outcome,
            })
            .map_or(u64::MAX / 2, |line| line.len() as u64);
            // A file gets either a `skip` or an `intent` and its `outcome`.
            let skip = super::journal::encode(&Record::Skip {
                index: u32::MAX,
                candidate_id: &item.candidate_id,
                name: &item.name,
                category: item.category,
                reason: OutcomeReason::ProductionRejected,
                blocked: Some(BlockReason::UnknownMetadata),
                production_blocked: Some(ProductionBlock::FormatNotRecognized),
            })
            .map_or(u64::MAX / 2, |line| line.len() as u64);
            intent
                .saturating_add(outcome)
                .max(skip)
                .saturating_add(OUTCOME_MARGIN)
        })
        .fold(0, u64::saturating_add);
    items
        .saturating_add(begin)
        .saturating_add(finish)
        .saturating_add(FIXED_MARGIN)
}

/// Runs a consumed plan. The caller holds the file-system gate (and, for a
/// production permit, the journal's instance lock).
pub fn execute<P: CleanupPlatform>(
    platform: &P,
    plan: &Plan,
    mut mode: Mode<'_>,
    controls: &Controls<'_>,
) -> ExecutionReport {
    let cancel = controls.cancel;
    let clock_ms = controls.clock_ms;
    let simulating = matches!(mode, Mode::Simulate);
    // Copied out of `mode`, which is borrowed mutably for the journal below.
    let production_permit = match &mode {
        Mode::Delete { permit, .. } if permit.is_production() => Some(*permit),
        _ => None,
    };
    let execution_mode = if simulating {
        ExecutionMode::Simulation
    } else if production_permit.is_some() {
        ExecutionMode::Production
    } else {
        ExecutionMode::FixtureDeletion
    };
    let mut report = new_report(plan, execution_mode, clock_ms());

    if let Some(permit) = production_permit {
        // The start deadline covers everything up to the authorization of
        // the first destructive operation. That authorization decides it
        // (`Cancellation::authorize_start`, together with cancellation);
        // the checks here (before `begin`, nothing recorded), right after
        // `begin` and before the first `intent` only stop earlier. Once an
        // operation was authorized it no longer applies.
        let refusal = if !permit.binds(plan) {
            Some(OutcomeReason::PermitMismatch)
        } else if permit.start_expired((controls.monotonic)()) {
            Some(OutcomeReason::StartExpired)
        } else {
            None
        };
        if let Some(reason) = refusal {
            cancel.close();
            return stop_all(report, plan, 0, reason, clock_ms);
        }
    }

    if let Mode::Delete { journal, .. } = &mut mode {
        let begin = Record::Begin {
            plan_id: &plan.id,
            scan_session_id: &plan.session_id,
            mode: report.mode,
            started_at: report.started_at,
            files: report.totals.selected,
            estimated_logical_bytes: plan.items.iter().map(|i| i.logical_bytes).sum(),
            estimated_allocated_bytes: plan.items.iter().map(|i| i.allocated_bytes).sum(),
        };
        if journal.write(&begin).is_err() {
            cancel.close();
            return stop_all(report, plan, 0, OutcomeReason::JournalUnavailable, clock_ms);
        }
        report.totals.free_space_before = plan
            .items
            .first()
            .and_then(|item| platform.free_space(&item.root));
        if let Some(reason) = start_expired(production_permit, controls) {
            return expired(report, plan, 0, reason, &mut mode, platform, controls);
        }
    }

    // Whether an operation of this run was authorized: from then on the start
    // deadline no longer applies.
    let mut started = false;
    for (index, item) in plan.items.iter().enumerate() {
        controls
            .processed
            .store(u32::try_from(index).unwrap_or(u32::MAX), Ordering::Relaxed);
        if cancel.is_requested() {
            return cancelled(report, plan, index, &mut mode, platform, controls);
        }
        let assess_production = simulating && production::has_production_rule(item.location);
        let access = if production_permit.is_some() {
            Access::DeleteWithHeader
        } else if !simulating {
            Access::Delete
        } else if assess_production {
            Access::InspectHeader
        } else {
            Access::Inspect
        };
        if let Some(permit) = production_permit
            && !permit.admit(index, item)
        {
            push(
                &mut report,
                item,
                Outcome::Skipped,
                Some(OutcomeReason::PermitMismatch),
                None,
            );
            if !record_skip(&mut mode, production_permit.is_some(), index, &report) {
                return journal_lost(report, plan, index + 1, &mut mode, platform, controls);
            }
            continue;
        }
        if let Mode::Delete { permit, .. } = &mode
            && !permit.allows(&item.path)
        {
            let reason = if permit.is_production() {
                OutcomeReason::PermitMismatch
            } else {
                OutcomeReason::OutsideFixture
            };
            push(&mut report, item, Outcome::Skipped, Some(reason), None);
            if !record_skip(&mut mode, production_permit.is_some(), index, &report) {
                return journal_lost(report, plan, index + 1, &mut mode, platform, controls);
            }
            continue;
        }
        let checked = revalidate(platform, item, access)
            .and_then(|target| {
                // Last read through the same handle right before acting. It
                // narrows the window, it does not freeze the metadata.
                let seen = platform
                    .observe(&target)
                    .map_err(|error| (open_reason(error), None))?;
                check_observed(platform, item, &seen)?;
                Ok((target, seen))
            })
            .map_err(|(reason, blocked)| (reason, blocked, None))
            .and_then(|(target, seen)| match production_permit {
                Some(permit) => match production_gate(platform, item, &target, &seen, permit) {
                    Ok(verdict) => Ok((target, seen, Some(verdict))),
                    Err(verdict) => Err((OutcomeReason::ProductionRejected, None, Some(verdict))),
                },
                None => Ok((target, seen, None)),
            });
        // The open may have blocked: an accepted cancellation wins over
        // whatever it returned, and nothing starts for this file.
        if cancel.is_requested() {
            drop(checked);
            return cancelled(report, plan, index, &mut mode, platform, controls);
        }
        let (target, seen, verdict) = match checked {
            Ok(checked) => checked,
            Err((reason, blocked, verdict)) => {
                push(&mut report, item, Outcome::Skipped, Some(reason), blocked);
                if let Some(last) = report.items.last_mut() {
                    last.production = verdict;
                }
                if !record_skip(&mut mode, production_permit.is_some(), index, &report) {
                    return journal_lost(report, plan, index + 1, &mut mode, platform, controls);
                }
                continue;
            }
        };
        // Early stop before the first `intent` (saves writing it). Not the
        // decision: the deadline may still pass while the `intent` is
        // persisted, and `authorize_start` decides after it.
        if !started && let Some(reason) = start_expired(production_permit, controls) {
            drop(target);
            return expired(report, plan, index, reason, &mut mode, platform, controls);
        }
        // The deadline applies only until the first authorization.
        let deadline = production_permit
            .filter(|_| !started)
            .and_then(DestructivePermit::start_deadline);
        match &mut mode {
            Mode::Simulate => {
                if cancel.authorize_start(None, controls.monotonic).is_err() {
                    drop(target);
                    return cancelled(report, plan, index, &mut mode, platform, controls);
                }
                let verdict = assess_production.then(|| assess(platform, item, &target, &seen));
                drop(target);
                push(&mut report, item, Outcome::WouldDelete, None, None);
                if let Some(last) = report.items.last_mut() {
                    last.production = verdict;
                }
            }
            Mode::Delete { permit, journal } => {
                // Durability precedes authorization; disk I/O never holds the cancellation lock.
                let intent = Record::Intent {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    candidate_id: &item.candidate_id,
                    name: &item.name,
                    identity: RecordedIdentity::of(&seen.identity),
                };
                if journal.write(&intent).is_err() {
                    drop(target);
                    cancel.close();
                    report.state = ExecutionState::Failed;
                    report.failure = Some(OutcomeReason::JournalUnavailable);
                    report.journal_complete = false;
                    return finish(
                        report,
                        plan,
                        index,
                        OutcomeReason::JournalUnavailable,
                        &mut mode,
                        platform,
                        clock_ms,
                    );
                }
                // Cancellation and the start deadline are decided here, in
                // one synchronized step, after the `intent` is durable. A
                // refused start never touched the file: its `outcome` says
                // so (`skipped`), so the record holds no uncertainty.
                if let Err(reason) = cancel.authorize_start(deadline, controls.monotonic) {
                    drop(target);
                    push(&mut report, item, Outcome::Skipped, Some(reason), None);
                    let recorded = report.items.last().is_some_and(|last| {
                        journal
                            .write(&Record::Outcome {
                                index: u32::try_from(index).unwrap_or(u32::MAX),
                                outcome: last,
                            })
                            .is_ok()
                    });
                    if !recorded {
                        // The `intent` stays unanswered in the record (read
                        // back as uncertain): the run cannot prove more.
                        cancel.close();
                        report.state = ExecutionState::Failed;
                        report.failure = Some(OutcomeReason::JournalUnavailable);
                        report.journal_complete = false;
                        return finish(
                            report,
                            plan,
                            index + 1,
                            reason,
                            &mut mode,
                            platform,
                            clock_ms,
                        );
                    }
                    return match reason {
                        OutcomeReason::StartExpired => expired(
                            report,
                            plan,
                            index + 1,
                            reason,
                            &mut mode,
                            platform,
                            controls,
                        ),
                        _ => cancelled(report, plan, index + 1, &mut mode, platform, controls),
                    };
                }
                started = true;
                let verify = |seen: &Observed| still_unchanged(platform, item, seen);
                let (outcome, reason) = match platform.delete(target, permit, &verify) {
                    Ok(()) => (Outcome::Deleted, None),
                    Err(DeleteError::Refused(error)) => {
                        (Outcome::Skipped, Some(delete_reason(error)))
                    }
                    Err(DeleteError::ChangedAfterMark) => {
                        (Outcome::Skipped, Some(OutcomeReason::ChangedSincePlan))
                    }
                    Err(DeleteError::Unreverted) => {
                        (Outcome::Failed, Some(OutcomeReason::DeleteUncertain))
                    }
                };
                push(&mut report, item, outcome, reason, None);
                if let Some(last) = report.items.last_mut() {
                    last.production = verdict;
                }
                let recorded = report.items.last().is_some_and(|last| {
                    journal
                        .write(&Record::Outcome {
                            index: u32::try_from(index).unwrap_or(u32::MAX),
                            outcome: last,
                        })
                        .is_ok()
                });
                if !recorded {
                    cancel.close();
                    report.state = ExecutionState::Failed;
                    report.failure = Some(OutcomeReason::JournalUnavailable);
                    report.journal_complete = false;
                    return finish(
                        report,
                        plan,
                        index + 1,
                        OutcomeReason::JournalUnavailable,
                        &mut mode,
                        platform,
                        clock_ms,
                    );
                }
            }
        }
    }
    let total = plan.items.len();
    controls
        .processed
        .store(u32::try_from(total).unwrap_or(u32::MAX), Ordering::Relaxed);
    // Settled under the cancellation lock: a request accepted while the
    // last file was handled makes the run `Cancelled`, never `Completed`.
    if cancel.close() {
        report.state = ExecutionState::Cancelled;
    }
    finish(
        report,
        plan,
        total,
        OutcomeReason::Cancelled,
        &mut mode,
        platform,
        clock_ms,
    )
}

/// Ends the run because a cancellation was accepted: files from `from` on
/// are skipped; everything already handled keeps its result.
fn cancelled<P: CleanupPlatform>(
    mut report: ExecutionReport,
    plan: &Plan,
    from: usize,
    mode: &mut Mode<'_>,
    platform: &P,
    controls: &Controls<'_>,
) -> ExecutionReport {
    controls.cancel.close();
    report.state = ExecutionState::Cancelled;
    finish(
        report,
        plan,
        from,
        OutcomeReason::Cancelled,
        mode,
        platform,
        controls.clock_ms,
    )
}

/// Marks items from `from` on as skipped for `reason`, measures, writes the
/// final record and closes the report.
fn finish<P: CleanupPlatform>(
    mut report: ExecutionReport,
    plan: &Plan,
    from: usize,
    reason: OutcomeReason,
    mode: &mut Mode<'_>,
    platform: &P,
    clock_ms: &dyn Fn() -> u64,
) -> ExecutionReport {
    for item in plan.items.iter().skip(from) {
        push(&mut report, item, Outcome::Skipped, Some(reason), None);
    }
    report.finished_at = clock_ms();
    if let Mode::Delete { journal, .. } = mode {
        report.totals.free_space_after = plan
            .items
            .first()
            .and_then(|item| platform.free_space(&item.root));
        if report.journal_complete {
            let record = Record::Finish {
                state: report.state,
                finished_at: report.finished_at,
                deleted: report.totals.deleted,
                skipped: report.totals.skipped,
                failed: report.totals.failed,
                deleted_logical_bytes: report.totals.logical_bytes,
                deleted_allocated_bytes: report.totals.allocated_bytes,
                free_space_before: report.totals.free_space_before,
                free_space_after: report.totals.free_space_after,
            };
            report.journal_complete = journal.write(&record).is_ok();
        }
    }
    report
}

/// The execution never started acting: every item skipped for `reason`.
fn stop_all(
    mut report: ExecutionReport,
    plan: &Plan,
    from: usize,
    reason: OutcomeReason,
    clock_ms: &dyn Fn() -> u64,
) -> ExecutionReport {
    for item in plan.items.iter().skip(from) {
        push(&mut report, item, Outcome::Skipped, Some(reason), None);
    }
    report.state = ExecutionState::Failed;
    report.failure = Some(reason);
    report.journal_complete = false;
    report.finished_at = clock_ms();
    report
}

/// `StartExpired` when a production permit's start deadline has passed.
fn start_expired(
    permit: Option<&DestructivePermit>,
    controls: &Controls<'_>,
) -> Option<OutcomeReason> {
    permit
        .filter(|permit| permit.start_expired((controls.monotonic)()))
        .map(|_| OutcomeReason::StartExpired)
}

/// The start deadline passed after `begin` and before any operation was
/// authorized: the remaining files are skipped and a valid `finish` is
/// recorded. Nothing was deleted by this run.
fn expired<P: CleanupPlatform>(
    mut report: ExecutionReport,
    plan: &Plan,
    from: usize,
    reason: OutcomeReason,
    mode: &mut Mode<'_>,
    platform: &P,
    controls: &Controls<'_>,
) -> ExecutionReport {
    controls.cancel.close();
    report.state = ExecutionState::Failed;
    report.failure = Some(reason);
    finish(
        report,
        plan,
        from,
        reason,
        mode,
        platform,
        controls.clock_ms,
    )
}

/// Production runs record why a file was refused before acting (`skip`).
/// `false` when that record could not be written.
fn record_skip(
    mode: &mut Mode<'_>,
    production: bool,
    index: usize,
    report: &ExecutionReport,
) -> bool {
    let (true, Mode::Delete { journal, .. }, Some(last)) = (production, mode, report.items.last())
    else {
        return true;
    };
    journal
        .write(&Record::Skip {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            candidate_id: &last.candidate_id,
            name: &last.name,
            category: last.category,
            reason: last.reason.unwrap_or(OutcomeReason::PolicyRejected),
            blocked: last.blocked,
            production_blocked: last.production.and_then(|verdict| verdict.blocked),
        })
        .is_ok()
}

/// A record could not be written: stop before anything else, fail closed.
/// The remaining files are skipped; no `finish` is attempted.
fn journal_lost<P: CleanupPlatform>(
    mut report: ExecutionReport,
    plan: &Plan,
    from: usize,
    mode: &mut Mode<'_>,
    platform: &P,
    controls: &Controls<'_>,
) -> ExecutionReport {
    controls.cancel.close();
    report.state = ExecutionState::Failed;
    report.failure = Some(OutcomeReason::JournalUnavailable);
    report.journal_complete = false;
    finish(
        report,
        plan,
        from,
        OutcomeReason::JournalUnavailable,
        mode,
        platform,
        controls.clock_ms,
    )
}

fn push(
    report: &mut ExecutionReport,
    item: &PlanItem,
    outcome: Outcome,
    reason: Option<OutcomeReason>,
    blocked: Option<BlockReason>,
) {
    let totals = &mut report.totals;
    match outcome {
        Outcome::WouldDelete | Outcome::Deleted => {
            if outcome == Outcome::Deleted {
                totals.deleted += 1;
            } else {
                totals.would_delete += 1;
            }
            totals.logical_bytes =
                safe_bytes(totals.logical_bytes.saturating_add(item.logical_bytes));
            totals.allocated_bytes =
                safe_bytes(totals.allocated_bytes.saturating_add(item.allocated_bytes));
        }
        Outcome::Skipped => totals.skipped += 1,
        Outcome::Failed => totals.failed += 1,
    }
    report.items.push(ItemOutcome {
        candidate_id: item.candidate_id.clone(),
        name: item.name.clone(),
        category: item.category,
        outcome,
        reason,
        blocked,
        logical_bytes: safe_bytes(item.logical_bytes),
        allocated_bytes: safe_bytes(item.allocated_bytes),
        production: None,
    });
}

/// The strict production rule on the file just revalidated, read through
/// the same handle: its header (first `HEADER_LEN` bytes only) and its root.
/// Information for the user; it authorizes nothing.
fn assess<P: CleanupPlatform>(
    platform: &P,
    item: &PlanItem,
    target: &P::Target,
    seen: &Observed,
) -> ProductionVerdict {
    let mut header = [0u8; production::HEADER_LEN];
    let read = platform.read_header(target, &mut header);
    let facts = ThumbnailFacts {
        location: item.location,
        name: &item.name,
        depth: item.depth,
        identity_matches: seen.identity == item.identity,
        links: seen.links,
        attributes: seen.attributes,
        logical_bytes: seen.logical_size,
        allocated_bytes: seen.allocated_size,
        age_days: age_days(seen.times, platform.now()),
        recorded_root: item.root_identity,
        root: platform.root_facts(target),
        header: read.map(|len| &header[..len.min(header.len())]),
    };
    ProductionVerdict::new(
        production::check_thumbnail(&facts),
        production::authorize(item.location),
    )
}

/// The production checks on a file just revalidated and held for deletion:
/// the strict rule (header read through this same handle, root identity
/// recorded in the plan), the permit's root and the permit's grant,
/// authorized again. `Ok` only when all of them accept the file.
fn production_gate<P: CleanupPlatform>(
    platform: &P,
    item: &PlanItem,
    target: &P::Target,
    seen: &Observed,
    permit: &DestructivePermit,
) -> Result<ProductionVerdict, ProductionVerdict> {
    let mut header = [0u8; production::HEADER_LEN];
    let read = platform.read_header(target, &mut header);
    let root = platform.root_facts(target);
    let facts = ThumbnailFacts {
        location: item.location,
        name: &item.name,
        depth: item.depth,
        identity_matches: seen.identity == item.identity,
        links: seen.links,
        attributes: seen.attributes,
        logical_bytes: seen.logical_size,
        allocated_bytes: seen.allocated_size,
        age_days: age_days(seen.times, platform.now()),
        recorded_root: item.root_identity,
        root,
        header: read.map(|len| &header[..len.min(header.len())]),
    };
    let refused = |rule_satisfied, block| ProductionVerdict {
        rule_satisfied,
        blocked: Some(block),
        available: false,
    };
    production::check_thumbnail(&facts).map_err(|block| refused(false, block))?;
    if !root.is_ok_and(|facts| permit.root_matches(&facts)) {
        return Err(refused(true, ProductionBlock::RootIdentityMismatch));
    }
    if !permit.grants(item) {
        return Err(refused(true, ProductionBlock::CategoryNotEnabled));
    }
    Ok(ProductionVerdict {
        rule_satisfied: true,
        blocked: None,
        available: true,
    })
}

type Rejection = (OutcomeReason, Option<BlockReason>);

/// Reaches the file again from its authorized root and proves it is the same,
/// unchanged object the plan recorded, still authorized by the policy.
fn revalidate<P: CleanupPlatform>(
    platform: &P,
    item: &PlanItem,
    access: Access,
) -> Result<P::Target, Rejection> {
    let spec = item
        .location
        .spec()
        .ok_or((OutcomeReason::Unverifiable, None))?;
    let base = platform
        .resolve_base(spec.base)
        .ok_or((OutcomeReason::RootChanged, None))?;
    let root_path = spec
        .relative
        .iter()
        .fold(base, |acc, part| join(&acc, part));
    // The known folder must still lead to the root the scan walked; the
    // adapter then proves the opened object is that root.
    if validate_root(&root_path).is_err() || !same_path(&root_path, &item.root) {
        return Err((OutcomeReason::RootChanged, None));
    }
    let components = components_below(&item.root, &item.path, item.depth)
        .ok_or((OutcomeReason::Unverifiable, None))?;
    let request = TargetRequest {
        root_path: &root_path,
        expected_root: &item.root,
        components: &components,
    };
    let (target, observed) = platform
        .open_target(&request, access)
        .map_err(|error| (open_reason(error), None))?;
    check_observed(platform, item, &observed)?;
    Ok(target)
}

fn check_observed<P: CleanupPlatform>(
    platform: &P,
    item: &PlanItem,
    observed: &Observed,
) -> Result<(), Rejection> {
    if observed.delete_pending {
        return Err((OutcomeReason::Vanished, None));
    }
    if observed.identity != item.identity {
        return Err((OutcomeReason::IdentityChanged, None));
    }
    if !same_path(&observed.final_path, &item.path) {
        return Err((OutcomeReason::PathChanged, None));
    }
    if classify_file(observed.attributes, 0) != AttributeVerdict::Allowed {
        return Err((OutcomeReason::AttributesNotAllowed, None));
    }
    if observed.links != 1 {
        return Err((OutcomeReason::HardLinked, None));
    }
    if observed.attributes != item.attributes
        || observed.logical_size != Some(item.logical_bytes)
        || observed.allocated_size != Some(item.allocated_bytes)
        || observed.times != item.times
    {
        return Err((OutcomeReason::ChangedSincePlan, None));
    }
    let spec = item
        .location
        .spec()
        .ok_or((OutcomeReason::Unverifiable, None))?;
    let facts = Facts {
        location: item.location,
        reason: spec.rule.reason,
        // The executor's own checks above stand in for the scanner's.
        eligibility: Eligibility::Eligible,
        name: &item.name,
        depth: item.depth,
        logical_bytes: item.logical_bytes,
        allocated_bytes: observed.allocated_size,
        links: Some(observed.links),
        attributes: Some(observed.attributes),
        age_days: age_days(observed.times, platform.now()),
    };
    match policy::evaluate(&facts) {
        Ok(rule) if rule == item.rule => Ok(()),
        Ok(_) => Err((OutcomeReason::PolicyRejected, None)),
        Err(blocked) => Err((OutcomeReason::PolicyRejected, Some(blocked))),
    }
}

/// Check run by the platform after marking the file, through the same
/// handle. The mark itself makes the file delete-pending; everything else
/// must still be exactly what the plan recorded.
fn still_unchanged<P: CleanupPlatform>(platform: &P, item: &PlanItem, seen: &Observed) -> bool {
    let seen = Observed {
        delete_pending: false,
        ..seen.clone()
    };
    check_observed(platform, item, &seen).is_ok()
}

/// Age in whole days of the newest timestamp; `None` when any timestamp is
/// unset (<= 0). Future timestamps make the file 0 days old.
fn age_days(times: FileTimes, now: i64) -> Option<u32> {
    let stamps = [times.created, times.written, times.changed];
    if stamps.iter().any(|stamp| *stamp <= 0) {
        return None;
    }
    let newest = stamps.into_iter().max()?;
    Some(u32::try_from(now.saturating_sub(newest).max(0) / DAY).unwrap_or(u32::MAX))
}

/// Names from `root` down to `path`. The count must match the recorded depth
/// and every name must be a plain component; anything else is refused.
fn components_below(root: &str, path: &str, depth: u8) -> Option<Vec<String>> {
    if !is_within(path, root) {
        return None;
    }
    let rest = path.get(root.trim_end_matches('\\').len() + 1..)?;
    let components: Vec<String> = rest.split('\\').map(str::to_owned).collect();
    let expected = usize::from(depth) + 1;
    (components.len() == expected
        && components
            .iter()
            .all(|name| validate_component(name).is_ok()))
    .then_some(components)
}

fn open_reason(error: FsError) -> OutcomeReason {
    match error {
        FsError::NotFound => OutcomeReason::Vanished,
        FsError::InUse => OutcomeReason::InUse,
        FsError::AccessDenied => OutcomeReason::AccessDenied,
        FsError::ReparsePoint => OutcomeReason::ReparsePoint,
        FsError::IdentityMismatch => OutcomeReason::IdentityChanged,
        FsError::PathMismatch | FsError::NotADirectory => OutcomeReason::PathChanged,
        FsError::NotLocal => OutcomeReason::NotLocal,
        FsError::Unsupported | FsError::Other => OutcomeReason::Unverifiable,
    }
}

fn delete_reason(error: FsError) -> OutcomeReason {
    match error {
        FsError::InUse => OutcomeReason::InUse,
        FsError::NotFound => OutcomeReason::Vanished,
        _ => OutcomeReason::DeleteRefused,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Authorization without a start deadline (simulation, or a run that
    /// already started).
    fn authorized(cancel: &Cancellation) -> bool {
        cancel.authorize_start(None, &Instant::now).is_ok()
    }

    #[test]
    fn operation_authorization_and_cancel_have_both_orders() {
        let cancel = Cancellation::new();
        assert!(authorized(&cancel));
        assert!(cancel.request());
        assert!(!authorized(&cancel));
        assert!(cancel.close());
        assert!(!cancel.request());
        let cancel = Cancellation::new();
        assert!(cancel.request());
        assert!(!authorized(&cancel));
        assert!(cancel.close());
        let cancel = Cancellation::new();
        assert!(!cancel.close());
        assert!(!cancel.request());
        assert!(!authorized(&cancel));
    }

    /// F-03b: the deadline is part of the authorization decision, read from
    /// the given clock; cancellation takes precedence when both refuse.
    #[test]
    fn authorization_decides_the_deadline_and_cancellation_wins() {
        let origin = Instant::now();
        let deadline = origin + Duration::from_secs(60);
        let before = || deadline - Duration::from_nanos(1);
        let at = || deadline;

        let cancel = Cancellation::new();
        assert_eq!(cancel.authorize_start(Some(deadline), &before), Ok(()));
        assert_eq!(
            cancel.authorize_start(Some(deadline), &at),
            Err(OutcomeReason::StartExpired)
        );
        // Without a deadline (a started run) the same instant is fine.
        assert_eq!(cancel.authorize_start(None, &at), Ok(()));
        // Both forbid the start: the accepted cancellation decides.
        assert!(cancel.request());
        assert_eq!(
            cancel.authorize_start(Some(deadline), &at),
            Err(OutcomeReason::Cancelled)
        );
        assert!(cancel.close());
    }

    #[test]
    fn concurrent_authorization_and_cancel_are_serialized() {
        for _ in 0..32 {
            let cancel = Cancellation::new();
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                let worker = scope.spawn(|| {
                    barrier.wait();
                    authorized(&cancel)
                });
                barrier.wait();
                assert!(cancel.request());
                let _authorized_before_request = worker.join().expect("worker");
                assert!(!authorized(&cancel));
            });
            assert!(cancel.close());
        }
    }

    #[test]
    fn components_must_match_the_recorded_depth_and_be_plain_names() {
        let root = r"C:\Users\Ana\AppData\Local\Temp";
        assert_eq!(
            components_below(root, r"C:\Users\Ana\AppData\Local\Temp\a\b.tmp", 1),
            Some(vec!["a".to_owned(), "b.tmp".to_owned()])
        );
        assert_eq!(
            components_below(root, r"C:\Users\Ana\AppData\Local\Temp\a\b.tmp", 0),
            None
        );
        assert_eq!(
            components_below(root, r"C:\Users\Ana\AppData\Local\Tempo\b.tmp", 0),
            None
        );
        assert_eq!(
            components_below(root, r"C:\Users\Ana\AppData\Local\Temp\..\b.tmp", 1),
            None
        );
        assert_eq!(
            components_below(root, r"C:\Users\Ana\AppData\Local\Temp\a:s", 0),
            None
        );
        assert_eq!(components_below(root, r"C:\Other\b.tmp", 0), None);
    }

    #[test]
    fn ages_use_the_newest_timestamp_and_refuse_unset_ones() {
        let now = 1_000 * DAY;
        let times = FileTimes {
            created: now - 30 * DAY,
            written: now - 20 * DAY,
            changed: now - 15 * DAY,
        };
        assert_eq!(age_days(times, now), Some(15));
        assert_eq!(
            age_days(
                FileTimes {
                    changed: 0,
                    ..times
                },
                now
            ),
            None
        );
        assert_eq!(
            age_days(
                FileTimes {
                    changed: now + DAY,
                    ..times
                },
                now
            ),
            Some(0)
        );
    }
}
