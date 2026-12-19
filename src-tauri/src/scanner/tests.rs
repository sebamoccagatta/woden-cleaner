//! Behavior of the engine over the in-memory platform. Real file-system
//! behavior (reparse points, hard links, identity) is covered by the Windows
//! adapter tests in `platform::windows::scan`.

use std::time::Duration;

use super::categories::CategoryId;
use super::fake::*;
use super::models::{
    Candidate, CandidateQuery, CategoryReport, CategoryStatus, Eligibility, EligibilityReason,
    IncompleteReason, RiskLevel, RootStatus, ScanState, ScanSummary, SortKey,
};
use super::port::KnownBase;
use super::session::{Limits, ScanError, ScanManager, wait_until_idle};
use crate::safety::{ProtectedRoots, attr};

const WAIT: Duration = Duration::from_secs(10);

fn finished(manager: &ScanManager<FakePlatform>, categories: &[CategoryId]) -> ScanSummary {
    let status = manager.start(categories.to_vec()).expect("starts");
    let session = status.session_id.expect("session id");
    let done = wait_until_idle(manager, WAIT);
    assert!(!done.state.is_active(), "scan did not finish");
    manager.summary(&session).expect("summary")
}

fn scan(
    platform: FakePlatform,
    categories: &[CategoryId],
) -> (ScanManager<FakePlatform>, ScanSummary) {
    scan_with(platform, categories, Limits::default())
}

fn scan_with(
    platform: FakePlatform,
    categories: &[CategoryId],
    limits: Limits,
) -> (ScanManager<FakePlatform>, ScanSummary) {
    let manager = ScanManager::new(platform, limits);
    let summary = finished(&manager, categories);
    (manager, summary)
}

fn report(summary: &ScanSummary, category: CategoryId) -> &CategoryReport {
    summary
        .categories
        .iter()
        .find(|report| report.category == category)
        .expect("category report")
}

fn all() -> CandidateQuery {
    CandidateQuery::default()
}

fn entries(
    manager: &ScanManager<FakePlatform>,
    summary: &ScanSummary,
    category: CategoryId,
) -> Vec<Candidate> {
    manager
        .candidates(&summary.session_id, category, &all(), 0, 100)
        .expect("page")
        .items
}

fn entry<'a>(items: &'a [Candidate], name: &str) -> &'a Candidate {
    items
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("{name} not reported"))
}

fn names(
    manager: &ScanManager<FakePlatform>,
    summary: &ScanSummary,
    category: CategoryId,
) -> Vec<String> {
    let page = manager
        .candidates(&summary.session_id, category, &all(), 0, 100)
        .expect("page");
    let mut names: Vec<_> = page.items.into_iter().map(|c| c.name).collect();
    names.sort();
    names
}

#[test]
fn reports_only_old_files_inside_the_authorized_root() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\old.tmp"), 30, 5_000);
    platform.file(&format!(r"{TEMP}\setup.exe"), 30, 9_000);
    platform.file(&format!(r"{TEMP}\fresh.tmp"), 2, 5_000);
    platform.file(&format!(r"{TEMP}\deep\nested\cache.bin"), 60, 100);
    platform.file(&format!(r"{LOCAL}\outside.tmp"), 90, 100);

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    assert_eq!(summary.state, ScanState::Completed);
    assert!(summary.incomplete_reasons.is_empty());
    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.status, CategoryStatus::Completed);
    assert_eq!(temp.roots[0].status, RootStatus::Scanned);
    assert_eq!(temp.roots[0].path.as_deref(), Some(TEMP));
    assert_eq!(temp.files_examined, 4);
    assert_eq!(temp.directories_examined, 3);
    assert_eq!(temp.tally.candidates, 2);
    assert_eq!(temp.tally.eligible, 1);
    assert_eq!(temp.tally.needs_review, 1);
    assert_eq!(temp.tally.protected, 1);
    assert_eq!(temp.skipped.recent, 1);
    assert_eq!(
        names(&manager, &summary, CategoryId::UserTemp),
        ["cache.bin", "old.tmp", "setup.exe"]
    );

    let page = manager
        .candidates(&summary.session_id, CategoryId::UserTemp, &all(), 0, 100)
        .expect("page");
    let old = page
        .items
        .iter()
        .find(|c| c.name == "old.tmp")
        .expect("old");
    assert_eq!(old.display_path, format!(r"{TEMP}\old.tmp"));
    assert_eq!(old.risk, RiskLevel::Low);
    assert_eq!(old.age_days, Some(30));
    assert_eq!(old.logical_bytes, 5_000);
    assert_eq!(old.allocated_bytes, Some(8_192));
    assert_eq!(old.reclaimable_bytes, Some(8_192));
    assert_eq!(old.eligibility, Eligibility::Eligible);
    assert_eq!(old.eligibility_reason, None);
    let exe = entry(&page.items, "setup.exe");
    assert_eq!(exe.risk, RiskLevel::High);
    assert_eq!(exe.eligibility, Eligibility::Protected);
    assert_eq!(exe.eligibility_reason, Some(EligibilityReason::Executable));
    assert_eq!(exe.reclaimable_bytes, None);
    let unknown = entry(&page.items, "cache.bin");
    assert_eq!(unknown.risk, RiskLevel::Medium);
    assert_eq!(unknown.eligibility, Eligibility::NeedsReview);
    assert_eq!(
        unknown.eligibility_reason,
        Some(EligibilityReason::UnrecognizedType)
    );
    // Only the eligible file counts as reclaimable; the unknown type has its
    // own estimate.
    assert_eq!(temp.tally.reclaimable_bytes, 8_192);
    assert_eq!(temp.tally.review_bytes, 4_096);
}

#[test]
fn only_selected_categories_are_scanned() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\old.tmp"), 30, 10);
    platform.file(&format!(r"{EXPLORER}\thumbcache_256.db"), 30, 10);

    let (manager, summary) = scan(platform, &[CategoryId::ThumbnailCache]);

    assert_eq!(summary.categories.len(), 1);
    assert_eq!(summary.categories[0].category, CategoryId::ThumbnailCache);
    assert_eq!(summary.totals.tally.candidates, 1);
    assert_eq!(
        manager
            .candidates(&summary.session_id, CategoryId::UserTemp, &all(), 0, 10)
            .unwrap_err(),
        ScanError::InvalidArgument
    );
}

#[test]
fn allowlists_limit_what_each_category_reports() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{EXPLORER}\thumbcache_256.db"), 30, 10);
    platform.file(&format!(r"{EXPLORER}\iconcache_256.db"), 30, 10);
    platform.file(&format!(r"{EXPLORER}\sub\thumbcache_32.db"), 30, 10);
    platform.file(&format!(r"{USER_ARCHIVE}\AppCrash_x\Report.wer"), 30, 10);
    platform.file(&format!(r"{USER_ARCHIVE}\AppCrash_x\tool.exe"), 30, 10);

    let (manager, summary) = scan(
        platform,
        &[CategoryId::ThumbnailCache, CategoryId::ErrorReports],
    );

    assert_eq!(
        names(&manager, &summary, CategoryId::ThumbnailCache),
        ["thumbcache_256.db"]
    );
    let thumbs = report(&summary, CategoryId::ThumbnailCache);
    assert_eq!(thumbs.skipped.not_allowlisted, 1);
    // Subfolders are outside the thumbnail category's scope, not a limit.
    assert_eq!(thumbs.depth_limited_directories, 0);
    assert_eq!(thumbs.status, CategoryStatus::Completed);

    assert_eq!(
        names(&manager, &summary, CategoryId::ErrorReports),
        ["Report.wer"]
    );
    let reports = report(&summary, CategoryId::ErrorReports);
    assert_eq!(reports.skipped.not_allowlisted, 1);
    // Missing WER folders are normal: nothing to find, not a failure.
    assert_eq!(reports.roots[1].status, RootStatus::Missing);
    assert_eq!(reports.status, CategoryStatus::Completed);
}

#[test]
fn never_follows_or_reports_reparse_points() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\junction\inside.tmp"), 30, 10);
    platform.edit(&format!(r"{TEMP}\junction"), |node| {
        node.attributes |= attr::REPARSE_POINT;
        node.reparse_tag = 0xA000_0003;
    });
    platform.file(&format!(r"{TEMP}\link.tmp"), 30, 10);
    platform.edit(&format!(r"{TEMP}\link.tmp"), |node| {
        node.reparse_tag = 0xA000_000C
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.tally.candidates, 0);
    assert_eq!(temp.skipped.reparse_point, 2);
    assert_eq!(temp.directories_examined, 1);
    assert!(names(&manager, &summary, CategoryId::UserTemp).is_empty());
}

#[test]
fn skips_cloud_offline_read_only_and_system_files() {
    let platform = FakePlatform::new();
    for (name, bits) in [
        ("cloud.tmp", attr::RECALL_ON_DATA_ACCESS),
        ("offline.tmp", attr::OFFLINE),
        ("pinned.tmp", attr::PINNED),
        ("readonly.tmp", attr::READONLY),
        ("system.tmp", attr::SYSTEM),
    ] {
        let path = format!(r"{TEMP}\{name}");
        platform.file(&path, 30, 10);
        platform.edit(&path, |node| node.attributes |= bits);
    }

    let (_, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.tally.candidates, 0);
    assert_eq!(temp.skipped.cloud_or_offline, 3);
    assert_eq!(temp.skipped.protected, 2);
}

#[test]
fn inaccessible_directories_make_the_result_partial() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\old.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\locked\secret.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\listing\a.tmp"), 30, 10);
    platform.fault(|faults| {
        faults.deny.insert(format!(r"{TEMP}\locked").to_uppercase());
        faults
            .deny_listing
            .insert(format!(r"{TEMP}\listing").to_uppercase());
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(summary.state, ScanState::Completed);
    assert_eq!(temp.status, CategoryStatus::Partial);
    assert_eq!(temp.roots[0].status, RootStatus::Partial);
    assert_eq!(temp.inaccessible_directories, 2);
    assert_eq!(
        summary.incomplete_reasons,
        [IncompleteReason::InaccessibleLocations]
    );
    assert_eq!(names(&manager, &summary, CategoryId::UserTemp), ["old.tmp"]);
}

#[test]
fn a_listing_that_fails_midway_keeps_what_was_read() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\b.tmp"), 30, 10);
    platform.fault(|faults| {
        faults.fail_midway.insert(TEMP.to_uppercase());
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    assert_eq!(names(&manager, &summary, CategoryId::UserTemp), ["a.tmp"]);
    assert_eq!(
        report(&summary, CategoryId::UserTemp).status,
        CategoryStatus::Partial
    );
}

#[test]
fn an_inaccessible_root_makes_the_category_unavailable() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{WINDOWS_TEMP}\old.tmp"), 30, 10);
    platform.fault(|faults| {
        faults.deny.insert(WINDOWS_TEMP.to_uppercase());
    });

    let (_, summary) = scan(platform, &[CategoryId::WindowsTemp]);

    let windows = report(&summary, CategoryId::WindowsTemp);
    assert_eq!(windows.status, CategoryStatus::Unavailable);
    assert_eq!(windows.roots[0].status, RootStatus::Inaccessible);
    assert_eq!(summary.state, ScanState::Completed);
    assert!(
        summary
            .incomplete_reasons
            .contains(&IncompleteReason::InaccessibleLocations)
    );
}

#[test]
fn roots_behind_reparse_points_or_unresolved_are_unverifiable() {
    let platform = FakePlatform::new();
    platform.edit(LOCAL, |node| node.attributes |= attr::REPARSE_POINT);
    let (_, summary) = scan(platform, &[CategoryId::UserTemp]);
    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.roots[0].status, RootStatus::Unverifiable);
    assert_eq!(temp.status, CategoryStatus::Unavailable);

    let platform = FakePlatform::new().without_base(KnownBase::LocalAppData);
    let (_, summary) = scan(platform, &[CategoryId::UserTemp]);
    assert_eq!(
        report(&summary, CategoryId::UserTemp).roots[0].status,
        RootStatus::Unverifiable
    );
}

#[test]
fn files_that_vanish_or_change_during_the_scan_are_skipped() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\gone.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\busy.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\stable.tmp"), 30, 10);
    platform.fault(|faults| {
        faults
            .vanish_on_inspect
            .insert(format!(r"{TEMP}\gone.tmp").to_uppercase());
        faults
            .change_on_inspect
            .insert(format!(r"{TEMP}\busy.tmp").to_uppercase());
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.skipped.vanished, 1);
    assert_eq!(temp.skipped.changed_during_scan, 1);
    assert_eq!(
        names(&manager, &summary, CategoryId::UserTemp),
        ["stable.tmp"]
    );
    assert!(
        summary
            .incomplete_reasons
            .contains(&IncompleteReason::SkippedItems)
    );
}

#[test]
fn a_substituted_intermediate_directory_is_not_entered() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\swapped\child.tmp"), 30, 10);
    platform.fault(|faults| {
        faults
            .swapped
            .insert(format!(r"{TEMP}\swapped").to_uppercase());
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.skipped.changed_during_scan, 1);
    assert_eq!(temp.directories_examined, 1);
    assert!(names(&manager, &summary, CategoryId::UserTemp).is_empty());
}

/// N-02: a directory whose attributes change to a forbidden state between the
/// listing and the open is not entered.
#[test]
fn directories_whose_attributes_changed_after_listing_are_not_entered() {
    let platform = FakePlatform::new();
    let cases = [
        ("system", attr::SYSTEM, "protected"),
        ("offline", attr::OFFLINE, "cloud"),
        ("cloud", attr::RECALL_ON_DATA_ACCESS, "cloud"),
        ("recall", attr::RECALL_ON_OPEN, "cloud"),
        ("reparse", attr::REPARSE_POINT, "reparse"),
    ];
    for (name, _, _) in cases {
        platform.file(&format!(r"{TEMP}\{name}\inside.tmp"), 30, 10);
    }
    platform.file(&format!(r"{TEMP}\plain\kept.tmp"), 30, 10);
    platform.fault(|faults| {
        for (name, bits, _) in cases {
            faults.attributes_on_open.insert(
                format!(r"{TEMP}\{name}").to_uppercase(),
                attr::DIRECTORY | bits,
            );
        }
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.skipped.protected, 1);
    assert_eq!(temp.skipped.cloud_or_offline, 3);
    assert_eq!(temp.skipped.reparse_point, 1);
    // Only the root and the unchanged directory were listed.
    assert_eq!(temp.directories_examined, 2);
    assert_eq!(
        names(&manager, &summary, CategoryId::UserTemp),
        ["kept.tmp"]
    );
}

/// N-02: the root policy's only exception (system bit on root components) is
/// not inherited by offline or cloud components.
#[test]
fn root_components_that_are_offline_or_cloud_make_the_root_unverifiable() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    platform.edit(LOCAL, |node| node.attributes |= attr::SYSTEM);
    let (_, summary) = scan(platform, &[CategoryId::UserTemp]);
    assert_eq!(
        report(&summary, CategoryId::UserTemp).roots[0].status,
        RootStatus::Scanned
    );

    let platform = FakePlatform::new();
    platform.edit(LOCAL, |node| node.attributes |= attr::RECALL_ON_OPEN);
    let (_, summary) = scan(platform, &[CategoryId::UserTemp]);
    assert_eq!(
        report(&summary, CategoryId::UserTemp).roots[0].status,
        RootStatus::Unverifiable
    );
}

/// R-02: a cancel that lands while a pending directory fails to open stops the
/// queue: no further directory is opened.
#[test]
fn cancelling_during_a_failing_open_stops_the_pending_queue() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    let pending: Vec<String> = (1..=5).map(|i| format!(r"{TEMP}\d{i}")).collect();
    for dir in &pending {
        platform.file(&format!(r"{dir}\x.tmp"), 30, 10);
    }
    platform.fault(|faults| {
        for dir in &pending {
            faults.deny.insert(dir.to_uppercase());
        }
    });
    // The stack is LIFO: the last listed directory is opened first.
    let first = pending.last().expect("pending").clone();
    platform.hold_open(&first);
    let manager = ScanManager::new(platform, Limits::default());

    let session = manager
        .start(vec![CategoryId::UserTemp])
        .expect("starts")
        .session_id
        .expect("id");
    manager.platform().wait_until_held();
    manager.cancel(&session).expect("cancels");
    manager.platform().release();

    let done = wait_until_idle(&manager, WAIT);
    assert_eq!(done.state, ScanState::Cancelled);
    assert_eq!(*manager.platform().opened.lock().expect("lock"), [first]);
    let summary = manager.summary(&session).expect("summary");
    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.status, CategoryStatus::Cancelled);
    // Partial results found before the cancel are kept.
    let page = manager
        .candidates(&session, CategoryId::UserTemp, &all(), 0, 10)
        .expect("page");
    assert_eq!(page.total, 1);
}

#[test]
fn cancelling_during_the_last_failing_open_keeps_partial_results() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    let pending: Vec<String> = (1..=1).map(|i| format!(r"{TEMP}\d{i}")).collect();
    for dir in &pending {
        platform.file(&format!(r"{dir}\x.tmp"), 30, 10);
    }
    platform.fault(|faults| {
        for dir in &pending {
            faults.deny.insert(dir.to_uppercase());
        }
    });
    // The stack is LIFO: the last listed directory is opened first.
    let first = pending.last().expect("pending").clone();
    platform.hold_open(&first);
    let manager = ScanManager::new(platform, Limits::default());

    let session = manager
        .start(vec![CategoryId::UserTemp])
        .expect("starts")
        .session_id
        .expect("id");
    manager.platform().wait_until_held();
    manager.cancel(&session).expect("cancels");
    manager.platform().release();

    let done = wait_until_idle(&manager, WAIT);
    assert_eq!(done.state, ScanState::Cancelled);
    assert_eq!(*manager.platform().opened.lock().expect("lock"), [first]);
    let summary = manager.summary(&session).expect("summary");
    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.status, CategoryStatus::Cancelled);
    // Partial results found before the cancel are kept.
    let page = manager
        .candidates(&session, CategoryId::UserTemp, &all(), 0, 10)
        .expect("page");
    assert_eq!(page.total, 1);
}

/// A panic in the worker ends the session as `Failed`, releases its entries
/// and lets a new session start (unwinding builds; release builds abort).
#[test]
fn a_worker_panic_fails_the_session_and_frees_the_slot() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\boom\b.tmp"), 30, 10);
    platform.fault(|faults| {
        faults.panic_on_open = Some(format!(r"{TEMP}\boom").to_uppercase());
    });
    let manager = ScanManager::new(platform, Limits::default());

    let session = manager
        .start(vec![CategoryId::UserTemp])
        .expect("starts")
        .session_id
        .expect("id");
    let done = wait_until_idle(&manager, WAIT);
    assert_eq!(done.state, ScanState::Failed);
    assert_eq!(done.current_category, None);
    let page = manager
        .candidates(&session, CategoryId::UserTemp, &all(), 0, 10)
        .expect("page");
    assert_eq!(page.total, 0, "partial entries are released");

    manager
        .platform()
        .fault(|faults| faults.panic_on_open = None);
    let next = manager
        .start(vec![CategoryId::UserTemp])
        .expect("not blocked");
    assert_eq!(next.state, ScanState::Running);
    assert_eq!(wait_until_idle(&manager, WAIT).state, ScanState::Completed);
}

/// R-01: documents a known limit, not a desired outcome. Classification uses
/// names, location, attributes and metadata and never reads contents, so a
/// sensitive file renamed with a disposable extension passes as `Eligible`.
/// Without a recognized extension the same file only reaches `NeedsReview`.
#[test]
fn a_renamed_sensitive_file_is_classified_by_its_name_not_its_contents() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\Login Data"), 30, 4_096);
    platform.file(&format!(r"{TEMP}\exported-passwords.tmp"), 30, 4_096);
    platform.file(&format!(r"{TEMP}\customers.tmp"), 30, 4_096);
    platform.file(&format!(r"{TEMP}\customers"), 30, 4_096);

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);
    let items = entries(&manager, &summary, CategoryId::UserTemp);

    // A name that still says what it is stays protected.
    assert_eq!(
        entry(&items, "Login Data").eligibility,
        Eligibility::Protected
    );
    assert_eq!(
        entry(&items, "exported-passwords.tmp").eligibility,
        Eligibility::Protected
    );
    // Renamed to a generic temporary name: nothing in the metadata reveals it.
    assert_eq!(
        entry(&items, "customers.tmp").eligibility,
        Eligibility::Eligible
    );
    assert_eq!(
        entry(&items, "customers").eligibility,
        Eligibility::NeedsReview
    );
}

#[test]
fn hard_links_are_reported_once_and_need_review() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10_000);
    platform.hard_link(
        &format!(r"{TEMP}\a.tmp"),
        &format!(r"{TEMP}\sub\a-link.tmp"),
    );

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.tally.candidates, 1);
    assert_eq!(temp.skipped.duplicate, 1);
    assert_eq!(temp.tally.needs_review, 1);
    assert_eq!(temp.tally.reclaimable_bytes, 0);
    assert_eq!(temp.tally.review_bytes, 0);
    let page = manager
        .candidates(&summary.session_id, CategoryId::UserTemp, &all(), 0, 10)
        .expect("page");
    assert_eq!(page.items[0].hard_links, Some(2));
    assert_eq!(page.items[0].eligibility, Eligibility::NeedsReview);
}

#[test]
fn protected_folders_inside_a_root_are_never_reported() {
    let platform = FakePlatform::new().with_protected(ProtectedRoots::new(
        Vec::new(),
        vec![format!(r"{TEMP}\Redirected")],
    ));
    platform.file(&format!(r"{TEMP}\Redirected\doc.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\ok.tmp"), 30, 10);

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    assert_eq!(names(&manager, &summary, CategoryId::UserTemp), ["ok.tmp"]);
    assert_eq!(report(&summary, CategoryId::UserTemp).skipped.protected, 1);
}

#[test]
fn unknown_or_odd_metadata_is_never_eligible() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\nosize.tmp"), 30, 10);
    platform.edit(&format!(r"{TEMP}\nosize.tmp"), |node| node.size = None);
    platform.file(&format!(r"{TEMP}\notime.tmp"), 30, 10);
    platform.edit(&format!(r"{TEMP}\notime.tmp"), |node| {
        node.times.created = 0
    });
    platform.file(&format!(r"{TEMP}\future.tmp"), -30, 10);
    platform.file(&format!(r"{TEMP}\moved.tmp"), 30, 10);
    platform.edit(&format!(r"{TEMP}\moved.tmp"), |node| {
        node.times.changed = NOW - DAY
    });
    platform.file(&format!("{TEMP}\\bad\\\u{FFFD}.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\huge.tmp"), 30, u64::MAX / 2);
    platform.edit(&format!(r"{TEMP}\huge.tmp"), |node| node.allocated = None);

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.skipped.uncertain_metadata, 1);
    assert_eq!(temp.skipped.recent, 2);
    assert_eq!(temp.skipped.invalid_name, 1);
    let items = entries(&manager, &summary, CategoryId::UserTemp);
    assert_eq!(items.len(), 2);
    let huge = entry(&items, "huge.tmp");
    assert_eq!(huge.eligibility, Eligibility::NotVerifiable);
    assert_eq!(
        huge.eligibility_reason,
        Some(EligibilityReason::UnknownAllocation)
    );
    let notime = entry(&items, "notime.tmp");
    assert_eq!(notime.eligibility, Eligibility::NotVerifiable);
    assert_eq!(
        notime.eligibility_reason,
        Some(EligibilityReason::UncertainTimestamps)
    );
    assert_eq!(notime.age_days, None);
    assert!(items.iter().all(|c| c.reclaimable_bytes.is_none()));
    assert_eq!(temp.tally.candidates, 0);
    assert_eq!(temp.tally.not_verifiable, 2);
    assert_eq!(temp.tally.logical_bytes, 0);
    assert_eq!(temp.tally.reclaimable_bytes, 0);
    assert_eq!(temp.tally.excluded_bytes, crate::system::MAX_SAFE_BYTES);
    assert_eq!(temp.status, CategoryStatus::Partial);
    assert!(
        summary
            .incomplete_reasons
            .contains(&IncompleteReason::SkippedItems)
    );
}

#[test]
fn depth_beyond_the_category_limit_is_reported_as_incomplete() {
    let platform = FakePlatform::new();
    let mut path = TEMP.to_owned();
    for level in 0..14 {
        path.push_str(&format!(r"\d{level}"));
    }
    platform.file(&format!(r"{path}\deep.tmp"), 30, 10);

    let (_, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.tally.candidates, 0);
    assert_eq!(temp.depth_limited_directories, 1);
    assert_eq!(temp.status, CategoryStatus::Partial);
    assert_eq!(summary.incomplete_reasons, [IncompleteReason::DepthLimit]);
}

#[test]
fn the_entry_limit_stops_the_scan_and_says_so() {
    let platform = FakePlatform::new();
    for index in 0..20 {
        platform.file(&format!(r"{TEMP}\f{index}.tmp"), 30, 10);
    }
    platform.file(&format!(r"{EXPLORER}\thumbcache_256.db"), 30, 10);
    let limits = Limits {
        max_entries: 5,
        ..Limits::default()
    };

    let (_, summary) = scan_with(
        platform,
        &[CategoryId::UserTemp, CategoryId::ThumbnailCache],
        limits,
    );

    assert_eq!(summary.state, ScanState::Completed);
    assert_eq!(summary.totals.files_examined, 5);
    assert_eq!(summary.incomplete_reasons, [IncompleteReason::EntryLimit]);
    assert_eq!(
        report(&summary, CategoryId::UserTemp).status,
        CategoryStatus::Partial
    );
    assert_eq!(
        report(&summary, CategoryId::ThumbnailCache).status,
        CategoryStatus::Skipped
    );
    assert_eq!(summary.limits.max_entries, 5);
}

#[test]
fn the_candidate_limit_bounds_memory_and_says_so() {
    let platform = FakePlatform::new();
    for index in 0..10 {
        platform.file(&format!(r"{TEMP}\f{index}.tmp"), 30, 10);
    }
    let limits = Limits {
        max_candidates: 3,
        ..Limits::default()
    };

    let (_, summary) = scan_with(platform, &[CategoryId::UserTemp], limits);

    assert_eq!(summary.totals.tally.candidates, 3);
    assert_eq!(
        summary.incomplete_reasons,
        [IncompleteReason::CandidateLimit]
    );
}

#[test]
fn cancellation_is_cooperative_and_leaves_partial_results() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    platform.file(&format!(r"{TEMP}\held\b.tmp"), 30, 10);
    platform.file(&format!(r"{EXPLORER}\thumbcache_256.db"), 30, 10);
    platform.hold(&format!(r"{TEMP}\held"));
    let manager = ScanManager::new(platform, Limits::default());

    let started = manager
        .start(vec![CategoryId::UserTemp, CategoryId::ThumbnailCache])
        .expect("starts");
    let session = started.session_id.expect("id");
    manager.platform().wait_until_held();

    let cancelling = manager.cancel(&session).expect("cancels");
    assert_eq!(cancelling.state, ScanState::Cancelling);
    assert_eq!(cancelling.current_category, Some(CategoryId::UserTemp));
    // Cancelling twice is harmless.
    assert_eq!(
        manager.cancel(&session).expect("idempotent").state,
        ScanState::Cancelling
    );
    assert_eq!(
        manager
            .candidates(&session, CategoryId::UserTemp, &all(), 0, 10)
            .unwrap_err(),
        ScanError::InProgress
    );
    manager.platform().release();

    let done = wait_until_idle(&manager, WAIT);
    assert_eq!(done.state, ScanState::Cancelled);
    let summary = manager.summary(&session).expect("summary");
    assert_eq!(summary.incomplete_reasons[0], IncompleteReason::Cancelled);
    assert_eq!(
        report(&summary, CategoryId::UserTemp).status,
        CategoryStatus::Cancelled
    );
    assert_eq!(
        report(&summary, CategoryId::ThumbnailCache).status,
        CategoryStatus::Cancelled
    );
    assert_eq!(
        report(&summary, CategoryId::ThumbnailCache).roots[0].status,
        RootStatus::Cancelled
    );
    // What was found before the cancel stays available.
    let page = manager
        .candidates(&session, CategoryId::UserTemp, &all(), 0, 10)
        .expect("page");
    assert_eq!(page.total, 1);
    // Cancelling a finished session reports its final state.
    assert_eq!(
        manager.cancel(&session).expect("final").state,
        ScanState::Cancelled
    );
}

#[test]
fn only_one_session_runs_and_new_sessions_invalidate_old_ones() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\held\a.tmp"), 30, 10);
    platform.hold(&format!(r"{TEMP}\held"));
    let manager = ScanManager::new(platform, Limits::default());

    let first = manager.start(vec![CategoryId::UserTemp]).expect("starts");
    let first_id = first.session_id.expect("id");
    manager.platform().wait_until_held();
    assert_eq!(
        manager.start(vec![CategoryId::UserTemp]).unwrap_err(),
        ScanError::AlreadyRunning
    );
    assert_eq!(
        manager.status().session_id.as_deref(),
        Some(first_id.as_str())
    );
    manager.platform().release();
    assert_eq!(wait_until_idle(&manager, WAIT).state, ScanState::Completed);
    assert_eq!(
        manager
            .summary(&first_id)
            .expect("summary")
            .totals
            .tally
            .candidates,
        1
    );

    let second = finished(&manager, &[CategoryId::UserTemp]);
    assert_ne!(second.session_id, first_id);
    assert_eq!(
        manager.summary(&first_id).unwrap_err(),
        ScanError::StaleSession
    );
    assert_eq!(
        manager
            .candidates(&first_id, CategoryId::UserTemp, &all(), 0, 10)
            .unwrap_err(),
        ScanError::StaleSession
    );
    assert_eq!(
        manager.cancel(&first_id).unwrap_err(),
        ScanError::StaleSession
    );
}

#[test]
fn concurrent_starts_never_create_two_active_sessions() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\held\a.tmp"), 30, 10);
    platform.hold(&format!(r"{TEMP}\held"));
    let manager = ScanManager::new(platform, Limits::default());

    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| manager.start(vec![CategoryId::UserTemp])))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("joins"))
            .collect()
    });
    manager.platform().release();

    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(
        results
            .iter()
            .filter_map(|result| result.as_ref().err())
            .all(|error| *error == ScanError::AlreadyRunning)
    );
    assert_eq!(wait_until_idle(&manager, WAIT).state, ScanState::Completed);
}

#[test]
fn arguments_are_validated_before_anything_is_read() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    let manager = ScanManager::new(platform, Limits::default());

    assert_eq!(manager.status().state, ScanState::Idle);
    assert_eq!(
        manager.start(Vec::new()).unwrap_err(),
        ScanError::InvalidArgument
    );
    assert_eq!(manager.summary("").unwrap_err(), ScanError::StaleSession);
    assert_eq!(
        manager.summary(&"x".repeat(65)).unwrap_err(),
        ScanError::StaleSession
    );

    let summary = finished(&manager, &[CategoryId::UserTemp]);
    let id = summary.session_id.as_str();
    assert_eq!(
        manager
            .candidates(id, CategoryId::UserTemp, &all(), 0, 0)
            .unwrap_err(),
        ScanError::InvalidArgument
    );
    assert_eq!(
        manager
            .candidates(id, CategoryId::UserTemp, &all(), 0, 101)
            .unwrap_err(),
        ScanError::InvalidArgument
    );
    assert_eq!(
        manager
            .candidates(id, CategoryId::UserTemp, &all(), 2, 10)
            .unwrap_err(),
        ScanError::InvalidArgument
    );
    assert_eq!(
        manager
            .candidates(id, CategoryId::UserTemp, &all(), 1, 10)
            .expect("end")
            .items
            .len(),
        0
    );
    assert_eq!(
        manager
            .candidates(id, CategoryId::UserTemp, &all(), 0, 100)
            .expect("max")
            .items
            .len(),
        1
    );
    assert_eq!(
        manager.summary("scan-other").unwrap_err(),
        ScanError::StaleSession
    );
}

#[test]
fn pagination_walks_every_candidate_exactly_once() {
    let platform = FakePlatform::new();
    for index in 0..25u64 {
        platform.file(&format!(r"{TEMP}\f{index:02}.tmp"), 30, (index + 1) * 5_000);
    }
    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let mut seen = Vec::new();
    let mut offset = 0;
    loop {
        let page = manager
            .candidates(
                &summary.session_id,
                CategoryId::UserTemp,
                &all(),
                offset,
                10,
            )
            .expect("page");
        assert_eq!(page.total, 25);
        assert!(page.items.len() <= 10);
        if page.items.is_empty() {
            break;
        }
        offset += u32::try_from(page.items.len()).expect("fits");
        seen.extend(page.items);
    }
    assert_eq!(seen.len(), 25);
    assert!(
        seen.windows(2)
            .all(|pair| pair[0].logical_bytes >= pair[1].logical_bytes)
    );
    let ids: std::collections::HashSet<_> = seen.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), 25);
}

#[test]
fn status_and_summary_serialize_to_the_ipc_shape() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\a.tmp"), 30, 10);
    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let status = serde_json::to_value(manager.status()).expect("status");
    for key in [
        "sessionId",
        "state",
        "categories",
        "currentCategory",
        "filesExamined",
        "directoriesExamined",
        "candidatesFound",
        "reclaimableBytes",
        "elapsedMs",
    ] {
        assert!(status.get(key).is_some(), "status.{key}");
    }
    assert_eq!(status["state"], "completed");
    assert_eq!(status["categories"][0], "user-temp");

    let json = serde_json::to_value(&summary).expect("summary");
    assert_eq!(json["categories"][0]["roots"][0]["location"], "userTemp");
    assert_eq!(json["categories"][0]["roots"][0]["status"], "scanned");
    assert_eq!(json["categories"][0]["status"], "completed");
    assert!(
        json["incompleteReasons"]
            .as_array()
            .is_some_and(|r| r.is_empty())
    );
    assert_eq!(json["limits"]["maxCandidates"], 50_000);

    for key in [
        "eligible",
        "needsReview",
        "protected",
        "notVerifiable",
        "reclaimableBytes",
        "reviewBytes",
        "excludedBytes",
    ] {
        assert!(json["totals"].get(key).is_some(), "totals.{key}");
        assert!(json["categories"][0].get(key).is_some(), "category.{key}");
    }
    let page = manager
        .candidates(&summary.session_id, CategoryId::UserTemp, &all(), 0, 10)
        .expect("page");
    let candidate = serde_json::to_value(&page.items[0]).expect("candidate");
    assert_eq!(candidate["eligibility"], "eligible");
    assert!(candidate["eligibilityReason"].is_null());
    assert_eq!(candidate["ageDays"], 30);
    assert_eq!(candidate["hardLinks"], 1);

    let idle = serde_json::to_value(super::models::ScanStatus::idle()).expect("idle");
    assert!(idle["sessionId"].is_null());
    assert_eq!(idle["state"], "idle");
}

#[test]
fn an_old_virtual_disk_in_temp_is_protected_and_never_reclaimable() {
    let platform = FakePlatform::new();
    let vhdx = format!(r"{TEMP}\swap.vhdx");
    platform.file(&vhdx, 120, 36 * 1024 * 1024);
    platform.file(&format!(r"{TEMP}\old.tmp"), 30, 5_000);

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let temp = report(&summary, CategoryId::UserTemp);
    let items = entries(&manager, &summary, CategoryId::UserTemp);
    let disk = entry(&items, "swap.vhdx");
    assert_eq!(disk.eligibility, Eligibility::Protected);
    assert_eq!(
        disk.eligibility_reason,
        Some(EligibilityReason::VirtualDisk)
    );
    assert_eq!(disk.risk, RiskLevel::High);
    assert_eq!(disk.reclaimable_bytes, None);
    // Protected entries are never opened, not even for attributes.
    assert_eq!(disk.allocated_bytes, None);
    assert_eq!(disk.hard_links, None);
    assert_eq!(temp.tally.protected, 1);
    assert_eq!(temp.tally.candidates, 1);
    assert_eq!(temp.tally.reclaimable_bytes, 8_192);
    assert_eq!(temp.tally.excluded_bytes, 36 * 1024 * 1024);
    assert_eq!(summary.totals.tally.reclaimable_bytes, 8_192);
    assert_eq!(manager.status().reclaimable_bytes, 8_192);
    assert_eq!(manager.status().candidates_found, 1);
}

#[test]
fn code_libraries_native_modules_and_installers_are_protected_anywhere_in_temp() {
    let platform = FakePlatform::new();
    let cases = [
        ("tool.EXE", EligibilityReason::Executable),
        ("helper.dll", EligibilityReason::Executable),
        ("stale.dll.tmp", EligibilityReason::Executable),
        ("script.PS1", EligibilityReason::Executable),
        ("addon.node", EligibilityReason::NativeModule),
        (
            ".78f127ffb2fffece-00000000.node",
            EligibilityReason::NativeModule,
        ),
        ("setup.msi", EligibilityReason::Installer),
        ("package.CAB", EligibilityReason::Installer),
    ];
    for (name, _) in cases {
        platform.file(&format!(r"{TEMP}\build\{name}"), 60, 4_096);
    }
    platform.file(
        &format!(r"{TEMP}\proj\node_modules\x\build\Release\binding.node"),
        60,
        4_096,
    );

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let items = entries(&manager, &summary, CategoryId::UserTemp);
    for (name, reason) in cases {
        let found = entry(&items, name);
        assert_eq!(found.eligibility, Eligibility::Protected, "{name}");
        assert_eq!(found.eligibility_reason, Some(reason), "{name}");
    }
    assert_eq!(
        entry(&items, "binding.node").eligibility_reason,
        Some(EligibilityReason::NativeModule)
    );
    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.tally.protected, 9);
    assert_eq!(temp.tally.candidates, 0);
    assert_eq!(temp.tally.reclaimable_bytes, 0);
    assert_eq!(temp.tally.review_bytes, 0);
}

#[test]
fn unknown_databases_credentials_and_configuration_are_protected() {
    let platform = FakePlatform::new();
    let cases = [
        ("cache.sqlite", EligibilityReason::Database),
        ("index.db", EligibilityReason::Database),
        ("thumbcache_256.db", EligibilityReason::Database),
        ("journal.DB-WAL", EligibilityReason::Database),
        ("id_rsa", EligibilityReason::Credential),
        ("cert.PFX", EligibilityReason::Credential),
        ("server.key", EligibilityReason::Credential),
        ("my-passwords.txt", EligibilityReason::Credential),
        ("settings.json", EligibilityReason::SensitiveConfig),
        ("app.config", EligibilityReason::SensitiveConfig),
    ];
    for (name, _) in cases {
        platform.file(&format!(r"{TEMP}\{name}"), 60, 1_000);
    }

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let items = entries(&manager, &summary, CategoryId::UserTemp);
    for (name, reason) in cases {
        let found = entry(&items, name);
        assert_eq!(found.eligibility, Eligibility::Protected, "{name}");
        assert_eq!(found.eligibility_reason, Some(reason), "{name}");
    }
    assert_eq!(
        report(&summary, CategoryId::UserTemp)
            .tally
            .reclaimable_bytes,
        0
    );
}

#[test]
fn the_thumbnail_exception_is_limited_to_its_folder_and_pattern() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{EXPLORER}\thumbcache_256.db"), 30, 5_000);
    platform.file(&format!(r"{EXPLORER}\THUMBCACHE_IDX.DB"), 30, 5_000);
    platform.file(&format!(r"{TEMP}\thumbcache_256.db"), 30, 5_000);

    let (manager, summary) = scan(
        platform,
        &[CategoryId::UserTemp, CategoryId::ThumbnailCache],
    );

    let thumbs = entries(&manager, &summary, CategoryId::ThumbnailCache);
    assert_eq!(thumbs.len(), 2);
    assert!(
        thumbs
            .iter()
            .all(|c| c.eligibility == Eligibility::Eligible && c.risk == RiskLevel::Low)
    );
    let temp = entries(&manager, &summary, CategoryId::UserTemp);
    assert_eq!(temp[0].eligibility, Eligibility::Protected);
    assert_eq!(
        report(&summary, CategoryId::ThumbnailCache)
            .tally
            .reclaimable_bytes,
        16_384
    );
}

#[test]
fn uppercase_and_multi_extension_names_are_classified_by_every_segment() {
    let platform = FakePlatform::new();
    for name in [
        "REPORT.TMP",
        "Trace.ETL",
        "archive.tar.gz",
        "disk.vhdx.tmp",
        "BACKUP.TMP.VHD",
        "notes.txt.bak",
        "noextension",
    ] {
        platform.file(&format!(r"{TEMP}\{name}"), 30, 100);
    }

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let items = entries(&manager, &summary, CategoryId::UserTemp);
    let eligibility = |name: &str| entry(&items, name).eligibility;
    assert_eq!(eligibility("REPORT.TMP"), Eligibility::Eligible);
    assert_eq!(eligibility("Trace.ETL"), Eligibility::Eligible);
    assert_eq!(eligibility("archive.tar.gz"), Eligibility::NeedsReview);
    assert_eq!(eligibility("notes.txt.bak"), Eligibility::NeedsReview);
    assert_eq!(eligibility("noextension"), Eligibility::NeedsReview);
    assert_eq!(eligibility("disk.vhdx.tmp"), Eligibility::Protected);
    assert_eq!(eligibility("BACKUP.TMP.VHD"), Eligibility::Protected);
}

#[test]
fn files_that_cannot_be_opened_are_listed_as_not_verifiable() {
    let platform = FakePlatform::new();
    platform.file(&format!(r"{TEMP}\locked.tmp"), 30, 10_000);
    platform.file(&format!(r"{TEMP}\ok.tmp"), 30, 10);
    platform.fault(|faults| {
        faults
            .deny
            .insert(format!(r"{TEMP}\locked.tmp").to_uppercase());
    });

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    let items = entries(&manager, &summary, CategoryId::UserTemp);
    let locked = entry(&items, "locked.tmp");
    assert_eq!(locked.eligibility, Eligibility::NotVerifiable);
    assert_eq!(
        locked.eligibility_reason,
        Some(EligibilityReason::Inaccessible)
    );
    assert_eq!(locked.reclaimable_bytes, None);
    let temp = report(&summary, CategoryId::UserTemp);
    assert_eq!(temp.tally.not_verifiable, 1);
    assert_eq!(temp.tally.reclaimable_bytes, 4_096);
    assert_eq!(temp.status, CategoryStatus::Partial);
    assert!(
        summary
            .incomplete_reasons
            .contains(&IncompleteReason::SkippedItems)
    );
}

#[test]
fn queries_search_filter_and_sort_the_whole_category_on_the_backend() {
    let platform = FakePlatform::new();
    for index in 0..150u64 {
        let name = if index % 25 == 0 {
            format!("Setup-{index:03}.exe")
        } else {
            format!("f{index:03}.tmp")
        };
        platform.file(
            &format!(r"{TEMP}\{name}"),
            10 + index as i64,
            (index + 1) * 100,
        );
    }
    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);
    let id = summary.session_id.as_str();

    // Search across all 150 entries, even with a page of 1.
    let search = CandidateQuery {
        search: "setup-".into(),
        ..all()
    };
    let page = manager
        .candidates(id, CategoryId::UserTemp, &search, 0, 1)
        .expect("page");
    assert_eq!(page.total, 6);
    assert_eq!(page.items[0].name, "Setup-125.exe");

    // Eligibility filter, paged from the end.
    let eligible = CandidateQuery {
        eligibility: Some(Eligibility::Eligible),
        ..all()
    };
    let last = manager
        .candidates(id, CategoryId::UserTemp, &eligible, 140, 100)
        .expect("page");
    assert_eq!(last.total, 144);
    assert_eq!(last.items.len(), 4);
    assert!(
        last.items
            .iter()
            .all(|c| c.eligibility == Eligibility::Eligible)
    );
    // An offset past the filtered total is rejected.
    assert_eq!(
        manager
            .candidates(id, CategoryId::UserTemp, &eligible, 145, 10)
            .unwrap_err(),
        ScanError::InvalidArgument
    );

    // Sorting by age and by risk.
    let oldest = CandidateQuery {
        sort: SortKey::Age,
        ..all()
    };
    let page = manager
        .candidates(id, CategoryId::UserTemp, &oldest, 0, 2)
        .expect("page");
    assert_eq!(page.items[0].age_days, Some(159));
    let risk = CandidateQuery {
        sort: SortKey::Risk,
        ..all()
    };
    let page = manager
        .candidates(id, CategoryId::UserTemp, &risk, 0, 6)
        .expect("page");
    assert!(page.items.iter().all(|c| c.risk == RiskLevel::High));
    let ascending = CandidateQuery {
        descending: false,
        ..all()
    };
    let page = manager
        .candidates(id, CategoryId::UserTemp, &ascending, 0, 1)
        .expect("page");
    assert_eq!(page.items[0].name, "Setup-000.exe");
}

#[test]
fn stream_device_and_trailing_dot_names_from_a_listing_are_never_used() {
    let platform = FakePlatform::new();
    for name in ["a.tmp:hidden", "CON.tmp", "lpt1.log", "trailing.tmp."] {
        platform.file(&format!(r"{TEMP}\{name}"), 30, 10);
    }
    platform.file(&format!(r"{TEMP}\ok.tmp"), 30, 10);

    let (manager, summary) = scan(platform, &[CategoryId::UserTemp]);

    assert_eq!(
        report(&summary, CategoryId::UserTemp).skipped.invalid_name,
        4
    );
    assert_eq!(names(&manager, &summary, CategoryId::UserTemp), ["ok.tmp"]);
}
