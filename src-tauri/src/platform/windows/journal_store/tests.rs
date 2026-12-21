//! Journal store tests. Every store is rooted at a fixture created by the
//! test (`Tree`), standing in for `%LOCALAPPDATA%`: nothing outside it is
//! read or written. Cross-process cases run a PowerShell child that only
//! opens files inside the fixture.

use std::fs;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use super::*;
use crate::cleanup::history::{self, RunStatus};
use crate::cleanup::journal::RecordedIdentity;
use crate::cleanup::{ExecutionMode, ExecutionState};
use crate::platform::windows::scan::tests::{Tree, create_junction};
use crate::scanner::FileIdentity;

fn id(n: u32) -> String {
    format!("plan-{n:032x}")
}

fn store(tree: &Tree) -> JournalStore {
    JournalStore::at(&tree.root, LIMITS)
}

fn folder_path(tree: &Tree) -> String {
    tree.path(r"com.woden.cleaner\cleanup-journal")
}

fn begin(plan_id: &str, files: u32) -> Record<'_> {
    Record::Begin {
        plan_id,
        scan_session_id: "scan-1",
        mode: ExecutionMode::FixtureDeletion,
        started_at: 1_000,
        files,
        estimated_logical_bytes: 10,
        estimated_allocated_bytes: 4096,
    }
}

fn intent(index: u32, candidate_id: &str) -> Record<'_> {
    Record::Intent {
        index,
        candidate_id,
        name: "thumbcache_256.db",
        identity: RecordedIdentity::of(&FileIdentity {
            volume_serial: 1,
            file_id: [3; 16],
        }),
    }
}

fn finish_empty(state: ExecutionState) -> Record<'static> {
    Record::Finish {
        state,
        finished_at: 2_000,
        deleted: 0,
        skipped: 0,
        failed: 0,
        deleted_logical_bytes: 0,
        deleted_allocated_bytes: 0,
        free_space_before: None,
        free_space_after: None,
    }
}

fn status_of(store: &JournalStore, plan_id: &str) -> RunStatus {
    let listing = store.listing();
    let run = listing
        .runs
        .iter()
        .find(|run| run.plan_id == plan_id)
        .expect("run listed");
    history::classify(run, false).status
}

/// Runs PowerShell holding `files` (path, access, share) until killed.
/// Returns once the child confirms every handle is open.
fn hold_in_child(tree: &Tree, files: &[(&str, &str, &str)]) -> Child {
    let marker = tree.path("child-ready");
    let opens: String = files
        .iter()
        .enumerate()
        .map(|(n, (path, access, share))| {
            format!("$h{n} = [IO.File]::Open('{path}', 'Open', '{access}', '{share}'); ")
        })
        .collect();
    let script = format!(
        "{opens}New-Item -ItemType File -Path '{marker}' | Out-Null; Start-Sleep -Seconds 60"
    );
    let child = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .spawn()
        .expect("starts PowerShell");
    let deadline = Instant::now() + Duration::from_secs(30);
    while fs::metadata(&marker).is_err() {
        assert!(Instant::now() < deadline, "child never opened its handles");
        std::thread::sleep(Duration::from_millis(100));
    }
    child
}

fn stop(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn reading_creates_nothing_and_an_empty_history_is_complete() {
    let tree = Tree::new("journal-empty");
    let listing = store(&tree).listing();
    assert!(listing.runs.is_empty() && listing.complete);
    assert!(listing.storage.recordable);
    assert!(fs::metadata(tree.path("com.woden.cleaner")).is_err());
}

#[test]
fn records_are_created_exclusively_inside_the_app_folder() {
    let tree = Tree::new("journal-create");
    let store = store(&tree);
    let plan = id(1);
    let mut writer = store.create(&plan).expect("creates");
    writer.write(&begin(&plan, 0)).expect("begin");
    writer
        .write(&finish_empty(ExecutionState::Completed))
        .expect("finish");
    drop(writer);
    let path = format!(r"{}\{plan}.jsonl", folder_path(&tree));
    assert!(fs::metadata(&path).is_ok());
    // A plan can never be recorded twice.
    assert!(matches!(
        store.create(&plan),
        Err(StoreError::Unavailable(_))
    ));
    let longer = format!("{plan}0");
    for bad in [r"..\escape", "plan-XYZ", "plan-1", "", longer.as_str()] {
        assert_eq!(
            store.create(bad).err(),
            Some(StoreError::InvalidId),
            "{bad}"
        );
    }
    assert_eq!(status_of(&store, &plan), RunStatus::Completed);
}

#[test]
fn a_planted_name_blocks_creation_without_being_followed() {
    let tree = Tree::new("journal-planted");
    let outside = Tree::new("journal-planted-outside");
    let store = store(&tree);
    store.lock().expect("creates the folder");
    let folder = folder_path(&tree);
    // A directory and a junction already using record names.
    fs::create_dir(format!(r"{folder}\{}.jsonl", id(1))).expect("plants a folder");
    create_junction(&format!(r"{folder}\{}.jsonl", id(2)), &outside.root);
    assert!(store.create(&id(1)).is_err());
    assert!(store.create(&id(2)).is_err());
    assert!(fs::read_dir(&outside.root).expect("lists").next().is_none());
}

#[test]
fn reparse_points_in_the_chain_are_refused() {
    for depth in ["com.woden.cleaner", r"com.woden.cleaner\cleanup-journal"] {
        let tree = Tree::new("journal-reparse");
        let outside = Tree::new("journal-reparse-outside");
        if depth.contains('\\') {
            fs::create_dir(tree.path("com.woden.cleaner")).expect("app folder");
        }
        create_junction(&tree.path(depth), &outside.root);
        let store = store(&tree);
        assert_eq!(
            store.create(&id(1)).err(),
            Some(StoreError::Unavailable(FsError::ReparsePoint)),
            "{depth}"
        );
        assert!(matches!(store.lock(), Err(StoreError::Unavailable(_))));
        let listing = store.listing();
        assert!(!listing.storage.recordable);
        assert_eq!(listing.storage.problem, Some(StorageProblem::Unavailable));
        // Nothing was written through the junction.
        assert!(fs::read_dir(&outside.root).expect("lists").next().is_none());
    }
}

#[test]
fn the_instance_lock_is_exclusive_within_and_across_processes() {
    let tree = Tree::new("journal-lock");
    let store = store(&tree);
    let held = store.lock().expect("first lock");
    assert_eq!(store.lock().err(), Some(StoreError::LockHeld));
    drop(held);
    drop(store.lock().expect("lock again"));

    let lock_path = format!(r"{}\cleanup.lock", folder_path(&tree));
    let child = hold_in_child(&tree, &[(&lock_path, "Read", "None")]);
    let result = store.lock().err();
    stop(child);
    assert_eq!(result, Some(StoreError::LockHeld));
    drop(store.lock().expect("released with the child"));
}

#[test]
fn the_lock_must_be_a_plain_empty_single_link_file() {
    let tree = Tree::new("journal-lock-shape");
    let store = store(&tree);
    drop(store.lock().expect("creates the folder"));
    let lock_path = format!(r"{}\cleanup.lock", folder_path(&tree));

    // A hard link to a file elsewhere is never held.
    fs::remove_file(&lock_path).expect("removes the test's own lock");
    let elsewhere = tree.file("elsewhere.txt", b"");
    fs::hard_link(&elsewhere, &lock_path).expect("hard link");
    assert!(matches!(store.lock(), Err(StoreError::Unavailable(_))));
    fs::remove_file(&lock_path).expect("removes the link");

    // Content in the lock file.
    fs::write(&lock_path, b"x").expect("writes");
    assert!(matches!(store.lock(), Err(StoreError::Unavailable(_))));
    fs::remove_file(&lock_path).expect("removes");

    // A junction with the lock's name.
    let outside = Tree::new("journal-lock-outside");
    create_junction(&lock_path, &outside.root);
    assert!(matches!(store.lock(), Err(StoreError::Unavailable(_))));
    assert_eq!(fs::read_to_string(&elsewhere).expect("reads"), "");
}

#[test]
fn persistence_failures_fail_closed() {
    let tree = Tree::new("journal-persist");
    let no_space = JournalStore::at(
        &tree.root,
        Limits {
            min_free_bytes: u64::MAX,
            ..LIMITS
        },
    );
    assert_eq!(
        no_space.create(&id(1)).err(),
        Some(StoreError::Exhausted(StorageProblem::LowDiskSpace))
    );
    assert!(!no_space.listing().storage.recordable);

    // The margin and the cap are checked before every record.
    let store = store(&tree);
    let plan = id(2);
    let mut writer = store.create(&plan).expect("creates");
    writer.write(&begin(&plan, 1)).expect("begin");
    writer.min_free = u64::MAX;
    assert!(writer.write(&intent(0, "a")).is_err());
    writer.min_free = LIMITS.min_free_bytes;
    writer.written = MAX_FILE_BYTES - 10;
    assert!(writer.write(&intent(0, "a")).is_err());
    drop(writer);
    // Only the begin record reached the disk: an interruption, not a run.
    assert_eq!(status_of(&store, &plan), RunStatus::Interrupted);
}

#[test]
fn limits_stop_the_listing_and_block_recording() {
    let tree = Tree::new("journal-limits");
    let small = Limits { runs: 2, ..LIMITS };
    let store = JournalStore::at(&tree.root, small);
    for n in 1..=2 {
        let plan = id(n);
        let mut writer = store.create(&plan).expect("creates");
        writer.write(&begin(&plan, 0)).expect("begin");
    }
    assert_eq!(
        store.create(&id(3)).err(),
        Some(StoreError::Exhausted(StorageProblem::TooManyRecords))
    );
    let listing = store.listing();
    assert!(!listing.storage.recordable);
    assert_eq!(listing.runs.len(), 2);

    let few_entries = JournalStore::at(
        &tree.root,
        Limits {
            entries: 1,
            ..LIMITS
        },
    );
    let listing = few_entries.listing();
    assert!(!listing.complete);
    assert!(!listing.storage.recordable);

    let few_bytes = JournalStore::at(
        &tree.root,
        Limits {
            total_bytes: 1,
            ..LIMITS
        },
    );
    let listing = few_bytes.listing();
    assert!(!listing.complete);
    assert_eq!(listing.storage.problem, Some(StorageProblem::StorageFull));
    assert!(listing.runs.is_empty(), "nothing read past the budget");
}

#[test]
fn records_read_back_with_the_status_precedence() {
    let tree = Tree::new("journal-statuses");
    let store = store(&tree);
    // Completed.
    let done = id(1);
    let mut writer = store.create(&done).expect("creates");
    writer.write(&begin(&done, 0)).expect("begin");
    writer
        .write(&finish_empty(ExecutionState::Completed))
        .expect("finish");
    drop(writer);
    // Died after an intent: uncertain, never a success or a failure.
    let torn = id(2);
    let mut writer = store.create(&torn).expect("creates");
    writer.write(&begin(&torn, 1)).expect("begin");
    writer.write(&intent(0, "a")).expect("intent");
    drop(writer);
    let folder = folder_path(&tree);
    // Garbage with a complete line: corrupt.
    fs::write(format!(r"{folder}\{}.jsonl", id(3)), b"{\"x\":1}\n").expect("writes");
    // A record with two names: corrupt, not trusted.
    let linked = id(4);
    let mut writer = store.create(&linked).expect("creates");
    writer.write(&begin(&linked, 0)).expect("begin");
    writer
        .write(&finish_empty(ExecutionState::Completed))
        .expect("finish");
    drop(writer);
    fs::hard_link(
        format!(r"{folder}\{linked}.jsonl"),
        tree.path("second-name.jsonl"),
    )
    .expect("hard link");
    // Names that are not records are ignored.
    fs::write(format!(r"{folder}\notes.txt"), b"ignored").expect("writes");

    let page = history::page(&store.listing(), 0);
    let status = |plan: &str| {
        page.runs
            .iter()
            .find(|run| run.plan_id == plan)
            .map(|run| run.status)
    };
    assert_eq!(page.total, 4);
    assert_eq!(status(&done), Some(RunStatus::Completed));
    assert_eq!(status(&torn), Some(RunStatus::Uncertain));
    assert_eq!(status(&id(3)), Some(RunStatus::Corrupt));
    assert_eq!(status(&linked), Some(RunStatus::Corrupt));
    let uncertain = &page
        .runs
        .iter()
        .find(|run| run.plan_id == torn)
        .expect("torn")
        .uncertain;
    assert_eq!(uncertain.len(), 1);
    assert_eq!(uncertain[0].name, "thumbcache_256.db");
    assert_eq!(page.attention, 3);
}

#[test]
fn an_active_record_of_another_instance_is_never_interrupted() {
    let tree = Tree::new("journal-active");
    let store = store(&tree);
    let plan = id(1);

    // In this process: a writer holding the record, with and without the lock.
    let mut writer = store.create(&plan).expect("creates");
    writer.write(&begin(&plan, 1)).expect("begin");
    writer.write(&intent(0, "a")).expect("intent");
    assert_eq!(status_of(&store, &plan), RunStatus::ActivityUnknown);
    let lock = store.lock().expect("lock");
    assert_eq!(status_of(&store, &plan), RunStatus::ActivityUnknown);
    drop(lock);
    drop(writer);
    assert_eq!(status_of(&store, &plan), RunStatus::Uncertain);

    // Another process holding the record for writing and the lock.
    let record = format!(r"{}\{plan}.jsonl", folder_path(&tree));
    let lock_path = format!(r"{}\cleanup.lock", folder_path(&tree));
    let child = hold_in_child(
        &tree,
        &[(&record, "ReadWrite", "Read"), (&lock_path, "Read", "None")],
    );
    let active = status_of(&store, &plan);
    // A direct request while it is held: refused, no marker (PN-04).
    let acknowledged = store.acknowledge(&plan);
    stop(child);
    assert_eq!(active, RunStatus::ActivityUnknown);
    assert_eq!(acknowledged, Err(StoreError::NotInspected));
    assert!(fs::symlink_metadata(ack_path(&tree, &plan)).is_err());
    assert_eq!(status_of(&store, &plan), RunStatus::Uncertain);
    // Once released and inspected, it can be acknowledged.
    store.acknowledge(&plan).expect("inspected record");
    let page = history::page(&store.listing(), 0);
    assert!(page.runs[0].acknowledged && page.runs[0].needs_attention);
    assert_eq!(page.attention, 0);
}

#[test]
fn acknowledgement_is_stored_apart_and_never_changes_the_record() {
    let tree = Tree::new("journal-ack");
    let store = store(&tree);
    let torn = id(1);
    let mut writer = store.create(&torn).expect("creates");
    writer.write(&begin(&torn, 1)).expect("begin");
    writer.write(&intent(0, "a")).expect("intent");
    drop(writer);
    let done = id(2);
    let mut writer = store.create(&done).expect("creates");
    writer.write(&begin(&done, 0)).expect("begin");
    writer
        .write(&finish_empty(ExecutionState::Completed))
        .expect("finish");
    drop(writer);

    let record = format!(r"{}\{torn}.jsonl", folder_path(&tree));
    let before = fs::read(&record).expect("reads");
    assert_eq!(history::page(&store.listing(), 0).attention, 1);

    store.acknowledge(&torn).expect("acknowledges");
    store.acknowledge(&torn).expect("repeating is harmless");
    assert_eq!(fs::read(&record).expect("reads"), before);
    let ack = format!(r"{}\acknowledged\{torn}.ack", folder_path(&tree));
    assert_eq!(fs::metadata(&ack).expect("ack file").len(), 0);

    let page = history::page(&store.listing(), 0);
    assert_eq!(page.attention, 0);
    let run = page
        .runs
        .iter()
        .find(|run| run.plan_id == torn)
        .expect("listed");
    // Still uncertain and still listed: acknowledging only hides the notice.
    assert_eq!(run.status, RunStatus::Uncertain);
    assert!(run.acknowledged && run.needs_attention);

    assert_eq!(store.acknowledge(&done).err(), Some(StoreError::UnknownRun));
    assert_eq!(
        store.acknowledge(&id(9)).err(),
        Some(StoreError::UnknownRun)
    );
    assert_eq!(
        store.acknowledge(r"..\cleanup.lock").err(),
        Some(StoreError::InvalidId)
    );
}

#[test]
fn concurrent_acknowledgements_both_succeed_after_the_same_preflight() {
    let tree = Tree::new("journal-ack-race");
    let store = store(&tree);
    let plan = id(501);
    drop(store.create(&plan).expect("record"));
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let acknowledge = || {
            store.acknowledge_before_create(&plan, || {
                barrier.wait();
            })
        };
        let first = scope.spawn(acknowledge);
        let second = scope.spawn(acknowledge);
        assert_eq!(first.join().expect("first thread"), Ok(()));
        assert_eq!(second.join().expect("second thread"), Ok(()));
    });
    assert!(store.listing().acknowledged.contains(&plan));
}

#[test]
fn invalid_existing_acknowledgements_remain_intact_and_visible() {
    for kind in ["nonempty", "hardlink", "junction"] {
        let tree = Tree::new(&format!("journal-ack-{kind}"));
        let store = store(&tree);
        let plan = id(502);
        drop(store.create(&plan).expect("record"));
        let folder = folder_path(&tree);
        let record = format!(r"{folder}\{plan}.jsonl");
        let original = fs::read(&record).expect("record bytes");
        let acks = format!(r"{folder}\acknowledged");
        fs::create_dir(&acks).expect("ack folder");
        let ack = format!(r"{acks}\{plan}.ack");
        let target = tree.path("marker-target");
        match kind {
            "nonempty" => fs::write(&ack, b"invalid").expect("nonempty marker"),
            "hardlink" => {
                fs::write(&target, b"").expect("empty target");
                fs::hard_link(&target, &ack).expect("linked marker");
            }
            _ => {
                fs::create_dir(&target).expect("junction target");
                create_junction(&ack, &target);
            }
        }
        assert!(!store.listing().acknowledged.contains(&plan));
        assert!(store.acknowledge(&plan).is_err());
        assert_eq!(fs::read(&record).expect("unchanged journal"), original);
        assert!(fs::symlink_metadata(&ack).is_ok());
        if kind == "nonempty" {
            assert_eq!(fs::read(&ack).expect("unchanged marker"), b"invalid");
        }
    }
}

#[test]
fn acknowledgement_substitution_after_enumeration_is_rejected() {
    let tree = Tree::new("journal-ack-substitution");
    let store = store(&tree);
    let plan = id(503);
    drop(store.create(&plan).expect("record"));
    store.acknowledge(&plan).expect("initial marker");
    let folder = store.open_folder(false).expect("journal folder");
    let (enumeration, path) =
        child_dir(folder.dir.handle(), &folder.path, ACK_FOLDER, false).expect("acks");
    let mut dir = DirHandle::new(enumeration);
    let mut listed = None;
    read_dir(&mut dir, &mut |entry| {
        listed = Some(entry);
        ControlFlow::Break(())
    })
    .expect("entry");
    let entry = listed.expect("listed marker");
    let name = entry.name.clone().expect("marker name");
    let ack = format!(r"{path}\{plan}.ack");
    fs::rename(&ack, format!(r"{path}\old-marker")).expect("retain original identity");
    fs::write(&ack, b"").expect("replacement");
    // Validated through the very handle that was enumerated.
    assert!(!valid_acknowledgement(
        dir.handle(),
        &path,
        &name,
        &entry.file_id
    ));
}

#[test]
fn unrelated_holders_do_not_attribute_a_corrupt_record_to_an_execution() {
    use crate::cleanup::history::RecordAvailability;
    let tree = Tree::new("journal-unrelated-holders");
    let store = store(&tree);
    let plan = id(101);
    drop(store.create(&plan).expect("record"));
    let record = format!(r"{}\{plan}.jsonl", folder_path(&tree));
    fs::write(&record, b"corrupt\n").expect("corrupt fixture");
    assert_eq!(status_of(&store, &plan), RunStatus::Corrupt);
    let lock = store.lock().expect("legitimate independent lock");
    let child = hold_in_child(&tree, &[(&record, "ReadWrite", "None")]);
    let page = history::page(&store.listing(), 0);
    assert_eq!(page.runs[0].status, RunStatus::ActivityUnknown);
    assert_eq!(page.runs[0].availability, RecordAvailability::Blocked);
    assert_eq!(page.runs[0].terminal, None);
    drop(lock);
    let page = history::page(&store.listing(), 0);
    assert_eq!(page.runs[0].status, RunStatus::ActivityUnknown);
    assert_eq!(page.runs[0].availability, RecordAvailability::Blocked);
    stop(child);
    let page = history::page(&store.listing(), 0);
    assert_eq!(page.runs[0].status, RunStatus::Corrupt);
    assert_eq!(page.runs[0].availability, RecordAvailability::Readable);
}

fn ack_path(tree: &Tree, plan_id: &str) -> String {
    format!(r"{}\acknowledged\{plan_id}.ack", folder_path(tree))
}

/// PN-04, the audit counterexample: acknowledging while the record is held
/// used to hide the uncertainty found once it was released.
#[test]
fn a_blocked_record_cannot_be_acknowledged_and_its_uncertainty_stays_visible() {
    let tree = Tree::new("journal-ack-blocked");
    let store = store(&tree);
    let plan = id(201);
    let mut writer = store.create(&plan).expect("creates");
    writer.write(&begin(&plan, 1)).expect("begin");
    writer.write(&intent(0, "a")).expect("intent");
    assert_eq!(status_of(&store, &plan), RunStatus::ActivityUnknown);
    let refused = store.acknowledge(&plan);
    assert_eq!(refused, Err(StoreError::NotInspected));
    assert!(fs::symlink_metadata(ack_path(&tree, &plan)).is_err());
    drop(writer);
    let page = history::page(&store.listing(), 0);
    assert_eq!(page.runs[0].status, RunStatus::Uncertain);
    assert!(!page.runs[0].acknowledged);
    // Inicio keeps pointing at it.
    assert_eq!(page.attention, 1);
}

/// Shown as acknowledgeable, then held before the request arrives: the
/// request lists again and refuses. And the reverse: blocked when shown,
/// released before the request.
#[test]
fn availability_is_checked_again_when_the_acknowledgement_arrives() {
    let tree = Tree::new("journal-ack-revalidate");
    let store = store(&tree);
    let plan = id(202);
    let mut writer = store.create(&plan).expect("creates");
    writer.write(&begin(&plan, 1)).expect("begin");
    writer.write(&intent(0, "a")).expect("intent");
    drop(writer);
    let shown = history::page(&store.listing(), 0);
    assert!(shown.runs[0].acknowledgeable);

    let record = format!(r"{}\{plan}.jsonl", folder_path(&tree));
    let original = fs::read(&record).expect("record bytes");
    let child = hold_in_child(&tree, &[(&record, "ReadWrite", "Read")]);
    let refused = store.acknowledge(&plan);
    let blocked = history::page(&store.listing(), 0);
    stop(child);
    assert_eq!(refused, Err(StoreError::NotInspected));
    assert!(!blocked.runs[0].acknowledgeable);
    assert_eq!(
        blocked.runs[0].availability,
        history::RecordAvailability::Blocked
    );
    assert!(fs::symlink_metadata(ack_path(&tree, &plan)).is_err());
    let page = history::page(&store.listing(), 0);
    assert_eq!(page.runs[0].status, RunStatus::Uncertain);
    assert_eq!(page.attention, 1);

    // Blocked when shown is no reason to refuse once it is readable again.
    store.acknowledge(&plan).expect("readable now");
    assert_eq!(fs::read(&record).expect("unchanged journal"), original);
    assert_eq!(history::page(&store.listing(), 0).attention, 0);
}

/// Records opened but deliberately not read are never "readable" and never
/// acknowledgeable: their content was not inspected.
#[test]
fn records_not_read_are_not_inspected_and_cannot_be_acknowledged() {
    use crate::cleanup::history::RecordAvailability;
    let tree = Tree::new("journal-not-inspected");
    let store = store(&tree);
    let folder = folder_path(&tree);
    let linked = id(203);
    let mut writer = store.create(&linked).expect("creates");
    writer.write(&begin(&linked, 0)).expect("begin");
    drop(writer);
    fs::hard_link(
        format!(r"{folder}\{linked}.jsonl"),
        tree.path("second-name.jsonl"),
    )
    .expect("hard link");
    let large = id(204);
    let large_path = format!(r"{folder}\{large}.jsonl");
    fs::write(&large_path, vec![b'x'; (MAX_FILE_BYTES + 1) as usize]).expect("oversized");

    let page = history::page(&store.listing(), 0);
    for plan in [&linked, &large] {
        let run = page
            .runs
            .iter()
            .find(|run| &run.plan_id == plan)
            .expect("listed");
        assert_eq!(run.availability, RecordAvailability::NotInspected, "{plan}");
        assert_eq!(run.status, RunStatus::Corrupt, "{plan}");
        assert!(run.needs_attention && !run.acknowledgeable, "{plan}");
        assert_eq!(store.acknowledge(plan), Err(StoreError::NotInspected));
        assert!(fs::symlink_metadata(ack_path(&tree, plan)).is_err());
    }
    assert_eq!(page.attention, 2);
    assert_eq!(
        fs::metadata(&large_path).expect("kept").len(),
        MAX_FILE_BYTES + 1
    );
}

#[test]
fn availability_and_acknowledgement_follow_what_was_read() {
    use crate::cleanup::history::{Acknowledgement, Activity, RecordAvailability, StoredRun};
    let plan = id(205);
    let stored = |activity, content| StoredRun {
        plan_id: plan.clone(),
        activity,
        content,
    };
    let cases = [
        (
            stored(Activity::Unknown, Err(JournalProblem::Unreadable)),
            RecordAvailability::Blocked,
            Acknowledgement::NotInspected,
        ),
        (
            stored(Activity::Idle, Err(JournalProblem::Unreadable)),
            RecordAvailability::Unavailable,
            Acknowledgement::NotInspected,
        ),
        (
            stored(Activity::Idle, Err(JournalProblem::Linked)),
            RecordAvailability::NotInspected,
            Acknowledgement::NotInspected,
        ),
        (
            stored(Activity::Idle, Err(JournalProblem::TooLarge)),
            RecordAvailability::NotInspected,
            Acknowledgement::NotInspected,
        ),
        (
            stored(Activity::Idle, Ok(b"bad\n".to_vec())),
            RecordAvailability::Readable,
            Acknowledgement::Allowed,
        ),
    ];
    for (run, availability, acknowledgement) in cases {
        let listing = Listing {
            runs: vec![run.clone()],
            acknowledged: HashSet::new(),
            acknowledgements: AcknowledgementsState::Complete,
            complete: true,
            storage: StorageState {
                recordable: true,
                problem: None,
            },
        };
        assert_eq!(history::classify(&run, false).availability, availability);
        assert_eq!(
            history::can_acknowledge(&listing, &plan),
            acknowledgement,
            "{availability:?}"
        );
    }
    let empty = Listing {
        runs: Vec::new(),
        acknowledged: HashSet::new(),
        acknowledgements: AcknowledgementsState::Complete,
        complete: true,
        storage: StorageState {
            recordable: true,
            problem: None,
        },
    };
    assert_eq!(
        history::can_acknowledge(&empty, &plan),
        Acknowledgement::NotNeeded
    );
}

#[test]
fn known_record_evidence_survives_unknown_activity() {
    use crate::cleanup::history::{Activity, StoredRun};
    let plan = id(102);
    let corrupt = StoredRun {
        plan_id: plan.clone(),
        activity: Activity::Unknown,
        content: Ok(b"bad\n".to_vec()),
    };
    assert_eq!(
        history::classify(&corrupt, false).status,
        RunStatus::Corrupt
    );
    let tree = Tree::new("journal-known-uncertainty");
    let store = store(&tree);
    let mut writer = store.create(&plan).expect("record");
    writer.write(&begin(&plan, 1)).expect("begin");
    writer.write(&intent(0, "a")).expect("intent");
    drop(writer);
    let mut listing = store.listing();
    listing.runs[0].activity = Activity::Unknown;
    let summary = history::classify(&listing.runs[0], false);
    assert_eq!(summary.status, RunStatus::Uncertain);
    assert_eq!(summary.availability, history::RecordAvailability::Readable);
    assert_eq!(summary.uncertain.len(), 1);
    assert!(summary.problem.is_some());
}

/// F-02: only a missing `acknowledged` folder means "no acknowledgements".
/// Anything else is `Unavailable`: runs stay visible as not reviewed and no
/// new marker is accepted. Record storage is unaffected (F-06).
#[test]
fn acknowledgement_folder_problems_are_never_an_empty_complete_set() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    for kind in ["absent", "junction", "file", "held"] {
        let tree = Tree::new(&format!("journal-acks-{kind}"));
        let store = store(&tree);
        let reviewed = id(601);
        let other = id(602);
        drop(store.create(&reviewed).expect("record"));
        drop(store.create(&other).expect("record"));
        let acks = format!(r"{}\acknowledged", folder_path(&tree));
        let mut _held = None;
        match kind {
            "absent" => {}
            "junction" => {
                // Elsewhere, a marker that would look valid.
                let outside = tree.path("outside-acks");
                fs::create_dir(&outside).expect("outside");
                fs::write(format!(r"{outside}\{reviewed}.ack"), b"").expect("marker");
                create_junction(&acks, &outside);
            }
            "file" => fs::write(&acks, b"").expect("a file in its place"),
            _ => {
                store.acknowledge(&reviewed).expect("reviewed first");
                _held = Some(
                    fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0)
                        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                        .open(&acks)
                        .expect("holds the folder without sharing"),
                );
            }
        }
        let listing = store.listing();
        let expected = if kind == "absent" {
            AcknowledgementsState::Complete
        } else {
            AcknowledgementsState::Unavailable
        };
        assert_eq!(listing.acknowledgements, expected, "{kind}");
        assert!(listing.acknowledged.is_empty(), "{kind}");
        // Both empty records need attention and neither counts as reviewed.
        let page = history::page(&listing, 0);
        assert_eq!(page.attention, 2, "{kind}");
        assert_eq!(page.acknowledgements, expected, "{kind}");
        assert!(listing.storage.recordable && listing.storage.problem.is_none());
        let result = store.acknowledge(&other);
        if kind == "absent" {
            result.expect("acknowledges");
        } else {
            assert!(matches!(result, Err(StoreError::Unavailable(_))), "{kind}");
        }
    }
}

/// F-06: the acknowledgement limit never shows up as a record-storage
/// problem, and `recordable == problem.is_none()` holds.
#[test]
fn the_acknowledgement_limit_is_reported_apart_from_record_storage() {
    let tree = Tree::new("journal-acks-limit");
    let store = JournalStore::at(
        &tree.root,
        Limits {
            acknowledgements: 1,
            ..LIMITS
        },
    );
    let first = id(701);
    let second = id(702);
    drop(store.create(&first).expect("record"));
    drop(store.create(&second).expect("record"));
    store.acknowledge(&first).expect("first fits");
    assert_eq!(
        store.listing().acknowledgements,
        AcknowledgementsState::Complete
    );
    assert_eq!(
        store.acknowledge(&second),
        Err(StoreError::AcknowledgementsFull)
    );
    // A marker beyond the limit (written by someone else) is not read.
    fs::write(
        format!(r"{}\acknowledged\{second}.ack", folder_path(&tree)),
        b"",
    )
    .expect("extra marker");
    let listing = store.listing();
    assert_eq!(
        listing.acknowledgements,
        AcknowledgementsState::LimitReached
    );
    assert_eq!(listing.acknowledged.len(), 1);
    for storage in [listing.storage, history::page(&listing, 0).storage] {
        assert!(storage.recordable);
        assert_eq!(storage.problem, None);
    }
    assert!(store.create(&id(703)).is_ok(), "records are unaffected");
}
