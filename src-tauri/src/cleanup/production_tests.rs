//! The production path (`execute`): consumption, permit, executor and
//! persistent journal against the in-memory file system and journal.
//!
//! What is real here: every line of the production consumption, the permit
//! (production scope), the executor and the record format. What stands in:
//! the `Grant` (a fixture grant, test builds only, instead of a
//! `ProductionCategory`, which has no values), the file system and the
//! journal store. The real adapter and the real store are exercised in
//! `tests::real` and in the store's own tests.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Barrier, Mutex, Weak};
use std::time::{Duration, Instant};

use super::executor::{ExecutionReport, ExecutionState, Outcome, OutcomeReason};
use super::fake::{
    FakeCleanupPlatform, FakeRunJournal, JournalStage, LOCAL, ROOT_IDENTITY, StubSource, sample,
};
use super::journal::{self, JournalProblem};
use super::manager::{CleanupError, CleanupManager, RunState, START_WINDOW, wait_for_execution};
use super::plan::{MAX_PLAN_ITEMS, PLAN_TTL, PlanState};
use super::port::{Access, JournalError, RootFacts};
use super::production::{ProductionBlock, expected_cache_type, thumbnail_header};
use crate::activity::{Activity, Gate};
use crate::scanner::{FileIdentity, FsError, RootLocation};

const SESSION: &str = "scan-0001";

type Manager = CleanupManager<FakeCleanupPlatform, StubSource>;

struct Harness {
    manager: Arc<Manager>,
    source: Arc<StubSource>,
    gate: Arc<Gate>,
    journal: FakeRunJournal,
}

impl Harness {
    fn new() -> Self {
        let source = StubSource::new(SESSION);
        let gate = Gate::new();
        let manager = Arc::new(CleanupManager::new(
            FakeCleanupPlatform::new(),
            Arc::clone(&source),
            Arc::clone(&gate),
        ));
        Self {
            manager,
            source,
            gate,
            journal: FakeRunJournal::default(),
        }
    }

    fn platform(&self) -> &FakeCleanupPlatform {
        self.manager.platform_for_tests()
    }

    /// A thumbnail cache file that satisfies the strict rule.
    fn thumb(&self, id: &str, name: &str) -> String {
        let entry = sample(RootLocation::ExplorerCache, &[], name);
        let path = entry.found.path.clone();
        self.platform().add(&path, entry.observed);
        self.source.insert(id, entry.found);
        let cache_type = expected_cache_type(name).unwrap_or(0);
        self.platform()
            .set_header(&path, &thumbnail_header(cache_type, 24));
        path
    }

    fn temp(&self, id: &str, name: &str) -> String {
        let entry = sample(RootLocation::UserTemp, &[], name);
        let path = entry.found.path.clone();
        self.platform().add(&path, entry.observed);
        self.source.insert(id, entry.found);
        path
    }

    fn plan(&self, ids: &[&str]) -> super::PlanPreview {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        self.manager.create_plan(SESSION, &ids).expect("plan")
    }

    fn start(&self, plan: &super::PlanPreview) -> Result<super::ExecutionStatus, CleanupError> {
        self.manager.execute_with_fixture_grant(
            &plan.plan_id,
            &plan.confirmation,
            self.journal.clone(),
            LOCAL,
        )
    }

    fn run(&self, plan: &super::PlanPreview) -> ExecutionReport {
        self.start(plan).expect("starts");
        self.settle(&plan.plan_id)
    }

    fn settle(&self, plan_id: &str) -> ExecutionReport {
        wait_for_execution(&self.manager, plan_id, Duration::from_secs(5))
            .expect("status")
            .report
            .expect("report")
    }

    fn deleted(&self) -> Vec<String> {
        self.platform().deleted.lock().expect("deleted").clone()
    }

    /// Nothing left behind by a refused or finished run.
    fn assert_released(&self) {
        assert!(!self.journal.state.locked.load(Ordering::SeqCst), "lock");
        assert_eq!(self.gate.current(), None, "gate");
    }

    fn plan_state(&self, plan_id: &str) -> Result<PlanState, CleanupError> {
        self.manager.plan(plan_id).map(|preview| preview.state)
    }
}

fn outcome_of(report: &ExecutionReport, id: &str) -> (Outcome, Option<OutcomeReason>) {
    let item = report
        .items
        .iter()
        .find(|item| item.candidate_id == id)
        .expect("item reported");
    (item.outcome, item.reason)
}

fn blocked_by(report: &ExecutionReport, id: &str) -> Option<ProductionBlock> {
    report
        .items
        .iter()
        .find(|item| item.candidate_id == id)
        .and_then(|item| item.production)
        .and_then(|verdict| verdict.blocked)
}

fn record_bytes(lines: &[serde_json::Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(serde_json::to_vec(line).expect("json"));
        bytes.push(b'\n');
    }
    bytes
}

// ------------------------------------------------------------ happy path

#[test]
fn a_production_plan_deletes_only_its_verified_files_and_records_everything() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    // Sentinels outside the plan: same folder, the index, another location.
    let sentinel = h.thumb("s", "thumbcache_32.db");
    let index = h.thumb("i", "thumbcache_idx.db");
    let temp = h.temp("t", "keep.tmp");
    let plan = h.plan(&["a", "b"]);
    let report = h.run(&plan);

    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(report.mode, super::ExecutionMode::Production);
    assert_eq!(outcome_of(&report, "a"), (Outcome::Deleted, None));
    assert_eq!(outcome_of(&report, "b"), (Outcome::Deleted, None));
    assert_eq!(h.deleted(), [a.clone(), b.clone()]);
    for kept in [&sentinel, &index, &temp] {
        assert!(h.platform().exists(kept), "{kept}");
    }
    // Every file opened for deletion with the header read by that handle.
    let opened = h.platform().opened.lock().expect("opened").clone();
    assert!(opened.contains(&(a.clone(), Access::DeleteWithHeader)));
    assert!(
        opened
            .iter()
            .all(|(_, access)| *access == Access::DeleteWithHeader)
    );
    // Durable records in order, read back as one completed run.
    let types = h.journal.types(&plan.plan_id);
    assert_eq!(
        types,
        ["begin", "intent", "outcome", "intent", "outcome", "finish"]
    );
    let lines = h.journal.records(&plan.plan_id).expect("record");
    assert_eq!(lines[0]["mode"], "production");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert_eq!(summary.deleted, 2);
    // The plan is spent and the run released everything.
    assert_eq!(h.plan_state(&plan.plan_id), Err(CleanupError::PlanConsumed));
    h.assert_released();
}

// ------------------------------------------------- consumption, refusals

#[test]
fn a_wrong_confirmation_consumes_nothing_and_releases_everything() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    assert_eq!(
        h.manager
            .execute_with_fixture_grant(&plan.plan_id, "not-the-code", h.journal.clone(), LOCAL)
            .err(),
        Some(CleanupError::ConfirmationMismatch)
    );
    h.assert_released();
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    assert!(h.journal.records(&plan.plan_id).is_none());
    // Still usable with the right code.
    assert_eq!(h.run(&plan).state, ExecutionState::Completed);
}

#[test]
fn expired_plans_and_stale_sessions_are_refused_without_a_record() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.manager
        .age_current_plan(PLAN_TTL + Duration::from_secs(1));
    assert_eq!(h.start(&plan).err(), Some(CleanupError::PlanExpired));
    h.assert_released();

    let plan = h.plan(&["a"]);
    h.source.replace_session("scan-0002");
    assert_eq!(h.start(&plan).err(), Some(CleanupError::StaleSession));
    h.assert_released();
    assert!(h.deleted().is_empty());
    assert!(h.journal.state.records.lock().expect("records").is_empty());
}

#[test]
fn a_plan_is_consumed_once_even_by_concurrent_confirmations() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    let barrier = Barrier::new(2);
    let results: Vec<_> = std::thread::scope(|scope| {
        let attempts: Vec<_> = (0..2)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    h.start(&plan)
                })
            })
            .collect();
        attempts
            .into_iter()
            .map(|attempt| attempt.join().expect("thread"))
            .collect()
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    for refused in results.iter().filter_map(|result| result.as_ref().err()) {
        assert!(
            matches!(
                refused,
                CleanupError::OtherInstanceRunning
                    | CleanupError::AlreadyRunning
                    | CleanupError::PlanConsumed
            ),
            "{refused:?}"
        );
    }
    let report = h.settle(&plan.plan_id);
    assert_eq!(report.totals.deleted, 1);
    // A repeated confirmation after the run: spent, never Ready again.
    assert_eq!(h.start(&plan).err(), Some(CleanupError::PlanConsumed));
    h.assert_released();
}

#[test]
fn mixed_plans_are_refused_and_left_intact() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    h.temp("t", "one.tmp");
    let plan = h.plan(&["a", "t"]);
    assert_eq!(h.start(&plan).err(), Some(CleanupError::MixedCategories));
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    h.assert_released();
    assert!(h.deleted().is_empty());
}

#[test]
fn categories_without_a_grant_and_files_outside_the_rule_are_refused() {
    let h = Harness::new();
    // The real authority: no production category exists.
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    assert_eq!(
        h.manager
            .execute(&plan.plan_id, &plan.confirmation, h.journal.clone())
            .err(),
        Some(CleanupError::CategoryNotEnabled)
    );
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    h.assert_released();

    // A location without a production rule, even with a fixture grant.
    h.temp("t", "one.tmp");
    let plan = h.plan(&["t"]);
    assert_eq!(h.start(&plan).err(), Some(CleanupError::CategoryNotEnabled));

    // The index is in the rule's location but not in its closed list.
    h.thumb("i", "thumbcache_idx.db");
    let plan = h.plan(&["i"]);
    assert_eq!(
        h.start(&plan).err(),
        Some(CleanupError::ProductionRuleNotMet)
    );
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    h.assert_released();
    assert!(h.deleted().is_empty());
    assert!(h.journal.state.records.lock().expect("records").is_empty());
}

#[test]
fn a_plan_without_a_recorded_root_identity_is_refused() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    h.platform().set_root(Err(FsError::AccessDenied));
    let plan = h.plan(&["a"]);
    assert_eq!(h.start(&plan).err(), Some(CleanupError::RootUnverified));
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    h.assert_released();
}

#[test]
fn a_worker_that_cannot_start_ends_failed_and_spends_the_plan() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.manager.fail_next_spawn();
    let status = h.start(&plan).expect("consumed");
    assert_eq!(status.state, RunState::Failed);
    let report = status.report.expect("report");
    assert_eq!(report.failure, Some(OutcomeReason::WorkerUnavailable));
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::WorkerUnavailable))
    );
    assert!(h.platform().exists(&a));
    assert!(h.journal.records(&plan.plan_id).is_none());
    h.assert_released();
    assert_eq!(h.start(&plan).err(), Some(CleanupError::PlanConsumed));
    // A cancellation after the terminal state is refused.
    let after = h.manager.cancel(&plan.plan_id).expect("status");
    assert_eq!(after.state, RunState::Failed);
}

// ------------------------------------------------------------ the journal

#[test]
fn journal_failures_before_consumption_leave_the_plan_intact() {
    for (stage, error, expected) in [
        (
            JournalStage::Capacity,
            JournalError::Exhausted,
            CleanupError::JournalExhausted,
        ),
        (
            JournalStage::Capacity,
            JournalError::Unavailable,
            CleanupError::JournalUnavailable,
        ),
        (
            JournalStage::Lock,
            JournalError::Unavailable,
            CleanupError::JournalUnavailable,
        ),
    ] {
        let h = Harness::new();
        h.thumb("a", "thumbcache_256.db");
        let plan = h.plan(&["a"]);
        h.journal.fail(stage, error);
        assert_eq!(h.start(&plan).err(), Some(expected), "{stage:?}");
        assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
        h.assert_released();
    }
}

#[test]
fn another_instance_holding_the_lock_blocks_before_the_gate() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.journal.state.lock_held.store(true, Ordering::SeqCst);
    assert_eq!(
        h.start(&plan).err(),
        Some(CleanupError::OtherInstanceRunning)
    );
    assert_eq!(h.gate.current(), None);
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    h.journal.state.lock_held.store(false, Ordering::SeqCst);
    assert_eq!(h.run(&plan).state, ExecutionState::Completed);
}

#[test]
fn plan_preconditions_are_reported_before_journal_lock_and_gate() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    h.temp("t", "one.tmp");
    h.journal.state.lock_held.store(true, Ordering::SeqCst);
    h.journal
        .fail(JournalStage::Capacity, JournalError::Exhausted);
    let plan = h.plan(&["a"]);
    assert_eq!(
        h.manager
            .execute_with_fixture_grant(&plan.plan_id, "wrong", h.journal.clone(), LOCAL)
            .err(),
        Some(CleanupError::ConfirmationMismatch)
    );
    let mixed = h.plan(&["a", "t"]);
    assert_eq!(h.start(&mixed).err(), Some(CleanupError::MixedCategories));
    // A valid plan then meets the journal, before the instance lock.
    let plan = h.plan(&["a"]);
    assert_eq!(h.start(&plan).err(), Some(CleanupError::JournalExhausted));
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
}

#[test]
fn the_lock_is_held_for_the_whole_run() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let journal = h.journal.clone();
    let observed = Arc::new(std::sync::Mutex::new(None));
    let seen = Arc::clone(&observed);
    *h.platform().on_mark.lock().expect("hook") = Some(Box::new(move |_| {
        *seen.lock().expect("seen") = Some(journal.state.locked.load(Ordering::SeqCst));
    }));
    let plan = h.plan(&["a"]);
    h.run(&plan);
    assert_eq!(*observed.lock().expect("seen"), Some(true));
    assert!(!h.platform().exists(&a));
    h.assert_released();
}

#[test]
fn a_record_that_cannot_be_created_spends_the_plan_and_deletes_nothing() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.journal
        .fail(JournalStage::Create, JournalError::Unavailable);
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::JournalUnavailable));
    assert!(h.platform().exists(&a));
    assert!(h.journal.records(&plan.plan_id).is_none());
    assert_eq!(h.start(&plan).err(), Some(CleanupError::PlanConsumed));
    h.assert_released();
}

#[test]
fn a_failed_record_at_any_stage_stops_before_the_next_deletion() {
    // begin, first intent, first outcome (after the first deletion).
    for (write, deleted) in [(0usize, 0usize), (1, 0), (2, 1)] {
        let h = Harness::new();
        h.thumb("a", "thumbcache_256.db");
        h.thumb("b", "thumbcache_96.db");
        let plan = h.plan(&["a", "b"]);
        h.journal
            .fail(JournalStage::Write(write), JournalError::Unavailable);
        let report = h.run(&plan);
        assert_eq!(report.state, ExecutionState::Failed, "write {write}");
        assert_eq!(report.failure, Some(OutcomeReason::JournalUnavailable));
        assert!(!report.journal_complete);
        assert_eq!(h.deleted().len(), deleted, "write {write}");
        h.assert_released();
    }
}

#[test]
fn the_worst_authorized_plan_fits_in_one_record() {
    use super::plan::{Plan, PlanItem};
    use super::policy;
    // Longest id (64 bytes) and longest name the record accepts (255
    // characters of four UTF-8 bytes), for the largest plan.
    let long_id = "f".repeat(64);
    let long_name = "\u{1F600}".repeat(255);
    let entry = sample(RootLocation::ExplorerCache, &[], "thumbcache_256.db");
    let rule = policy::evaluate(&policy::Facts::of(&entry.found)).expect("authorized");
    let mut item = PlanItem::new(long_id, &entry.found, rule).expect("item");
    item.name = long_name;
    let plan = Plan {
        id: "plan-0123456789abcdef0123456789abcdef".to_owned(),
        session_id: "s".repeat(64),
        confirmation: "c".to_owned(),
        items: vec![item; MAX_PLAN_ITEMS].into(),
        rejected: Vec::new(),
        duplicates: 0,
        created: std::time::Instant::now(),
        created_at_ms: 0,
        state: PlanState::Ready,
    };
    let bound = super::executor::journal_bound(&plan);
    assert!(
        bound <= journal::MAX_FILE_BYTES,
        "{bound} > {}",
        journal::MAX_FILE_BYTES
    );
}

// -------------------------------------------------- per-file revalidation

#[test]
fn every_production_check_skips_the_file_and_keeps_it() {
    let h = Harness::new();
    let ok = h.thumb("ok", "thumbcache_16.db");
    let moved = h.thumb("id", "thumbcache_32.db");
    let bad_header = h.thumb("hdr", "thumbcache_48.db");
    let short = h.thumb("short", "thumbcache_96.db");
    let reparse = h.thumb("rp", "thumbcache_256.db");
    let linked = h.thumb("hl", "thumbcache_768.db");
    let busy = h.thumb("busy", "thumbcache_1280.db");
    let plan = h.plan(&["ok", "id", "hdr", "short", "rp", "hl", "busy"]);
    h.platform().update(&moved, |file| {
        file.observed.identity = FileIdentity {
            volume_serial: 7,
            file_id: [0x55; 16],
        };
    });
    h.platform()
        .set_header(&bad_header, b"XXXX not a thumbnail cache");
    h.platform().set_header(&short, b"CMMM");
    h.platform().update(&reparse, |file| {
        file.open_error = Some(FsError::ReparsePoint)
    });
    h.platform().update(&linked, |file| file.observed.links = 2);
    h.platform().update(&busy, |file| file.in_use = true);

    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(outcome_of(&report, "ok"), (Outcome::Deleted, None));
    assert_eq!(
        outcome_of(&report, "id"),
        (Outcome::Skipped, Some(OutcomeReason::IdentityChanged))
    );
    for (id, block) in [
        ("hdr", ProductionBlock::FormatNotRecognized),
        ("short", ProductionBlock::HeaderTruncated),
    ] {
        assert_eq!(
            outcome_of(&report, id),
            (Outcome::Skipped, Some(OutcomeReason::ProductionRejected))
        );
        assert_eq!(blocked_by(&report, id), Some(block));
    }
    assert_eq!(
        outcome_of(&report, "rp"),
        (Outcome::Skipped, Some(OutcomeReason::ReparsePoint))
    );
    assert_eq!(
        outcome_of(&report, "hl"),
        (Outcome::Skipped, Some(OutcomeReason::HardLinked))
    );
    assert_eq!(
        outcome_of(&report, "busy"),
        (Outcome::Skipped, Some(OutcomeReason::InUse))
    );
    assert_eq!(h.deleted(), [ok]);
    for kept in [&moved, &bad_header, &short, &reparse, &linked, &busy] {
        assert!(h.platform().exists(kept), "{kept}");
    }
}

#[test]
fn a_root_that_changed_since_the_plan_skips_every_file() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.platform().set_root(Ok(RootFacts {
        identity: FileIdentity {
            volume_serial: ROOT_IDENTITY.volume_serial,
            file_id: [0x11; 16],
        },
        ntfs: true,
        local_fixed: true,
    }));
    let report = h.run(&plan);
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::ProductionRejected))
    );
    assert_eq!(
        blocked_by(&report, "a"),
        Some(ProductionBlock::RootIdentityMismatch)
    );
    assert!(h.platform().exists(&a));

    // Same identity on a volume that is no longer NTFS.
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.platform().set_root(Ok(RootFacts {
        identity: ROOT_IDENTITY,
        ntfs: false,
        local_fixed: true,
    }));
    let report = h.run(&plan);
    assert_eq!(
        blocked_by(&report, "a"),
        Some(ProductionBlock::UnsupportedVolume)
    );
    assert!(h.platform().exists(&a));
}

// ---------------------------------------------------------- start deadline

/// Monotonic clock of the production runs under test: moves only when a
/// test advances it, so a deadline passes at an exact point without waits.
#[derive(Clone)]
struct TestClock {
    origin: Instant,
    offset: Arc<Mutex<Duration>>,
}

impl TestClock {
    fn install(h: &Harness) -> Self {
        let clock = Self {
            origin: Instant::now(),
            offset: Arc::default(),
        };
        let reader = clock.clone();
        h.manager.set_monotonic(Arc::new(move || reader.now()));
        clock
    }

    fn now(&self) -> Instant {
        self.origin + *self.offset.lock().expect("clock")
    }

    /// Moves the clock past any start window used in these tests.
    fn expire(&self) {
        *self.offset.lock().expect("clock") += START_WINDOW + Duration::from_secs(1);
    }
}

fn summary_of(h: &Harness, plan_id: &str) -> journal::Summary {
    let lines = h.journal.records(plan_id).expect("record");
    journal::summarize(&record_bytes(&lines), plan_id)
}

#[test]
fn an_expired_start_leaves_no_record_and_deletes_nothing() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    h.manager.set_start_window(Duration::ZERO);
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::StartExpired));
    assert!(h.platform().exists(&a));
    assert!(h.journal.records(&plan.plan_id).is_none());
    assert_eq!(h.start(&plan).err(), Some(CleanupError::PlanConsumed));
    h.assert_released();
}

#[test]
fn a_deadline_passing_while_the_record_is_created_still_stops_before_begin() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    let clock = TestClock::install(&h);
    let advance = clock.clone();
    *h.journal.state.on_create.lock().expect("hook") = Some(Box::new(move || advance.expire()));
    let report = h.run(&plan);
    assert_eq!(report.failure, Some(OutcomeReason::StartExpired));
    assert!(h.platform().exists(&a));
    // The record exists but holds nothing: no `begin`, no deletion. The
    // history reads it as damaged (needs attention), never as a success.
    assert_eq!(h.journal.records(&plan.plan_id), Some(Vec::new()));
    h.assert_released();
}

/// F-03b (6): once the first operation is authorized the start deadline no
/// longer applies, not even to the authorizations of later files.
#[test]
fn the_start_deadline_never_cuts_a_started_run_short() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    // The first operation is authorized in time; the deadline passes while
    // it runs, before the second file is reached.
    let clock = TestClock::install(&h);
    let advance = clock.clone();
    *h.platform().on_mark.lock().expect("hook") = Some(Box::new(move |_| advance.expire()));
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(report.failure, None);
    assert_eq!(report.totals.deleted, 2);
    assert!(
        clock.now() >= clock.origin + START_WINDOW,
        "deadline passed"
    );
    assert_eq!(
        h.journal.types(&plan.plan_id),
        ["begin", "intent", "outcome", "intent", "outcome", "finish"]
    );
    let summary = summary_of(&h, &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert!(summary.uncertain.is_empty());
}

/// F-03: the deadline passes while `begin` is persisted. Nothing is deleted
/// and a valid `finish` closes the record.
#[test]
fn a_deadline_passing_after_begin_records_a_valid_finish_and_deletes_nothing() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    let clock = TestClock::install(&h);
    *h.journal.state.on_write.lock().expect("hook") = Some(Box::new(move |index| {
        if index == 0 {
            clock.expire();
        }
    }));
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::StartExpired));
    assert!(report.journal_complete);
    assert!(h.platform().exists(&a) && h.platform().exists(&b));
    assert!(
        h.platform().opened.lock().expect("opened").is_empty(),
        "no file opened"
    );
    assert_eq!(h.journal.types(&plan.plan_id), ["begin", "finish"]);
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert_eq!(summary.terminal, Some(ExecutionState::Failed));
    assert_eq!((summary.deleted, summary.skipped), (0, 2));
    h.assert_released();
}

/// F-03: the deadline passes while the first file is revalidated, after the
/// check that follows `begin`: the check before the first `intent` stops it.
#[test]
fn a_deadline_passing_before_the_first_intent_stops_without_deleting() {
    let h = Harness::new();
    let refused = h.thumb("hdr", "thumbcache_48.db");
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["hdr", "a"]);
    h.platform()
        .set_header(&refused, b"XXXX not a thumbnail cache");
    let clock = TestClock::install(&h);
    let target = a.clone();
    *h.platform().on_open.lock().expect("hook") = Some(Box::new(move |path| {
        if path.eq_ignore_ascii_case(&target) {
            clock.expire();
        }
    }));
    let report = h.run(&plan);
    assert_eq!(report.failure, Some(OutcomeReason::StartExpired));
    assert!(h.platform().exists(&a) && h.platform().exists(&refused));
    // The refusal before it is kept; then a valid `finish`, no `intent`.
    assert_eq!(h.journal.types(&plan.plan_id), ["begin", "skip", "finish"]);
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert_eq!(summary.intents, 0);
    assert_eq!(summary.rejections.len(), 1);
    h.assert_released();
}

/// The record of a run stopped by its start deadline at the authorization
/// of the first file: durable `intent`, then `outcome` skipped/startExpired,
/// then a valid `finish`. Nothing deleted, nothing uncertain (F-03b 4, 5).
fn assert_expired_at_authorization(h: &Harness, report: &ExecutionReport, plan_id: &str) {
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::StartExpired));
    assert!(report.journal_complete);
    assert_eq!(
        outcome_of(report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::StartExpired))
    );
    assert_eq!(
        outcome_of(report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::StartExpired))
    );
    assert!(h.deleted().is_empty(), "nothing deleted");
    assert_eq!(
        h.journal.types(plan_id),
        ["begin", "intent", "outcome", "finish"]
    );
    let lines = h.journal.records(plan_id).expect("record");
    assert!(lines[2].to_string().contains("\"startExpired\""));
    let summary = summary_of(h, plan_id);
    assert_eq!(summary.problem, None);
    assert!(summary.uncertain.is_empty(), "no artificial uncertainty");
    assert_eq!(summary.terminal, Some(ExecutionState::Failed));
    assert_eq!(
        (
            summary.intents,
            summary.outcomes,
            summary.deleted,
            summary.skipped
        ),
        (1, 1, 0, 2)
    );
    h.assert_released();
}

/// F-03b (1), the audit's reproduction: the deadline passes while the first
/// `intent` is persisted, after every earlier check. The authorization
/// refuses it; before the fix the file was deleted.
#[test]
fn a_deadline_passing_while_the_first_intent_is_persisted_refuses_the_operation() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    let clock = TestClock::install(&h);
    // Record 0 is `begin`, record 1 the first `intent`.
    *h.journal.state.on_write.lock().expect("hook") = Some(Box::new(move |index| {
        if index == 1 {
            clock.expire();
        }
    }));
    let report = h.run(&plan);
    assert!(h.platform().exists(&a) && h.platform().exists(&b));
    assert_expired_at_authorization(&h, &report, &plan.plan_id);
}

/// F-03b (2): the deadline is reached exactly at the authorization's own
/// reading of the clock (the first one after the `intent` is durable);
/// every earlier check saw it in time. Reaching it counts as passed.
#[test]
fn a_deadline_reached_right_at_the_authorization_refuses_the_operation() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    let origin = Instant::now();
    let journal = h.journal.clone();
    let plan_id = plan.plan_id.clone();
    h.manager.set_monotonic(Arc::new(move || {
        let durable_intent = journal.types(&plan_id).iter().any(|kind| kind == "intent");
        if durable_intent {
            origin + START_WINDOW
        } else {
            origin
        }
    }));
    let report = h.run(&plan);
    assert!(h.platform().exists(&a));
    assert_expired_at_authorization(&h, &report, &plan.plan_id);
}

/// F-03b (3): a cancellation and the deadline both forbid the first start.
/// Cancellation takes precedence (an accepted request always ends the run as
/// cancelled, C-01); nothing is deleted and the record is valid.
#[test]
fn a_cancel_and_an_expired_deadline_together_end_the_run_as_cancelled() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    let clock = TestClock::install(&h);
    let cancel = cancel_from(&h.manager, &plan.plan_id);
    *h.journal.state.on_write.lock().expect("hook") = Some(Box::new(move |index| {
        if index == 1 {
            clock.expire();
            cancel("");
        }
    }));
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert!(h.platform().exists(&a) && h.platform().exists(&b));
    assert_eq!(
        h.journal.types(&plan.plan_id),
        ["begin", "intent", "outcome", "finish"]
    );
    let summary = summary_of(&h, &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert!(summary.uncertain.is_empty());
    assert_eq!(summary.terminal, Some(ExecutionState::Cancelled));
    h.assert_released();
}

/// F-03b (7): the start is refused for the deadline but its `outcome`
/// cannot be written. The run stops fail-closed without deleting or opening
/// anything else; the record keeps the unanswered `intent`, which the reader
/// can only report as unproven (it never claims a deletion).
#[test]
fn an_unrecorded_refusal_of_an_unstarted_operation_stops_without_deleting() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    let clock = TestClock::install(&h);
    *h.journal.state.on_write.lock().expect("hook") = Some(Box::new(move |index| {
        if index == 1 {
            clock.expire();
        }
    }));
    h.journal
        .fail(JournalStage::Write(2), JournalError::Unavailable);
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::JournalUnavailable));
    assert!(!report.journal_complete);
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::StartExpired))
    );
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::StartExpired))
    );
    assert!(h.deleted().is_empty());
    assert!(h.platform().exists(&a) && h.platform().exists(&b));
    let opened = h.platform().opened.lock().expect("opened").clone();
    assert!(opened.iter().all(|(path, _)| path.eq_ignore_ascii_case(&a)));
    assert_eq!(h.journal.types(&plan.plan_id), ["begin", "intent"]);
    let summary = summary_of(&h, &plan.plan_id);
    assert!(summary.problem.is_some(), "never read as finished");
    assert_eq!(summary.deleted, 0);
    // Exactly one unproven operation: the first file's unanswered `intent`.
    assert_eq!(
        summary.uncertain.len(),
        1,
        "exactly one uncertain operation"
    );
    assert_eq!(summary.uncertain[0].name, "thumbcache_256.db");
    h.assert_released();
}

/// Capacity: another instance fills the journal between the first check
/// and our instance lock. The check repeated under the lock refuses before
/// the plan is consumed.
#[test]
fn capacity_is_checked_again_under_the_instance_lock_before_consuming() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    let journal = h.journal.clone();
    *h.journal.state.on_lock.lock().expect("hook") = Some(Box::new(move || {
        journal.fail(JournalStage::Capacity, JournalError::Exhausted);
    }));
    assert_eq!(h.start(&plan).err(), Some(CleanupError::JournalExhausted));
    assert_eq!(h.plan_state(&plan.plan_id), Ok(PlanState::Ready));
    assert!(h.platform().exists(&a));
    assert!(h.journal.records(&plan.plan_id).is_none());
    h.assert_released();
}

// ------------------------------------------------------------ cancellation

/// Cancels `plan_id` from inside a platform hook (the operation of the
/// first file is then in a known state).
fn cancel_from(manager: &Arc<Manager>, plan_id: &str) -> impl Fn(&str) + Send + 'static {
    let manager: Weak<Manager> = Arc::downgrade(manager);
    let plan_id = plan_id.to_owned();
    move |_| {
        if let Some(manager) = manager.upgrade() {
            let _ = manager.cancel(&plan_id);
        }
    }
}

#[test]
fn a_cancel_before_an_operation_starts_deletes_nothing() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    *h.platform().on_open.lock().expect("hook") =
        Some(Box::new(cancel_from(&h.manager, &plan.plan_id)));
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert!(h.platform().exists(&a) && h.platform().exists(&b));
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert!(summary.uncertain.is_empty());
    h.assert_released();
}

#[test]
fn a_cancel_after_an_operation_started_lets_it_finish_and_stops_the_rest() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    *h.platform().on_mark.lock().expect("hook") =
        Some(Box::new(cancel_from(&h.manager, &plan.plan_id)));
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert_eq!(outcome_of(&report, "a"), (Outcome::Deleted, None));
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert!(!h.platform().exists(&a));
    assert!(h.platform().exists(&b));
    // Partial results are kept in the record.
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert_eq!(summary.deleted, 1);
    h.assert_released();
}

#[test]
fn an_unreverted_mark_is_recorded_as_uncertain_next_to_partial_results() {
    let h = Harness::new();
    let a = h.thumb("a", "thumbcache_256.db");
    let b = h.thumb("b", "thumbcache_96.db");
    let plan = h.plan(&["a", "b"]);
    let second = b.clone();
    *h.platform().mutate_on_mark.lock().expect("hook") = Some(Box::new(move |seen| {
        if seen.final_path.eq_ignore_ascii_case(&second) {
            seen.attributes |= 0x2; // hidden, through a handle opened before
        }
    }));
    h.platform().fail_unmark.store(true, Ordering::Relaxed);
    let report = h.run(&plan);
    assert_eq!(outcome_of(&report, "a"), (Outcome::Deleted, None));
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Failed, Some(OutcomeReason::DeleteUncertain))
    );
    assert!(!h.platform().exists(&a));
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert_eq!(summary.uncertain.len(), 1);
    assert_eq!(summary.uncertain[0].name, "thumbcache_96.db");
}

#[test]
fn an_interrupted_run_reads_back_as_uncertain() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    // The process "dies" after the intent: its outcome never reaches disk.
    h.journal
        .fail(JournalStage::Write(2), JournalError::Unavailable);
    h.run(&plan);
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, Some(JournalProblem::Unfinished));
    assert_eq!(summary.uncertain.len(), 1);
}

#[test]
fn scans_cannot_start_while_a_production_run_holds_the_gate() {
    let h = Harness::new();
    h.thumb("a", "thumbcache_256.db");
    let plan = h.plan(&["a"]);
    let gate = Arc::clone(&h.gate);
    let during = Arc::new(std::sync::Mutex::new(None));
    let seen = Arc::clone(&during);
    *h.platform().on_mark.lock().expect("hook") = Some(Box::new(move |_| {
        *seen.lock().expect("seen") = Some(gate.begin(Activity::Scan).err());
    }));
    h.run(&plan);
    assert_eq!(*during.lock().expect("seen"), Some(Some(Activity::Cleanup)));
    h.assert_released();
}

// ------------------------------------------- persisted refusals (F-01)

#[test]
fn refusal_causes_survive_in_the_record_and_the_history() {
    use super::history::{self, Activity, RunStatus, StoredRun};
    let h = Harness::new();
    let ok = h.thumb("ok", "thumbcache_16.db");
    let bad = h.thumb("hdr", "thumbcache_48.db");
    let short = h.thumb("short", "thumbcache_96.db");
    let plan = h.plan(&["ok", "hdr", "short"]);
    h.platform().set_header(&bad, b"XXXX not a thumbnail cache");
    h.platform().set_header(&short, b"CMMM");
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(h.deleted(), [ok]);

    let lines = h.journal.records(&plan.plan_id).expect("record");
    assert_eq!(
        h.journal.types(&plan.plan_id),
        ["begin", "intent", "outcome", "skip", "skip", "finish"]
    );
    assert_eq!(lines[3]["productionBlocked"], "formatNotRecognized");
    assert_eq!(lines[4]["productionBlocked"], "headerTruncated");

    // Read back as after a restart: only the bytes on disk.
    let bytes = record_bytes(&lines);
    let summary = journal::summarize(&bytes, &plan.plan_id);
    assert_eq!(summary.problem, None);
    assert_eq!((summary.deleted, summary.skipped), (1, 2));
    let causes: Vec<_> = summary
        .rejections
        .iter()
        .map(|item| (item.name.as_str(), item.reason, item.production_blocked))
        .collect();
    assert_eq!(
        causes,
        [
            (
                "thumbcache_48.db",
                OutcomeReason::ProductionRejected,
                Some(ProductionBlock::FormatNotRecognized)
            ),
            (
                "thumbcache_96.db",
                OutcomeReason::ProductionRejected,
                Some(ProductionBlock::HeaderTruncated)
            ),
        ]
    );
    let run = StoredRun {
        plan_id: plan.plan_id.clone(),
        activity: Activity::Idle,
        content: Ok(bytes),
    };
    let entry = history::classify(&run, false);
    assert_eq!(entry.status, RunStatus::Completed);
    assert_eq!(entry.rejections, summary.rejections);
}

#[test]
fn every_refusal_before_acting_is_recorded_with_its_own_cause() {
    let h = Harness::new();
    let moved = h.thumb("id", "thumbcache_32.db");
    let busy = h.thumb("busy", "thumbcache_1280.db");
    let plan = h.plan(&["id", "busy"]);
    h.platform().update(&moved, |file| {
        file.observed.identity = FileIdentity {
            volume_serial: 7,
            file_id: [0x55; 16],
        };
    });
    h.platform().update(&busy, |file| file.in_use = true);
    h.run(&plan);
    let lines = h.journal.records(&plan.plan_id).expect("record");
    let summary = journal::summarize(&record_bytes(&lines), &plan.plan_id);
    assert_eq!(summary.problem, None);
    let causes: Vec<_> = summary
        .rejections
        .iter()
        .map(|item| (item.reason, item.production_blocked))
        .collect();
    assert_eq!(
        causes,
        [
            (OutcomeReason::IdentityChanged, None),
            (OutcomeReason::InUse, None)
        ]
    );
}

#[test]
fn a_refusal_that_cannot_be_recorded_stops_the_run() {
    let h = Harness::new();
    let bad = h.thumb("hdr", "thumbcache_48.db");
    let after = h.thumb("ok", "thumbcache_96.db");
    let plan = h.plan(&["hdr", "ok"]);
    h.platform().set_header(&bad, b"XXXX not a thumbnail cache");
    // Write 0 is `begin`, write 1 the `skip` of the first file.
    h.journal
        .fail(JournalStage::Write(1), JournalError::Unavailable);
    let report = h.run(&plan);
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::JournalUnavailable));
    assert!(h.platform().exists(&after), "nothing after the lost record");
    assert!(h.deleted().is_empty());
}

/// A minimal production record around `lines`, for the reader's checks.
fn production_record(mode: &str, middle: &[serde_json::Value], skipped: u32) -> Vec<u8> {
    let mut lines = vec![serde_json::json!({
        "type": "begin", "planId": "plan-00000000000000000000000000000001",
        "scanSessionId": "s", "mode": mode, "startedAt": 1, "files": 2,
        "estimatedLogicalBytes": 0, "estimatedAllocatedBytes": 0
    })];
    lines.extend_from_slice(middle);
    lines.push(serde_json::json!({
        "type": "finish", "state": "completed", "finishedAt": 2, "deleted": 0,
        "skipped": skipped, "failed": 0, "deletedLogicalBytes": 0,
        "deletedAllocatedBytes": 0, "freeSpaceBefore": null, "freeSpaceAfter": null
    }));
    record_bytes(&lines)
}

fn skip_line(index: u32, id: &str, reason: &str, block: Option<&str>) -> serde_json::Value {
    let mut line = serde_json::json!({
        "type": "skip", "index": index, "candidateId": id, "name": "thumbcache_16.db",
        "category": "thumbnail-cache", "reason": reason, "blocked": null
    });
    if let Some(block) = block {
        line["productionBlocked"] = serde_json::json!(block);
    }
    line
}

#[test]
fn the_reader_accepts_only_coherent_skip_records() {
    const ID: &str = "plan-00000000000000000000000000000001";
    let read = |bytes: Vec<u8>| journal::summarize(&bytes, ID).problem;
    let valid = skip_line(0, "a", "productionRejected", Some("headerTruncated"));
    assert_eq!(
        read(production_record(
            "production",
            std::slice::from_ref(&valid),
            2
        )),
        None
    );
    // Records without any `skip` (all existing ones) are unchanged.
    assert_eq!(read(production_record("production", &[], 2)), None);
    for (bytes, expected) in [
        // Only production runs write them.
        (
            production_record("fixtureDeletion", std::slice::from_ref(&valid), 2),
            JournalProblem::InvalidRecord,
        ),
        // The strict rule's cause goes with `productionRejected`, and only
        // with it.
        (
            production_record(
                "production",
                &[skip_line(0, "a", "productionRejected", None)],
                2,
            ),
            JournalProblem::InvalidRecord,
        ),
        (
            production_record(
                "production",
                &[skip_line(0, "a", "inUse", Some("headerTruncated"))],
                2,
            ),
            JournalProblem::InvalidRecord,
        ),
        // Causes that cannot happen before an operation starts.
        (
            production_record(
                "production",
                &[skip_line(0, "a", "deleteUncertain", None)],
                2,
            ),
            JournalProblem::InvalidRecord,
        ),
        (
            production_record("production", &[skip_line(0, "a", "cancelled", None)], 2),
            JournalProblem::InvalidRecord,
        ),
        // Order and uniqueness, as for intents.
        (
            production_record("production", &[valid.clone(), valid.clone()], 2),
            JournalProblem::DuplicateOperation,
        ),
        (
            production_record(
                "production",
                &[
                    skip_line(1, "b", "inUse", None),
                    skip_line(0, "a", "inUse", None),
                ],
                2,
            ),
            JournalProblem::OutOfOrder,
        ),
        // `finish` cannot report fewer skipped files than were recorded.
        (
            production_record(
                "production",
                &[valid.clone(), skip_line(1, "b", "inUse", None)],
                1,
            ),
            JournalProblem::CountMismatch,
        ),
    ] {
        assert_eq!(read(bytes), Some(expected));
    }
}

// --------------------------------------------------- empty record (F-05)

#[test]
fn an_empty_record_is_corrupt_with_its_own_cause() {
    use super::history::{self, Activity, RunStatus, StoredRun};
    let run = StoredRun {
        plan_id: "plan-00000000000000000000000000000001".to_owned(),
        activity: Activity::Idle,
        content: Ok(Vec::new()),
    };
    let entry = history::classify(&run, false);
    assert_eq!(entry.problem, Some(JournalProblem::Empty));
    assert_eq!(entry.status, RunStatus::Corrupt);
    assert!(entry.needs_attention);
}
