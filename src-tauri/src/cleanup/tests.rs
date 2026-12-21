//! Planner, manager and executor tests against the in-memory file system.
//! Real deletion through the Windows adapter is tested separately, inside
//! fixtures created by those tests (`platform::windows::cleanup::tests`).

use std::io;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

use super::executor::{Cancellation, ExecutionState, Outcome, OutcomeReason};
use super::fake::{DAY, FakeCleanupPlatform, LOCAL, NORMAL, Sample, StubSource, sample};
use super::journal::Journal;
use super::journal::{JournalProblem, Record, inspect};
use super::manager::{CleanupError, CleanupManager, RunState, wait_for_execution};
use super::plan::{MAX_SELECTION, PLAN_TTL, PlanState};
use super::policy::{BlockReason, Rule};
use super::port::{Access, DestructivePermit};
use crate::activity::{Activity, Gate};
use crate::scanner::{Eligibility, FsError, KnownBase, RootLocation};

const SESSION: &str = "scan-0001";

type Manager = CleanupManager<FakeCleanupPlatform, StubSource>;

struct Harness {
    manager: Manager,
    source: Arc<StubSource>,
    gate: Arc<Gate>,
}

impl Harness {
    fn new() -> Self {
        let source = StubSource::new(SESSION);
        let gate = Gate::new();
        let manager = CleanupManager::new(
            FakeCleanupPlatform::new(),
            Arc::clone(&source),
            Arc::clone(&gate),
        );
        Self {
            manager,
            source,
            gate,
        }
    }

    fn platform(&self) -> &FakeCleanupPlatform {
        self.manager.platform_for_tests()
    }

    /// Registers `sample` as candidate `id` and as a file on the fake disk.
    fn add(&self, id: &str, sample: Sample) -> String {
        let path = sample.found.path.clone();
        self.platform().add(&path, sample.observed);
        self.source.insert(id, sample.found);
        path
    }

    fn temp(&self, id: &str, name: &str) -> String {
        self.add(id, sample(RootLocation::UserTemp, &[], name))
    }

    fn plan(&self, ids: &[&str]) -> Result<super::PlanPreview, CleanupError> {
        let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        self.manager.create_plan(SESSION, &ids)
    }

    fn fixture_run(
        &self,
        preview: &super::PlanPreview,
        permit_root: &str,
        journal: &mut dyn Journal,
        cancel: &Cancellation,
    ) -> Result<super::executor::ExecutionReport, CleanupError> {
        let permit = DestructivePermit::for_fixture(permit_root);
        self.manager.execute_in_fixture(
            &preview.plan_id,
            &preview.confirmation,
            &permit,
            journal,
            cancel,
        )
    }
}

/// Keeps every record as JSON; can fail the n-th write.
#[derive(Default)]
struct MemoryJournal {
    lines: Vec<serde_json::Value>,
    fail_at: Option<usize>,
    writes: usize,
}

impl Journal for MemoryJournal {
    fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
        let index = self.writes;
        self.writes += 1;
        if self.fail_at == Some(index) {
            return Err(io::Error::other("disk full"));
        }
        self.lines
            .push(serde_json::to_value(record).map_err(io::Error::other)?);
        Ok(())
    }
}

impl MemoryJournal {
    fn types(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|line| line["type"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

/// The records as the file journal would store them: one line each.
fn journal_bytes(journal: &MemoryJournal) -> Vec<u8> {
    lines_bytes(&journal.lines)
}

fn lines_bytes(lines: &[serde_json::Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend(serde_json::to_vec(line).expect("json"));
        bytes.push(b'\n');
    }
    bytes
}

fn outcome_of(
    report: &super::executor::ExecutionReport,
    id: &str,
) -> (Outcome, Option<OutcomeReason>) {
    let item = report
        .items
        .iter()
        .find(|item| item.candidate_id == id)
        .expect("item reported");
    (item.outcome, item.reason)
}

// ---------------------------------------------------------------- planning

#[test]
fn only_authorizable_candidates_enter_a_plan_and_the_rest_carry_reasons() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let mut protected = sample(RootLocation::UserTemp, &[], "two.tmp");
    protected.found.eligibility = Eligibility::Protected;
    h.add("b", protected);
    let mut unverifiable = sample(RootLocation::UserTemp, &[], "three.tmp");
    unverifiable.found.eligibility = Eligibility::NotVerifiable;
    h.add("c", unverifiable);
    let mut review = sample(RootLocation::UserTemp, &[], "four.tmp");
    review.found.eligibility = Eligibility::NeedsReview;
    h.add("d", review);
    h.add("e", sample(RootLocation::WindowsTemp, &[], "five.tmp"));
    h.add(
        "f",
        sample(RootLocation::UserReportQueue, &["R1"], "Report.wer"),
    );
    h.temp("g", "notes.log");

    let preview = h
        .plan(&["a", "b", "c", "d", "e", "f", "g", "zzz"])
        .expect("plan");
    assert_eq!(preview.state, PlanState::Ready);
    assert_eq!(preview.items.len(), 1);
    assert_eq!(preview.items[0].candidate_id, "a");
    assert_eq!(preview.items[0].rule, Rule::UserTempFile);
    let reasons: Vec<(&str, BlockReason)> = preview
        .rejected
        .iter()
        .map(|r| (r.candidate_id.as_str(), r.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            ("b", BlockReason::Protected),
            ("c", BlockReason::NotVerifiable),
            ("d", BlockReason::NeedsReview),
            ("e", BlockReason::CategoryDeferred),
            ("f", BlockReason::QueuedReport),
            ("g", BlockReason::TypeNotAuthorized),
            ("zzz", BlockReason::UnknownCandidate),
        ]
    );
    assert_eq!(preview.totals.files, 1);
    assert_eq!(preview.totals.allocated_bytes, 4096);
    assert_eq!(preview.categories.len(), 1);
    assert_eq!(
        preview.expires_at - preview.created_at,
        PLAN_TTL.as_millis() as u64
    );
}

#[test]
fn manipulated_duplicate_and_oversized_selections_are_handled() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let long = "x".repeat(500);
    let preview = h
        .plan(&[
            "a",
            "a",
            "a",
            &long,
            r"C:\Windows\System32\kernel32.dll",
            "",
        ])
        .expect("plan");
    assert_eq!(preview.items.len(), 1);
    assert_eq!(preview.duplicates, 2);
    assert!(
        preview
            .rejected
            .iter()
            .all(|r| r.reason == BlockReason::UnknownCandidate && r.name.is_none())
    );
    assert!(preview.rejected.iter().all(|r| r.candidate_id.len() <= 64));

    assert_eq!(h.plan(&[]).err(), Some(CleanupError::InvalidArgument));
    let many: Vec<String> = (0..=MAX_SELECTION).map(|i| format!("id{i}")).collect();
    assert_eq!(
        h.manager.create_plan(SESSION, &many).err(),
        Some(CleanupError::InvalidArgument)
    );
    assert_eq!(
        h.plan(&["zzz"]).err(),
        Some(CleanupError::NothingAuthorized)
    );
}

#[test]
fn plans_need_the_current_finished_session() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let ids = vec!["a".to_owned()];
    assert_eq!(
        h.manager.create_plan("scan-other", &ids).err(),
        Some(CleanupError::StaleSession)
    );
    h.source.in_progress.store(true, Ordering::Relaxed);
    assert_eq!(
        h.manager.create_plan(SESSION, &ids).err(),
        Some(CleanupError::ScanInProgress)
    );
}

#[test]
fn a_new_plan_supersedes_the_previous_one() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    h.temp("b", "two.tmp");
    let first = h.plan(&["a"]).expect("first");
    let second = h.plan(&["a", "b"]).expect("second");
    assert_ne!(first.plan_id, second.plan_id);
    assert_ne!(first.confirmation, second.confirmation);
    assert_eq!(
        h.manager.plan(&first.plan_id).err(),
        Some(CleanupError::PlanSuperseded)
    );
    assert_eq!(
        h.manager
            .simulate(&first.plan_id, &first.confirmation)
            .err(),
        Some(CleanupError::PlanSuperseded)
    );
    assert_eq!(
        h.manager.plan(&second.plan_id).map(|p| p.items.len()),
        Ok(2)
    );
}

#[test]
fn invalidated_and_expired_plans_cannot_run() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    h.manager.invalidate(&plan.plan_id).expect("invalidates");
    assert_eq!(
        h.manager.simulate(&plan.plan_id, &plan.confirmation).err(),
        Some(CleanupError::PlanInvalidated)
    );

    let plan = h.plan(&["a"]).expect("plan");
    h.manager
        .age_current_plan(PLAN_TTL + Duration::from_secs(1));
    assert_eq!(
        h.manager.plan(&plan.plan_id).map(|p| p.state),
        Ok(PlanState::Expired)
    );
    assert_eq!(
        h.manager.simulate(&plan.plan_id, &plan.confirmation).err(),
        Some(CleanupError::PlanExpired)
    );
    assert_eq!(
        h.manager.plan(&plan.plan_id).err(),
        Some(CleanupError::PlanExpired)
    );
    assert_eq!(
        h.manager.plan("plan-unknown").err(),
        Some(CleanupError::UnknownPlan)
    );
}

// ------------------------------------------------------------ consumption

#[test]
fn a_wrong_confirmation_is_refused_and_leaves_the_plan_usable() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    assert_eq!(
        h.manager.simulate(&plan.plan_id, "0000000000000000").err(),
        Some(CleanupError::ConfirmationMismatch)
    );
    assert_eq!(
        h.manager.plan(&plan.plan_id).map(|p| p.state),
        Ok(PlanState::Ready)
    );
    assert!(
        h.manager
            .simulate(&plan.plan_id, &plan.confirmation)
            .is_ok()
    );
}

#[test]
fn a_plan_runs_once_and_is_spent_afterwards() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("first run");
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    assert_eq!(status.state, RunState::Completed);
    assert_eq!(
        h.manager.simulate(&plan.plan_id, &plan.confirmation).err(),
        Some(CleanupError::PlanConsumed)
    );
    assert_eq!(
        h.manager.invalidate(&plan.plan_id).err(),
        Some(CleanupError::PlanConsumed)
    );
}

#[test]
fn concurrent_confirmations_consume_the_plan_exactly_once() {
    let h = Arc::new(Harness::new());
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let barrier = Arc::new(Barrier::new(8));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let h = Arc::clone(&h);
            let barrier = Arc::clone(&barrier);
            let (id, code) = (plan.plan_id.clone(), plan.confirmation.clone());
            std::thread::spawn(move || {
                barrier.wait();
                h.manager.simulate(&id, &code).is_ok()
            })
        })
        .collect();
    let won = handles
        .into_iter()
        .map(|handle| handle.join().expect("thread"))
        .filter(|ok| *ok)
        .count();
    assert_eq!(won, 1);
}

#[test]
fn a_replaced_scan_session_makes_the_plan_stale() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    h.source.replace_session("scan-0002");
    assert_eq!(
        h.manager.simulate(&plan.plan_id, &plan.confirmation).err(),
        Some(CleanupError::StaleSession)
    );
    assert_eq!(
        h.manager.plan(&plan.plan_id).err(),
        Some(CleanupError::PlanSuperseded)
    );
}

#[test]
fn scans_and_executions_exclude_each_other() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let scan = h.gate.begin(Activity::Scan).expect("scan holds the gate");
    assert_eq!(
        h.manager.simulate(&plan.plan_id, &plan.confirmation).err(),
        Some(CleanupError::ScanRunning)
    );
    // Refused before consumption: still ready.
    assert_eq!(
        h.manager.plan(&plan.plan_id).map(|p| p.state),
        Ok(PlanState::Ready)
    );
    drop(scan);

    // While an execution runs, the gate refuses a scan.
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    {
        let (entered, release) = (Arc::clone(&entered), Arc::clone(&release));
        *h.platform().on_open.lock().expect("hook") = Some(Box::new(move |_| {
            entered.wait();
            release.wait();
        }));
    }
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("runs");
    entered.wait();
    assert_eq!(h.gate.begin(Activity::Scan).err(), Some(Activity::Cleanup));
    assert_eq!(h.plan(&["a"]).err(), Some(CleanupError::AlreadyRunning));
    release.wait();
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    assert_eq!(status.state, RunState::Completed);
    // Released after the run (the worker drops the token last).
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while h.gate.current().is_some() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(h.gate.begin(Activity::Scan).is_ok());
}

// -------------------------------------------------------------- simulation

#[test]
fn simulation_revalidates_everything_and_deletes_nothing() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let b = h.add(
        "b",
        sample(RootLocation::ExplorerCache, &[], "thumbcache_256.db"),
    );
    let c = h.add(
        "c",
        sample(
            RootLocation::UserReportArchive,
            &["AppCrash_x"],
            "Report.wer",
        ),
    );
    let plan = h.plan(&["a", "b", "c"]).expect("plan");
    let status = h
        .manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("starts");
    assert_eq!(status.total, 3);
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    let report = status.report.expect("report");
    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(report.totals.would_delete, 3);
    assert_eq!(report.totals.deleted, 0);
    assert_eq!(report.totals.allocated_bytes, 3 * 4096);
    assert_eq!(report.totals.free_space_before, None);
    assert!(
        report
            .items
            .iter()
            .all(|i| i.outcome == Outcome::WouldDelete)
    );
    for path in [&a, &b, &c] {
        assert!(h.platform().exists(path));
    }
    assert!(h.platform().deleted.lock().expect("deleted").is_empty());
    assert!(
        h.platform()
            .opened
            .lock()
            .expect("opened")
            .iter()
            .all(|(_, access)| matches!(access, Access::Inspect | Access::InspectHeader))
    );
}

#[test]
fn a_panicking_simulation_ends_as_failed_and_releases_the_gate() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    *h.platform().on_open.lock().expect("hook") = Some(Box::new(|_| panic!("injected")));
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("starts");
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    assert_eq!(status.state, RunState::Failed);
    assert!(status.report.is_none());
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while h.gate.current().is_some() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(h.gate.current(), None);
}

// ------------------------------------------------- revalidation (fixture)

#[test]
fn every_change_since_the_plan_skips_the_file() {
    let h = Harness::new();
    let mut ids = Vec::new();
    let mut paths = Vec::new();
    for i in 0..11 {
        let id = format!("f{i}");
        paths.push(h.temp(&id, &format!("file{i}.tmp")));
        ids.push(id);
    }
    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let plan = h.plan(&refs).expect("plan");
    let fs = h.platform();
    fs.update(&paths[1], |f| f.observed.identity.file_id[15] = 0xFF);
    fs.update(&paths[2], |f| f.observed.logical_size = Some(8192));
    fs.update(&paths[3], |f| f.observed.attributes = NORMAL | 0x1);
    fs.update(&paths[4], |f| f.observed.links = 2);
    fs.update(&paths[5], |f| f.open_error = Some(FsError::ReparsePoint));
    fs.remove(&paths[6]);
    fs.update(&paths[7], |f| f.in_use = true);
    fs.update(&paths[8], |f| {
        f.observed.final_path = format!(r"{LOCAL}\Other\file8.tmp");
    });
    fs.update(&paths[9], |f| f.observed.times.written += DAY);
    fs.update(&paths[10], |f| f.observed.delete_pending = true);

    let mut journal = MemoryJournal::default();
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    let expected = [
        (Outcome::Deleted, None),
        (Outcome::Skipped, Some(OutcomeReason::IdentityChanged)),
        (Outcome::Skipped, Some(OutcomeReason::ChangedSincePlan)),
        (Outcome::Skipped, Some(OutcomeReason::AttributesNotAllowed)),
        (Outcome::Skipped, Some(OutcomeReason::HardLinked)),
        (Outcome::Skipped, Some(OutcomeReason::ReparsePoint)),
        (Outcome::Skipped, Some(OutcomeReason::Vanished)),
        (Outcome::Skipped, Some(OutcomeReason::InUse)),
        (Outcome::Skipped, Some(OutcomeReason::PathChanged)),
        (Outcome::Skipped, Some(OutcomeReason::ChangedSincePlan)),
        (Outcome::Skipped, Some(OutcomeReason::Vanished)),
    ];
    for (i, want) in expected.iter().enumerate() {
        assert_eq!(outcome_of(&report, &ids[i]), *want, "{}", ids[i]);
    }
    assert_eq!(report.totals.deleted, 1);
    assert_eq!(report.totals.skipped, 10);
    assert_eq!(*fs.deleted.lock().expect("deleted"), vec![paths[0].clone()]);
    // Skipped files were never opened for deletion... except the ones whose
    // checks happen after opening, which were closed untouched.
    assert!(fs.exists(&paths[1]) && fs.exists(&paths[7]));
}

#[test]
fn a_moved_or_unresolvable_root_skips_everything() {
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    h.platform()
        .set_base(KnownBase::LocalAppData, Some(r"D:\Elsewhere\Local"));
    let report = h
        .fixture_run(
            &plan,
            LOCAL,
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::RootChanged))
    );
    assert!(h.platform().exists(&path));

    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    h.platform().set_base(KnownBase::LocalAppData, None);
    let report = h
        .fixture_run(
            &plan,
            LOCAL,
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::RootChanged))
    );
}

#[test]
fn a_file_rewritten_since_the_plan_is_not_deleted() {
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    // Someone wrote to it after the plan: it is 3 days old now.
    let recent = super::fake::NOW - 3 * DAY;
    h.platform().update(&path, |f| {
        f.observed.times.created = recent;
        f.observed.times.written = recent;
        f.observed.times.changed = recent;
    });
    let report = h
        .fixture_run(
            &plan,
            LOCAL,
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    // Times differ from the plan: detected as a change first.
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::ChangedSincePlan))
    );
    assert!(h.platform().exists(&path));
}

#[test]
fn the_permit_only_covers_its_fixture_root() {
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let report = h
        .fixture_run(
            &plan,
            r"C:\Fixtures\Elsewhere",
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::OutsideFixture))
    );
    assert!(h.platform().exists(&path));
    assert!(h.platform().opened.lock().expect("opened").is_empty());
}

#[test]
fn cancellation_stops_before_the_next_file_and_keeps_what_was_deleted() {
    let h = Harness::new();
    let paths: Vec<String> = (0..4)
        .map(|i| h.temp(&format!("f{i}"), &format!("file{i}.tmp")))
        .collect();
    let plan = h.plan(&["f0", "f1", "f2", "f3"]).expect("plan");
    let cancel = Arc::new(Cancellation::new());
    {
        let cancel = Arc::clone(&cancel);
        let opened = Mutex::new(0);
        *h.platform().on_open.lock().expect("hook") = Some(Box::new(move |_| {
            let mut count = opened.lock().expect("count");
            *count += 1;
            if *count == 3 {
                assert!(cancel.request());
            }
        }));
    }
    let mut journal = MemoryJournal::default();
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert_eq!(report.totals.deleted, 2);
    // The third open was under way when the cancellation was accepted: its
    // result is discarded and nothing starts for that file.
    for id in ["f2", "f3"] {
        assert_eq!(
            outcome_of(&report, id),
            (Outcome::Skipped, Some(OutcomeReason::Cancelled))
        );
    }
    assert!(!h.platform().exists(&paths[0]) && !h.platform().exists(&paths[1]));
    assert!(h.platform().exists(&paths[2]) && h.platform().exists(&paths[3]));
    assert_eq!(journal.types().last().map(String::as_str), Some("finish"));
    assert_eq!(
        journal.lines.last().map(|l| l["state"].clone()),
        Some("cancelled".into())
    );
    // A settled run refuses later requests.
    assert!(!cancel.request());
}

/// Blocks the open of `path` until released; reports when it is entered.
fn block_open(h: &Harness, path: &str) -> (Arc<Barrier>, Arc<Barrier>) {
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let (e, r, target) = (Arc::clone(&entered), Arc::clone(&release), path.to_owned());
    *h.platform().on_open.lock().expect("hook") = Some(Box::new(move |opened| {
        if opened.eq_ignore_ascii_case(&target) {
            e.wait();
            r.wait();
        }
    }));
    (entered, release)
}

#[test]
fn a_cancel_during_the_last_successful_open_ends_cancelled() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let last = h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    let (entered, release) = block_open(&h, &last);
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("runs");
    entered.wait();
    let status = h.manager.cancel(&plan.plan_id).expect("cancel");
    assert_eq!(status.state, RunState::Cancelling);
    release.wait();
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    assert_eq!(status.state, RunState::Cancelled);
    let report = status.report.expect("report");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert_eq!(outcome_of(&report, "a").0, Outcome::WouldDelete);
    // The open succeeded after the request: its result was discarded.
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
}

#[test]
fn a_cancel_during_the_last_failed_open_ends_cancelled() {
    let h = Harness::new();
    let last = h.temp("a", "one.tmp");
    h.platform()
        .update(&last, |f| f.open_error = Some(FsError::AccessDenied));
    let plan = h.plan(&["a"]).expect("plan");
    let (entered, release) = block_open(&h, &last);
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("runs");
    entered.wait();
    assert_eq!(
        h.manager.cancel(&plan.plan_id).map(|s| s.state),
        Ok(RunState::Cancelling)
    );
    release.wait();
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    assert_eq!(status.state, RunState::Cancelled);
    assert_eq!(
        outcome_of(&status.report.expect("report"), "a"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
}

#[test]
fn a_cancel_after_the_run_finished_is_refused() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("runs");
    let status =
        wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5)).expect("status");
    assert_eq!(status.state, RunState::Completed);
    // Terminal: the request is not accepted and the state does not move.
    let after = h.manager.cancel(&plan.plan_id).expect("status");
    assert_eq!(after.state, RunState::Completed);
    assert_eq!(
        h.manager.execution(&plan.plan_id).map(|s| s.state),
        Ok(RunState::Completed)
    );
}

#[test]
fn cancel_and_close_are_serialized_in_both_orders() {
    // Accepted first: the run settles as cancelled, later requests refused.
    let cancel = Cancellation::new();
    assert!(cancel.request());
    assert!(cancel.is_requested());
    // Settled first: the request is refused and nothing reads as cancelling.
    let settled = Cancellation::new();
    assert!(!settled.is_requested());

    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let report = h
        .fixture_run(&plan, LOCAL, &mut MemoryJournal::default(), &cancel)
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert!(!cancel.request());

    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let report = h
        .fixture_run(&plan, LOCAL, &mut MemoryJournal::default(), &settled)
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Completed);
    assert!(!settled.request(), "refused once settled");
    assert!(!settled.is_requested());
}

#[test]
fn a_cancel_before_the_operation_starts_deletes_nothing() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let cancel = Arc::new(Cancellation::new());
    {
        let cancel = Arc::clone(&cancel);
        // Accepted after the file was opened and verified, before its intent.
        *h.platform().on_observe.lock().expect("hook") = Some(Box::new(move |_| {
            cancel.request();
        }));
    }
    let mut journal = MemoryJournal::default();
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert!(h.platform().exists(&a));
    assert!(h.platform().deleted.lock().expect("deleted").is_empty());
    assert_eq!(journal.types(), ["begin", "finish"]);
}

#[test]
fn a_cancel_after_the_operation_started_lets_it_finish() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let b = h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    let cancel = Arc::new(Cancellation::new());
    {
        let cancel = Arc::clone(&cancel);
        // Accepted while the first file is already marked.
        *h.platform().on_mark.lock().expect("hook") = Some(Box::new(move |_| {
            cancel.request();
        }));
    }
    let mut journal = MemoryJournal::default();
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert_eq!(outcome_of(&report, "a").0, Outcome::Deleted);
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert!(!h.platform().exists(&a) && h.platform().exists(&b));
    // The started operation has both its intent and its outcome.
    assert_eq!(journal.types(), ["begin", "intent", "outcome", "finish"]);
    assert_eq!(inspect(&journal_bytes(&journal), &plan.plan_id), None);
}

// ------------------------------------------- concurrent metadata (N-01)

#[test]
fn a_change_after_marking_withdraws_the_deletion() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let b = h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    // Another program hides the files while they are marked.
    *h.platform().mutate_on_mark.lock().expect("hook") =
        Some(Box::new(|observed| observed.attributes |= 0x2));
    let mut journal = MemoryJournal::default();
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    for id in ["a", "b"] {
        assert_eq!(
            outcome_of(&report, id),
            (Outcome::Skipped, Some(OutcomeReason::ChangedSincePlan))
        );
    }
    assert!(h.platform().exists(&a) && h.platform().exists(&b));
    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(inspect(&journal_bytes(&journal), &plan.plan_id), None);
}

#[test]
fn a_mark_that_cannot_be_withdrawn_is_reported_as_uncertain() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    *h.platform().mutate_on_mark.lock().expect("hook") =
        Some(Box::new(|observed| observed.times.written += 1));
    h.platform().fail_unmark.store(true, Ordering::Relaxed);
    let report = h
        .fixture_run(
            &plan,
            LOCAL,
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Failed, Some(OutcomeReason::DeleteUncertain))
    );
    assert_eq!(report.totals.failed, 1);
}

#[test]
fn every_file_is_read_again_through_its_open_handle_before_acting() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    let reads = Arc::new(Mutex::new(0u32));
    {
        let reads = Arc::clone(&reads);
        *h.platform().on_observe.lock().expect("hook") = Some(Box::new(move |_| {
            *reads.lock().expect("reads") += 1;
        }));
    }
    let report = h
        .fixture_run(
            &plan,
            LOCAL,
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    assert_eq!(*reads.lock().expect("reads"), 2);
    assert_eq!(report.totals.deleted, 2);
}

#[test]
fn a_refused_deletion_is_skipped_not_a_stop() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let b = h.temp("b", "two.tmp");
    let c = h.temp("c", "three.tmp");
    h.platform()
        .refuse_delete
        .lock()
        .expect("refuse")
        .push(b.clone());
    let plan = h.plan(&["a", "b", "c"]).expect("plan");
    let report = h
        .fixture_run(
            &plan,
            LOCAL,
            &mut MemoryJournal::default(),
            &Cancellation::new(),
        )
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Completed);
    // Refused before anything changed: skipped with its reason.
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::DeleteRefused))
    );
    assert_eq!(report.totals.deleted, 2);
    assert_eq!(report.totals.skipped, 1);
    assert!(!h.platform().exists(&a) && h.platform().exists(&b) && !h.platform().exists(&c));
    // Observed space comes from the volume, separate from the estimate.
    let before = report.totals.free_space_before.expect("before");
    let after = report.totals.free_space_after.expect("after");
    assert_eq!(after - before, 2 * 4096);
    assert_eq!(report.totals.allocated_bytes, 2 * 4096);
}

// ----------------------------------------------------------------- journal

#[test]
fn records_are_written_before_and_after_every_deletion() {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    let mut journal = MemoryJournal::default();
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    assert!(report.journal_complete);
    assert_eq!(
        journal.types(),
        ["begin", "intent", "outcome", "intent", "outcome", "finish"]
    );
    assert_eq!(journal.lines[0]["planId"], plan.plan_id.as_str());
    assert_eq!(journal.lines[0]["mode"], "fixtureDeletion");
    // No full paths are recorded: only ids, names, categories and sizes.
    let text = serde_json::to_string(&journal.lines).expect("json");
    assert!(!text.contains(r"AppData"));
}

#[test]
fn nothing_is_deleted_when_the_first_record_cannot_be_written() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let mut journal = MemoryJournal {
        fail_at: Some(0),
        ..MemoryJournal::default()
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(report.failure, Some(OutcomeReason::JournalUnavailable));
    assert!(!report.journal_complete);
    assert_eq!(report.totals.deleted, 0);
    assert!(h.platform().exists(&a));
    assert!(h.platform().opened.lock().expect("opened").is_empty());
}

#[test]
fn a_journal_failure_mid_run_stops_before_the_next_deletion() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let b = h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    // begin(0), intent a(1), outcome a(2), intent b(3) fails.
    let mut journal = MemoryJournal {
        fail_at: Some(3),
        ..MemoryJournal::default()
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Failed);
    assert_eq!(outcome_of(&report, "a").0, Outcome::Deleted);
    assert_eq!(
        outcome_of(&report, "b"),
        (Outcome::Skipped, Some(OutcomeReason::JournalUnavailable))
    );
    assert!(!h.platform().exists(&a) && h.platform().exists(&b));
    // The run never reached `finish`: it reads as interrupted, not successful.
    assert!(!journal.types().contains(&"finish".to_owned()));
}

/// A finished two-file fixture run: begin, intent, outcome, intent,
/// outcome, finish.
fn finished_journal() -> (String, Vec<serde_json::Value>) {
    let h = Harness::new();
    h.temp("a", "one.tmp");
    h.temp("b", "two.tmp");
    let plan = h.plan(&["a", "b"]).expect("plan");
    let mut journal = MemoryJournal::default();
    h.fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    assert_eq!(
        journal.types(),
        ["begin", "intent", "outcome", "intent", "outcome", "finish"]
    );
    (plan.plan_id, journal.lines)
}

fn problem_of(plan_id: &str, lines: &[serde_json::Value]) -> Option<JournalProblem> {
    inspect(&lines_bytes(lines), plan_id).map(|run| run.problem)
}

#[test]
fn a_complete_consistent_journal_is_the_only_finished_one() {
    let (plan_id, lines) = finished_journal();
    assert_eq!(inspect(&lines_bytes(&lines), &plan_id), None);
    assert_eq!(
        problem_of("plan-other", &lines),
        Some(JournalProblem::PlanMismatch)
    );
    // An empty file has its own cause (still corrupt, never a success).
    assert_eq!(
        inspect(b"", &plan_id).map(|run| run.problem),
        Some(JournalProblem::Empty)
    );
}

#[test]
fn an_incomplete_finish_is_not_a_finish() {
    let (plan_id, mut lines) = finished_journal();
    if let Some(finish) = lines.last_mut().and_then(serde_json::Value::as_object_mut) {
        finish.remove("deleted");
    }
    assert_eq!(
        problem_of(&plan_id, &lines),
        Some(JournalProblem::InvalidRecord)
    );
}

#[test]
fn an_intent_without_outcome_stays_unresolved() {
    let (plan_id, lines) = finished_journal();
    // Died after the second intent.
    let run = inspect(&lines_bytes(&lines[..4]), &plan_id).expect("interrupted");
    assert_eq!(run.problem, JournalProblem::Unfinished);
    assert_eq!(run.unresolved, ["b"]);
    assert_eq!((run.intents, run.outcomes), (2, 1));
    // An intent followed by another intent: the first result is unknown.
    let skipped_outcome = [&lines[..2], &lines[3..]].concat();
    let run = inspect(&lines_bytes(&skipped_outcome), &plan_id).expect("corrupt");
    assert_eq!(run.problem, JournalProblem::IntentWithoutOutcome);
    assert_eq!(run.unresolved, ["a"]);
    // A finish while an operation has no outcome.
    let early_finish = [&lines[..4], &lines[5..]].concat();
    assert_eq!(
        problem_of(&plan_id, &early_finish),
        Some(JournalProblem::IntentWithoutOutcome)
    );
}

#[test]
fn inconsistent_counts_are_detected() {
    let (plan_id, lines) = finished_journal();
    for (field, value) in [
        ("deleted", 1),
        ("failed", 1),
        ("skipped", 3),
        ("deletedLogicalBytes", 1),
        ("deletedAllocatedBytes", 0),
    ] {
        let mut changed = lines.clone();
        changed[5][field] = value.into();
        assert_eq!(
            problem_of(&plan_id, &changed),
            Some(JournalProblem::CountMismatch),
            "{field}"
        );
    }
}

#[test]
fn records_after_the_finish_are_refused() {
    let (plan_id, mut lines) = finished_journal();
    lines.push(lines[1].clone());
    assert_eq!(
        problem_of(&plan_id, &lines),
        Some(JournalProblem::RecordAfterFinish)
    );
}

#[test]
fn duplicate_operations_are_refused() {
    let (plan_id, lines) = finished_journal();
    let duplicated_outcome = [&lines[..3], &lines[2..]].concat();
    assert_eq!(
        problem_of(&plan_id, &duplicated_outcome),
        Some(JournalProblem::DuplicateOperation)
    );
    let mut repeated_intent = lines.clone();
    repeated_intent[3]["candidateId"] = "a".into();
    assert_eq!(
        problem_of(&plan_id, &repeated_intent),
        Some(JournalProblem::DuplicateOperation)
    );
    let duplicated_begin = [&lines[..1], &lines[..]].concat();
    assert_eq!(
        problem_of(&plan_id, &duplicated_begin),
        Some(JournalProblem::DuplicateBegin)
    );
}

#[test]
fn order_identity_and_schema_are_validated() {
    let (plan_id, lines) = finished_journal();
    // Intents out of plan order.
    let mut reordered = lines.clone();
    reordered[1]["index"] = 1.into();
    reordered[2]["index"] = 1.into();
    reordered[3]["index"] = 0.into();
    reordered[4]["index"] = 0.into();
    assert_eq!(
        problem_of(&plan_id, &reordered),
        Some(JournalProblem::OutOfOrder)
    );
    // An outcome that answers another operation.
    let mut mismatched = lines.clone();
    mismatched[2]["outcome"]["candidateId"] = "b".into();
    assert_eq!(
        problem_of(&plan_id, &mismatched),
        Some(JournalProblem::OutcomeWithoutIntent)
    );
    // Records before `begin`.
    assert_eq!(
        problem_of(&plan_id, &lines[1..]),
        Some(JournalProblem::MissingBegin)
    );
    // Unknown fields, unknown types and wrong value types.
    for (line, field, value) in [
        (1, "extra", serde_json::Value::from(1)),
        (1, "type", "erase".into()),
        (2, "index", "zero".into()),
        (0, "mode", "simulation".into()),
    ] {
        let mut changed = lines.clone();
        changed[line][field] = value;
        assert_eq!(
            problem_of(&plan_id, &changed),
            Some(JournalProblem::InvalidRecord),
            "{field}"
        );
    }
}

#[test]
fn a_truncated_last_line_is_never_trusted() {
    let (plan_id, lines) = finished_journal();
    let bytes = lines_bytes(&lines);
    // Cut in the middle of the finish record.
    let cut = &bytes[..bytes.len() - 10];
    let run = inspect(cut, &plan_id).expect("truncated");
    assert_eq!(run.problem, JournalProblem::Truncated);
    assert!(run.unresolved.is_empty());
    // Even a complete JSON finish without its newline is not trusted.
    assert_eq!(
        inspect(&bytes[..bytes.len() - 1], &plan_id).map(|run| run.problem),
        Some(JournalProblem::Truncated)
    );
    assert_eq!(
        inspect(&[0xFF, b'\n'], &plan_id).map(|run| run.problem),
        Some(JournalProblem::InvalidRecord)
    );
}

#[test]
fn a_journal_failure_before_an_operation_starts_deletes_nothing() {
    let h = Harness::new();
    let a = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    // begin(0) written, intent(1) fails: the operation never starts.
    let mut journal = MemoryJournal {
        fail_at: Some(1),
        ..MemoryJournal::default()
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &Cancellation::new())
        .expect("runs");
    assert_eq!(report.state, ExecutionState::Failed);
    assert!(h.platform().exists(&a));
    assert!(h.platform().deleted.lock().expect("deleted").is_empty());
    // What is on disk reads as interrupted, with nothing unresolved.
    let run = inspect(&journal_bytes(&journal), &plan.plan_id).expect("interrupted");
    assert_eq!(run.problem, JournalProblem::Unfinished);
    assert!(run.unresolved.is_empty());
}

// ---------------------------------------------- real deletion (fixture only)

/// The whole pipeline (plan, consumption, executor, journal, Windows adapter)
/// against a fixture created by the test. The base folder is redirected to
/// the fixture, so the authorized root `<base>\Temp` is the test's own
/// folder; the permit is bound to it as well.
#[cfg(windows)]
mod real {
    use super::*;
    use crate::cleanup::history::{self, LIMITS, RunStatus};
    use crate::cleanup::port::{CleanupPlatform, Observed, RootFacts, TargetRequest};
    use crate::platform::windows::{FixtureDir, JournalStore, WindowsCleanupPlatform};

    struct FixturePlatform {
        base: String,
    }

    impl CleanupPlatform for FixturePlatform {
        type Target = <WindowsCleanupPlatform as CleanupPlatform>::Target;

        fn resolve_base(&self, _base: KnownBase) -> Option<String> {
            Some(self.base.clone())
        }

        /// The fixture's clock runs 30 days ahead: files the test just
        /// wrote look old enough for the policy, without touching their
        /// timestamps (setting them would move the change time anyway).
        fn now(&self) -> i64 {
            WindowsCleanupPlatform.now() + 30 * DAY
        }

        fn open_target(
            &self,
            request: &TargetRequest<'_>,
            access: Access,
        ) -> Result<(Self::Target, Observed), FsError> {
            WindowsCleanupPlatform.open_target(request, access)
        }

        fn observe(&self, target: &Self::Target) -> Result<Observed, FsError> {
            WindowsCleanupPlatform.observe(target)
        }

        fn inspect_root(&self, root_path: &str) -> Result<RootFacts, FsError> {
            WindowsCleanupPlatform.inspect_root(root_path)
        }

        fn root_facts(&self, target: &Self::Target) -> Result<RootFacts, FsError> {
            WindowsCleanupPlatform.root_facts(target)
        }

        fn read_header(&self, target: &Self::Target, buffer: &mut [u8]) -> Result<usize, FsError> {
            WindowsCleanupPlatform.read_header(target, buffer)
        }

        fn delete(
            &self,
            target: Self::Target,
            permit: &DestructivePermit,
            verify: &dyn Fn(&Observed) -> bool,
        ) -> Result<(), crate::cleanup::DeleteError> {
            WindowsCleanupPlatform.delete(target, permit, verify)
        }

        fn free_space(&self, path: &str) -> Option<u64> {
            WindowsCleanupPlatform.free_space(path)
        }
    }

    fn canonical(path: &std::path::Path) -> String {
        let full = std::fs::canonicalize(path).expect("canonical path");
        let text = full.to_str().expect("utf-8 path").to_owned();
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
    }

    #[test]
    fn a_fixture_plan_deletes_only_its_verified_files() {
        let fixture = FixtureDir::new("cleanup-e2e");
        let journals = FixtureDir::new("cleanup-e2e-journal");
        let base = canonical(fixture.path());
        let temp = std::path::Path::new(&base).join("Temp");
        std::fs::create_dir_all(temp.join("sub")).expect("creates Temp");
        let root = canonical(&temp);
        let platform = FixturePlatform { base: base.clone() };
        let source = StubSource::new(SESSION);

        // Two old `.tmp` files and one that will change after planning.
        let mut paths = Vec::new();
        for (id, relative) in [("a", "one.tmp"), ("b", r"sub\two.tmp"), ("c", "three.tmp")] {
            let path = format!(r"{root}\{relative}");
            std::fs::write(&path, b"fixture").expect("writes fixture");
            let components: Vec<String> = relative.split('\\').map(str::to_owned).collect();
            let request = TargetRequest {
                root_path: &root,
                expected_root: &root,
                components: &components,
            };
            let (_, observed) = platform
                .open_target(&request, Access::Inspect)
                .expect("inspects the fixture");
            let name = components.last().cloned().unwrap_or_default();
            let mut entry = sample(RootLocation::UserTemp, &[], &name);
            entry.found.identity = observed.identity;
            entry.found.path = observed.final_path.clone();
            entry.found.root = Arc::from(root.as_str());
            entry.found.depth = u8::try_from(components.len() - 1).unwrap_or(u8::MAX);
            entry.found.logical_bytes = observed.logical_size.unwrap_or(0);
            entry.found.allocated_bytes = observed.allocated_size;
            entry.found.attributes = Some(observed.attributes);
            entry.found.times = observed.times;
            entry.found.age_days = Some(30);
            source.insert(id, entry.found);
            paths.push(path);
        }
        let outside = format!(r"{base}\keep.tmp");
        std::fs::write(&outside, b"outside the root").expect("writes");

        let manager = CleanupManager::new(platform, Arc::clone(&source), Gate::new());
        let ids: Vec<String> = ["a", "b", "c"].iter().map(|id| (*id).to_owned()).collect();
        let preview = manager.create_plan(SESSION, &ids).expect("plan");
        assert_eq!(preview.items.len(), 3);
        // Someone writes to one file between the preview and the execution.
        std::fs::write(&paths[2], b"changed after planning").expect("rewrites");

        let store = JournalStore::at(&canonical(journals.path()), LIMITS);
        let mut journal = store.create(&preview.plan_id).expect("journal");
        let permit = DestructivePermit::for_fixture(root.clone());
        let report = manager
            .execute_in_fixture(
                &preview.plan_id,
                &preview.confirmation,
                &permit,
                &mut journal,
                &Cancellation::new(),
            )
            .expect("runs");

        assert_eq!(report.state, ExecutionState::Completed);
        assert_eq!(outcome_of(&report, "a").0, Outcome::Deleted);
        assert_eq!(outcome_of(&report, "b").0, Outcome::Deleted);
        assert_eq!(
            outcome_of(&report, "c"),
            (Outcome::Skipped, Some(OutcomeReason::ChangedSincePlan))
        );
        assert!(std::fs::metadata(&paths[0]).is_err());
        assert!(std::fs::metadata(&paths[1]).is_err());
        assert!(std::fs::metadata(&paths[2]).is_ok(), "changed file kept");
        assert!(std::fs::metadata(&outside).is_ok(), "outside file kept");
        assert!(std::fs::metadata(temp.join("sub")).is_ok(), "folders kept");
        assert!(report.journal_complete);
        drop(journal);
        // The record reads back as one completed run, with nothing uncertain.
        let page = history::page(&store.listing(), 0);
        assert_eq!(page.total, 1);
        assert_eq!(page.runs[0].status, RunStatus::Completed);
        assert_eq!(page.runs[0].deleted, 2);
        assert!(page.runs[0].uncertain.is_empty());
        assert_eq!(page.attention, 0);
    }

    /// A thumbnail-cache fixture under `<base>\Microsoft\Windows\Explorer`,
    /// planned through the real adapter. Returns the manager, the plan and
    /// the paths, in the order of `files`.
    fn thumbnail_fixture(
        base: &str,
        files: &[(&str, &str, &[u8])],
    ) -> (
        CleanupManager<FixturePlatform, StubSource>,
        crate::cleanup::PlanPreview,
        String,
        Vec<String>,
    ) {
        use crate::cleanup::production::thumbnail_header;
        let explorer = std::path::Path::new(base).join(r"Microsoft\Windows\Explorer");
        std::fs::create_dir_all(&explorer).expect("creates Explorer");
        let root = canonical(&explorer);
        let platform = FixturePlatform {
            base: base.to_owned(),
        };
        let source = StubSource::new(SESSION);
        let mut paths = Vec::new();
        let mut ids = Vec::new();
        for (id, name, header) in files {
            let path = format!(r"{root}\{name}");
            let mut bytes = if header.is_empty() {
                thumbnail_header(
                    super::super::production::expected_cache_type(name).unwrap_or(0),
                    24,
                )
                .to_vec()
            } else {
                header.to_vec()
            };
            bytes.resize(4096, 0);
            std::fs::write(&path, &bytes).expect("writes fixture");
            let components = vec![(*name).to_owned()];
            let request = TargetRequest {
                root_path: &root,
                expected_root: &root,
                components: &components,
            };
            let (_, observed) = platform
                .open_target(&request, Access::Inspect)
                .expect("inspects the fixture");
            let mut entry = sample(RootLocation::ExplorerCache, &[], name);
            entry.found.identity = observed.identity;
            entry.found.path = observed.final_path.clone();
            entry.found.root = Arc::from(root.as_str());
            entry.found.depth = 0;
            entry.found.logical_bytes = observed.logical_size.unwrap_or(0);
            entry.found.allocated_bytes = observed.allocated_size;
            entry.found.attributes = Some(observed.attributes);
            entry.found.times = observed.times;
            entry.found.age_days = Some(30);
            source.insert(id, entry.found);
            paths.push(path);
            ids.push((*id).to_owned());
        }
        let manager = CleanupManager::new(platform, Arc::clone(&source), Gate::new());
        let preview = manager.create_plan(SESSION, &ids).expect("plan");
        assert_eq!(preview.items.len(), files.len());
        (manager, preview, root, paths)
    }

    #[test]
    fn a_production_plan_runs_through_the_real_adapter_lock_and_record() {
        let fixture = FixtureDir::new("cleanup-production");
        let journals = FixtureDir::new("cleanup-production-journal");
        let base = canonical(fixture.path());
        let (manager, preview, root, paths) = thumbnail_fixture(
            &base,
            &[
                ("a", "thumbcache_256.db", b""),
                ("b", "thumbcache_96.db", b"XXXX not a thumbnail cache"),
                ("c", "thumbcache_32.db", b""),
            ],
        );
        // A second name for `c` after planning: hard-linked files are kept.
        let link = format!(r"{base}\link.db");
        std::fs::hard_link(&paths[2], &link).expect("hard link");
        // Sentinels: a file in the same folder outside the plan, and one
        // outside the root.
        let sentinel = format!(r"{root}\thumbcache_idx.db");
        std::fs::write(&sentinel, b"sentinel").expect("writes");
        let outside = format!(r"{base}\keep.db");
        std::fs::write(&outside, b"outside").expect("writes");

        let store = JournalStore::at(&canonical(journals.path()), LIMITS);
        manager
            .execute_with_fixture_grant(
                &preview.plan_id,
                &preview.confirmation,
                store.clone(),
                &root,
            )
            .expect("starts");
        let report = wait_for_execution(&manager, &preview.plan_id, Duration::from_secs(10))
            .expect("status")
            .report
            .expect("report");

        assert_eq!(
            report.mode,
            crate::cleanup::executor::ExecutionMode::Production
        );
        assert_eq!(report.state, ExecutionState::Completed);
        assert_eq!(outcome_of(&report, "a"), (Outcome::Deleted, None));
        assert_eq!(
            outcome_of(&report, "b"),
            (Outcome::Skipped, Some(OutcomeReason::ProductionRejected))
        );
        assert_eq!(
            outcome_of(&report, "c"),
            (Outcome::Skipped, Some(OutcomeReason::HardLinked))
        );
        assert!(std::fs::metadata(&paths[0]).is_err());
        for kept in [&paths[1], &paths[2], &link, &sentinel, &outside] {
            assert!(std::fs::metadata(kept).is_ok(), "{kept}");
        }
        assert!(report.journal_complete);
        // The instance lock was released and the record reads back whole.
        drop(store.lock().expect("lock free after the run"));
        let page = history::page(&store.listing(), 0);
        assert_eq!(page.total, 1);
        assert_eq!(page.runs[0].status, RunStatus::Completed);
        assert_eq!(page.runs[0].deleted, 1);
        assert_eq!(page.attention, 0);
    }

    #[test]
    fn another_holder_of_the_instance_lock_blocks_before_consuming() {
        let fixture = FixtureDir::new("cleanup-production-lock");
        let journals = FixtureDir::new("cleanup-production-lock-journal");
        let base = canonical(fixture.path());
        let (manager, preview, root, paths) =
            thumbnail_fixture(&base, &[("a", "thumbcache_256.db", b"")]);
        let directory = canonical(journals.path());
        // Another "instance": a separate store on the same directory.
        let other = JournalStore::at(&directory, LIMITS);
        let held = other.lock().expect("other instance locks");
        let store = JournalStore::at(&directory, LIMITS);
        assert_eq!(
            manager
                .execute_with_fixture_grant(
                    &preview.plan_id,
                    &preview.confirmation,
                    store.clone(),
                    &root,
                )
                .err(),
            Some(CleanupError::OtherInstanceRunning)
        );
        assert!(std::fs::metadata(&paths[0]).is_ok());
        assert_eq!(
            manager.plan(&preview.plan_id).map(|plan| plan.state),
            Ok(crate::cleanup::plan::PlanState::Ready)
        );
        drop(held);
        manager
            .execute_with_fixture_grant(&preview.plan_id, &preview.confirmation, store, &root)
            .expect("starts once the lock is free");
        let report = wait_for_execution(&manager, &preview.plan_id, Duration::from_secs(10))
            .expect("status")
            .report
            .expect("report");
        assert_eq!(report.totals.deleted, 1);
    }
}

#[test]
fn cancel_during_intent_persistence_prevents_deletion() {
    struct CancelJournal<'a> {
        inner: MemoryJournal,
        cancel: &'a Cancellation,
    }
    impl Journal for CancelJournal<'_> {
        fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
            if matches!(record, Record::Intent { .. }) {
                assert!(self.cancel.request());
            }
            self.inner.write(record)
        }
    }
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let cancel = Cancellation::new();
    let mut journal = CancelJournal {
        inner: MemoryJournal::default(),
        cancel: &cancel,
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("run");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert!(h.platform().exists(&path));
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert_eq!(
        journal.inner.types(),
        ["begin", "intent", "outcome", "finish"]
    );
    assert_eq!(inspect(&journal_bytes(&journal.inner), &plan.plan_id), None);
}

#[test]
fn journal_failure_recording_cancelled_intent_stops_without_deleting() {
    struct CancelJournal<'a> {
        inner: MemoryJournal,
        cancel: &'a Cancellation,
    }
    impl Journal for CancelJournal<'_> {
        fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
            if matches!(record, Record::Intent { .. }) {
                assert!(self.cancel.request());
            }
            self.inner.write(record)
        }
    }
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let cancel = Cancellation::new();
    let mut journal = CancelJournal {
        inner: MemoryJournal {
            fail_at: Some(2),
            ..MemoryJournal::default()
        },
        cancel: &cancel,
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("run");
    assert_eq!(report.state, ExecutionState::Failed);
    assert!(!report.journal_complete);
    assert!(h.platform().exists(&path));
    assert_eq!(journal.inner.types(), ["begin", "intent"]);
    assert!(inspect(&journal_bytes(&journal.inner), &plan.plan_id).is_some());
}
#[test]
fn cancel_after_durable_intent_before_authorization_prevents_deletion() {
    struct CancelJournal<'a> {
        inner: MemoryJournal,
        cancel: &'a Cancellation,
    }
    impl Journal for CancelJournal<'_> {
        fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
            self.inner.write(record)?;
            if matches!(record, Record::Intent { .. }) {
                assert!(self.cancel.request());
            }
            Ok(())
        }
    }
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let cancel = Cancellation::new();
    let mut journal = CancelJournal {
        inner: MemoryJournal::default(),
        cancel: &cancel,
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("run");
    assert_eq!(report.state, ExecutionState::Cancelled);
    assert!(h.platform().exists(&path));
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::Cancelled))
    );
    assert_eq!(
        journal.inner.types(),
        ["begin", "intent", "outcome", "finish"]
    );
    assert_eq!(inspect(&journal_bytes(&journal.inner), &plan.plan_id), None);
}

#[test]
fn cancel_during_failed_intent_persistence_deletes_nothing() {
    struct CancelJournal<'a> {
        inner: MemoryJournal,
        cancel: &'a Cancellation,
    }
    impl Journal for CancelJournal<'_> {
        fn write(&mut self, record: &Record<'_>) -> io::Result<()> {
            if matches!(record, Record::Intent { .. }) {
                assert!(self.cancel.request());
            }
            self.inner.write(record)
        }
    }
    let h = Harness::new();
    let path = h.temp("a", "one.tmp");
    let plan = h.plan(&["a"]).expect("plan");
    let cancel = Cancellation::new();
    let mut journal = CancelJournal {
        inner: MemoryJournal {
            fail_at: Some(1),
            ..MemoryJournal::default()
        },
        cancel: &cancel,
    };
    let report = h
        .fixture_run(&plan, LOCAL, &mut journal, &cancel)
        .expect("run");
    assert_eq!(report.state, ExecutionState::Failed);
    assert!(h.platform().exists(&path));
    assert_eq!(
        outcome_of(&report, "a"),
        (Outcome::Skipped, Some(OutcomeReason::JournalUnavailable))
    );
    assert!(!report.journal_complete);
}

/// Simulates `ids` and returns the report once it settles.
fn simulate_report(h: &Harness, ids: &[&str]) -> super::executor::ExecutionReport {
    let plan = h.plan(ids).expect("plan");
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("starts");
    wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5))
        .expect("status")
        .report
        .expect("report")
}

fn thumbnail(h: &Harness, id: &str, name: &str, header: Option<&[u8]>) -> String {
    let path = h.add(id, sample(RootLocation::ExplorerCache, &[], name));
    if let Some(header) = header {
        h.platform().set_header(&path, header);
    }
    path
}

fn verdict(
    report: &super::executor::ExecutionReport,
    id: &str,
) -> Option<super::production::ProductionVerdict> {
    report
        .items
        .iter()
        .find(|item| item.candidate_id == id)
        .expect("item reported")
        .production
}

#[test]
fn a_thumbnail_simulation_reports_the_strict_rule_without_changing_anything() {
    use super::production::{ProductionBlock, thumbnail_header};
    let h = Harness::new();
    let path = thumbnail(&h, "t", "thumbcache_256.db", Some(&thumbnail_header(4, 24)));
    let temp = h.temp("a", "one.tmp");
    let report = simulate_report(&h, &["t", "a"]);
    assert_eq!(report.state, ExecutionState::Completed);
    assert_eq!(outcome_of(&report, "t").0, Outcome::WouldDelete);
    let seen = verdict(&report, "t").expect("verdict");
    assert!(seen.rule_satisfied);
    // The rule passes but no category is enabled: never available.
    assert_eq!(seen.blocked, Some(ProductionBlock::CategoryNotEnabled));
    assert!(!seen.available);
    // Other locations carry no verdict and keep the inspect-only access.
    assert_eq!(verdict(&report, "a"), None);
    let opened = h.platform().opened.lock().expect("opened").clone();
    assert!(opened.contains(&(path.clone(), Access::InspectHeader)));
    assert!(opened.contains(&(temp.clone(), Access::Inspect)));
    assert!(h.platform().exists(&path) && h.platform().exists(&temp));
    assert!(h.platform().deleted.lock().expect("deleted").is_empty());
    // The root was inspected once, when the plan was built.
    assert_eq!(h.platform().inspected_roots.lock().expect("roots").len(), 1);
}

#[test]
fn the_index_unknown_formats_and_truncated_headers_are_blocked_in_simulation() {
    use super::production::{ProductionBlock, thumbnail_header};
    let h = Harness::new();
    thumbnail(&h, "idx", "thumbcache_idx.db", Some(b"\0\0\0\0IMMM"));
    thumbnail(
        &h,
        "fake",
        "thumbcache_32.db",
        Some(b"MZ\x90\0not a cache at all.."),
    );
    thumbnail(
        &h,
        "short",
        "thumbcache_48.db",
        Some(&thumbnail_header(2, 24)[..10]),
    );
    thumbnail(
        &h,
        "wrong",
        "thumbcache_96.db",
        Some(&thumbnail_header(4, 24)),
    );
    let report = simulate_report(&h, &["idx", "fake", "short", "wrong"]);
    let block = |id| verdict(&report, id).and_then(|v| v.blocked);
    assert_eq!(block("idx"), Some(ProductionBlock::NameNotAuthorized));
    assert_eq!(block("fake"), Some(ProductionBlock::FormatNotRecognized));
    assert_eq!(block("short"), Some(ProductionBlock::HeaderTruncated));
    assert_eq!(block("wrong"), Some(ProductionBlock::FormatNotRecognized));
    for id in ["idx", "fake", "short", "wrong"] {
        // Information only: the simulated outcome is unchanged.
        assert_eq!(outcome_of(&report, id).0, Outcome::WouldDelete);
        assert!(!verdict(&report, id).expect("verdict").rule_satisfied);
    }
}

#[test]
fn a_root_that_changed_since_the_plan_is_blocked_in_simulation() {
    use super::fake::ROOT_IDENTITY;
    use super::port::RootFacts;
    use super::production::{ProductionBlock, thumbnail_header};
    use crate::scanner::FileIdentity;
    let h = Harness::new();
    thumbnail(&h, "t", "thumbcache_256.db", Some(&thumbnail_header(4, 24)));
    let plan = h.plan(&["t"]).expect("plan");
    // The folder is swapped after planning: same path, another directory.
    h.platform().set_root(Ok(RootFacts {
        identity: FileIdentity {
            file_id: [0xBB; 16],
            ..ROOT_IDENTITY
        },
        ntfs: true,
        local_fixed: true,
    }));
    h.manager
        .simulate(&plan.plan_id, &plan.confirmation)
        .expect("starts");
    let report = wait_for_execution(&h.manager, &plan.plan_id, Duration::from_secs(5))
        .expect("status")
        .report
        .expect("report");
    assert_eq!(
        verdict(&report, "t").and_then(|v| v.blocked),
        Some(ProductionBlock::RootIdentityMismatch)
    );
}

#[test]
fn an_unverifiable_root_or_volume_is_blocked_in_simulation() {
    use super::fake::ROOT_IDENTITY;
    use super::port::RootFacts;
    use super::production::{ProductionBlock, thumbnail_header};
    let h = Harness::new();
    thumbnail(&h, "t", "thumbcache_256.db", Some(&thumbnail_header(4, 24)));
    h.platform().set_root(Err(FsError::AccessDenied));
    let report = simulate_report(&h, &["t"]);
    assert_eq!(
        verdict(&report, "t").and_then(|v| v.blocked),
        Some(ProductionBlock::RootUnverified)
    );

    let h = Harness::new();
    thumbnail(&h, "t", "thumbcache_256.db", Some(&thumbnail_header(4, 24)));
    h.platform().set_root(Ok(RootFacts {
        identity: ROOT_IDENTITY,
        ntfs: false,
        local_fixed: true,
    }));
    let report = simulate_report(&h, &["t"]);
    assert_eq!(
        verdict(&report, "t").and_then(|v| v.blocked),
        Some(ProductionBlock::UnsupportedVolume)
    );
}
