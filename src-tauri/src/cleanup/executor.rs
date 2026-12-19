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
//! `Mode::Simulate` performs all of that with attribute-only handles and
//! reports what would happen. `Mode::Delete` needs a `DestructivePermit`,
//! which only test builds can create; the production binary can only
//! simulate.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::journal::{Journal, Record};
use super::plan::{Plan, PlanItem};
use super::policy::{self, BlockReason, Facts};
use super::port::TargetRequest;
use super::port::{Access, CleanupPlatform, DeleteError, DestructivePermit, Observed};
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
    /// this lock. A successful authorization precedes any later request;
    /// an accepted request prevents every subsequent authorization.
    fn authorize_start(&self) -> bool {
        matches!(
            *self.state.lock().unwrap_or_else(PoisonError::into_inner),
            CancelState::Open
        )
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
}

/// Runs a consumed plan. The caller holds the file-system gate.
pub fn execute<P: CleanupPlatform>(
    platform: &P,
    plan: &Plan,
    mut mode: Mode<'_>,
    controls: &Controls<'_>,
) -> ExecutionReport {
    let cancel = controls.cancel;
    let clock_ms = controls.clock_ms;
    let simulating = matches!(mode, Mode::Simulate);
    let mut report = ExecutionReport {
        plan_id: plan.id.clone(),
        scan_session_id: plan.session_id.clone(),
        mode: if simulating {
            ExecutionMode::Simulation
        } else {
            ExecutionMode::FixtureDeletion
        },
        state: ExecutionState::Completed,
        started_at: clock_ms(),
        finished_at: 0,
        items: Vec::with_capacity(plan.items.len()),
        totals: ExecutionTotals {
            selected: u32::try_from(plan.items.len()).unwrap_or(u32::MAX),
            ..ExecutionTotals::default()
        },
        failure: None,
        journal_complete: true,
    };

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
    }

    for (index, item) in plan.items.iter().enumerate() {
        controls
            .processed
            .store(u32::try_from(index).unwrap_or(u32::MAX), Ordering::Relaxed);
        if cancel.is_requested() {
            return cancelled(report, plan, index, &mut mode, platform, controls);
        }
        let access = if simulating {
            Access::Inspect
        } else {
            Access::Delete
        };
        if let Mode::Delete { permit, .. } = &mode
            && !permit.allows(&item.path)
        {
            push(
                &mut report,
                item,
                Outcome::Skipped,
                Some(OutcomeReason::OutsideFixture),
                None,
            );
            continue;
        }
        let checked = revalidate(platform, item, access).and_then(|target| {
            // Last read through the same handle right before acting. It
            // narrows the window, it does not freeze the metadata.
            let seen = platform
                .observe(&target)
                .map_err(|error| (open_reason(error), None))?;
            check_observed(platform, item, &seen)?;
            Ok(target)
        });
        // The open may have blocked: an accepted cancellation wins over
        // whatever it returned, and nothing starts for this file.
        if cancel.is_requested() {
            drop(checked);
            return cancelled(report, plan, index, &mut mode, platform, controls);
        }
        let target = match checked {
            Ok(target) => target,
            Err((reason, blocked)) => {
                push(&mut report, item, Outcome::Skipped, Some(reason), blocked);
                continue;
            }
        };
        match &mut mode {
            Mode::Simulate => {
                if !cancel.authorize_start() {
                    drop(target);
                    return cancelled(report, plan, index, &mut mode, platform, controls);
                }
                drop(target);
                push(&mut report, item, Outcome::WouldDelete, None, None);
            }
            Mode::Delete { permit, journal } => {
                // Durability precedes authorization; disk I/O never holds the cancellation lock.
                let intent = Record::Intent {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    candidate_id: &item.candidate_id,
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
                if !cancel.authorize_start() {
                    drop(target);
                    push(
                        &mut report,
                        item,
                        Outcome::Skipped,
                        Some(OutcomeReason::Cancelled),
                        None,
                    );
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
                            OutcomeReason::Cancelled,
                            &mut mode,
                            platform,
                            clock_ms,
                        );
                    }
                    return cancelled(report, plan, index + 1, &mut mode, platform, controls);
                }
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
    });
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

    #[test]
    fn operation_authorization_and_cancel_have_both_orders() {
        let cancel = Cancellation::new();
        assert!(cancel.authorize_start());
        assert!(cancel.request());
        assert!(!cancel.authorize_start());
        assert!(cancel.close());
        assert!(!cancel.request());
        let cancel = Cancellation::new();
        assert!(cancel.request());
        assert!(!cancel.authorize_start());
        assert!(cancel.close());
        let cancel = Cancellation::new();
        assert!(!cancel.close());
        assert!(!cancel.request());
        assert!(!cancel.authorize_start());
    }

    #[test]
    fn concurrent_authorization_and_cancel_are_serialized() {
        for _ in 0..32 {
            let cancel = Cancellation::new();
            let barrier = std::sync::Barrier::new(2);
            std::thread::scope(|scope| {
                let worker = scope.spawn(|| {
                    barrier.wait();
                    cancel.authorize_start()
                });
                barrier.wait();
                assert!(cancel.request());
                let _authorized_before_request = worker.join().expect("worker");
                assert!(!cancel.authorize_start());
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
