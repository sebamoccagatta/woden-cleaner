//! Real file-system tests. Every fixture lives in a fresh directory created by
//! the test itself under the system temporary folder and removed afterwards;
//! no user data is read or touched. Junctions are created with
//! `FSCTL_SET_REPARSE_POINT`, which needs no administrator rights. Symbolic
//! links need Developer Mode or elevation: without them that test reports
//! itself as skipped instead of elevating.

use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::GENERIC_WRITE;
use windows_sys::Win32::Storage::FileSystem as fs_sys;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;

use super::*;
use crate::safety::join;
use crate::scanner::{CandidateQuery, CategoryId, Eligibility, Limits, ScanManager};

const MOUNT_POINT_TAG: u32 = 0xA000_0003;
const SYMLINK_TAG: u32 = 0xA000_000C;
const DAY: i64 = 864_000_000_000;

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary directory owned by one test, addressed by its canonical path.
struct Tree {
    root: String,
}

impl Tree {
    fn new(label: &str) -> Self {
        let unique = format!(
            "woden-scan-test-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let raw = std::env::temp_dir().join(unique);
        fs::create_dir_all(&raw).expect("creates the fixture root");
        let raw = raw
            .to_str()
            .expect("utf-8 temp path")
            .trim_end_matches('\\')
            .to_owned();
        let root = open_root(&raw).expect("fixture root opens").canonical;
        Self { root }
    }

    fn path(&self, relative: &str) -> String {
        relative
            .split('\\')
            .filter(|part| !part.is_empty())
            .fold(self.root.clone(), |acc, part| join(&acc, part))
    }

    fn file(&self, relative: &str, bytes: &[u8]) -> String {
        let path = self.path(relative);
        if let Some((parent, _)) = path.rsplit_once('\\') {
            fs::create_dir_all(parent).expect("creates parents");
        }
        fs::write(&path, bytes).expect("writes fixture");
        path
    }

    fn dir(&self, relative: &str) -> String {
        let path = self.path(relative);
        fs::create_dir_all(&path).expect("creates dir");
        path
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        // `remove_dir_all` removes junctions without following them.
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Turns the empty directory `link` into a junction to `target` (test only).
fn create_junction(link: &str, target: &str) {
    fs::create_dir(link).expect("creates the junction directory");
    let wide = to_wide(link);
    // SAFETY: `wide` is NUL-terminated; the handle is opened with write access only
    // on the test's own empty directory to attach the reparse data.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_WRITE,
            0,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(handle, INVALID_HANDLE_VALUE, "opens the junction directory");
    let handle = Handle(handle);

    let substitute: Vec<u16> = format!(r"\??\{target}").encode_utf16().collect();
    let print: Vec<u16> = target.encode_utf16().collect();
    let (sub_bytes, print_bytes) = (substitute.len() * 2, print.len() * 2);
    let data_len = 8 + sub_bytes + 2 + print_bytes + 2;
    let mut buffer = Vec::with_capacity(8 + data_len);
    buffer.extend(MOUNT_POINT_TAG.to_le_bytes());
    buffer.extend((data_len as u16).to_le_bytes());
    buffer.extend(0u16.to_le_bytes());
    buffer.extend(0u16.to_le_bytes());
    buffer.extend((sub_bytes as u16).to_le_bytes());
    buffer.extend(((sub_bytes + 2) as u16).to_le_bytes());
    buffer.extend((print_bytes as u16).to_le_bytes());
    for unit in substitute.into_iter().chain([0]).chain(print).chain([0]) {
        buffer.extend(unit.to_le_bytes());
    }
    let mut returned = 0u32;
    // SAFETY: `handle` is valid; the input is a complete mount-point reparse buffer of
    // the stated length; no output buffer is used; `returned` is a valid out-pointer.
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_SET_REPARSE_POINT,
            buffer.as_ptr().cast::<c_void>(),
            buffer.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0, "sets the junction reparse point");
}

fn list(dir: &mut DirHandle) -> Vec<DirEntry> {
    let mut entries = Vec::new();
    read_dir(dir, &mut |entry| {
        entries.push(entry);
        ControlFlow::Continue(())
    })
    .expect("lists");
    entries
}

fn entry<'a>(entries: &'a [DirEntry], name: &str) -> &'a DirEntry {
    entries
        .iter()
        .find(|entry| entry.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("entry {name}"))
}

fn identity_of(volume: u64, entry: &DirEntry) -> FileIdentity {
    FileIdentity {
        volume_serial: volume,
        file_id: entry.file_id,
    }
}

fn open_listed(tree: &Tree, relative: &str) -> (OpenedRoot<DirHandle>, Vec<DirEntry>) {
    let mut opened = open_root(&tree.path(relative)).expect("opens");
    let entries = list(&mut opened.dir);
    (opened, entries)
}

#[test]
fn attribute_constants_match_the_official_values() {
    assert_eq!(attr::READONLY, fs_sys::FILE_ATTRIBUTE_READONLY);
    assert_eq!(attr::SYSTEM, fs_sys::FILE_ATTRIBUTE_SYSTEM);
    assert_eq!(attr::DIRECTORY, fs_sys::FILE_ATTRIBUTE_DIRECTORY);
    assert_eq!(attr::DEVICE, fs_sys::FILE_ATTRIBUTE_DEVICE);
    assert_eq!(attr::SPARSE_FILE, fs_sys::FILE_ATTRIBUTE_SPARSE_FILE);
    assert_eq!(attr::REPARSE_POINT, fs_sys::FILE_ATTRIBUTE_REPARSE_POINT);
    assert_eq!(attr::COMPRESSED, fs_sys::FILE_ATTRIBUTE_COMPRESSED);
    assert_eq!(attr::OFFLINE, fs_sys::FILE_ATTRIBUTE_OFFLINE);
    assert_eq!(attr::RECALL_ON_OPEN, fs_sys::FILE_ATTRIBUTE_RECALL_ON_OPEN);
    assert_eq!(attr::PINNED, fs_sys::FILE_ATTRIBUTE_PINNED);
    assert_eq!(attr::UNPINNED, fs_sys::FILE_ATTRIBUTE_UNPINNED);
    assert_eq!(
        attr::RECALL_ON_DATA_ACCESS,
        fs_sys::FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
    );
}

#[test]
fn lists_entries_with_native_identity_and_sizes() {
    let tree = Tree::new("list");
    let file = tree.file("a.tmp", b"hello");
    tree.dir("sub");

    let (opened, entries) = open_listed(&tree, "");
    assert_eq!(entries.len(), 2, "no . or .. entries");
    let a = entry(&entries, "a.tmp");
    assert_eq!(a.logical_size, Some(5));
    assert_eq!(a.attributes & attr::DIRECTORY, 0);
    assert_eq!(a.reparse_tag, 0);
    assert!(a.times.written > 0 && a.times.created > 0 && a.times.changed > 0);
    assert_ne!(entry(&entries, "sub").attributes & attr::DIRECTORY, 0);

    let details =
        inspect_file(&file, identity_of(opened.identity.volume_serial, a)).expect("inspects");
    assert_eq!(details.logical_size, Some(5));
    assert_eq!(details.links, 1);
    assert!(!details.delete_pending);
    assert!(details.allocated_size.is_some());
    assert_eq!(details.times.written, a.times.written);
}

#[test]
fn identity_mismatches_and_vanished_files_are_detected() {
    let tree = Tree::new("identity");
    let file = tree.file("a.tmp", b"x");
    let (opened, entries) = open_listed(&tree, "");
    let expected = identity_of(opened.identity.volume_serial, entry(&entries, "a.tmp"));

    let mut wrong = expected;
    wrong.file_id[15] ^= 0xFF;
    assert_eq!(
        inspect_file(&file, wrong).unwrap_err(),
        FsError::IdentityMismatch
    );
    let mut other_volume = expected;
    other_volume.volume_serial ^= 1;
    assert_eq!(
        inspect_file(&file, other_volume).unwrap_err(),
        FsError::IdentityMismatch
    );

    fs::remove_file(&file).expect("removes fixture");
    assert_eq!(
        inspect_file(&file, expected).unwrap_err(),
        FsError::NotFound
    );
}

#[test]
fn a_directory_replaced_after_listing_is_rejected() {
    let tree = Tree::new("replaced");
    let sub = tree.dir("sub");
    let (opened, entries) = open_listed(&tree, "");
    let expected = identity_of(opened.identity.volume_serial, entry(&entries, "sub"));
    assert!(WindowsScanPlatform.open_dir(&sub, expected).is_ok());

    fs::remove_dir(&sub).expect("removes");
    fs::create_dir(&sub).expect("recreates");
    assert_eq!(
        WindowsScanPlatform.open_dir(&sub, expected).err(),
        Some(FsError::IdentityMismatch)
    );
}

#[test]
fn junctions_are_reported_and_never_followed() {
    let tree = Tree::new("junction");
    let outside = Tree::new("outside");
    outside.file("secret.tmp", b"do not touch");
    let link = tree.path("j");
    create_junction(&link, &outside.root);

    let (opened, entries) = open_listed(&tree, "");
    let junction = entry(&entries, "j");
    assert_ne!(junction.attributes & attr::REPARSE_POINT, 0);
    assert_eq!(junction.reparse_tag, MOUNT_POINT_TAG);

    let identity = identity_of(opened.identity.volume_serial, junction);
    assert_eq!(
        WindowsScanPlatform.open_dir(&link, identity).err(),
        Some(FsError::ReparsePoint)
    );
    assert_eq!(open_root(&link).err(), Some(FsError::ReparsePoint));
    assert_eq!(
        open_root(&join(&link, "inner")).err(),
        Some(FsError::ReparsePoint)
    );
    assert!(fs::read(outside.path("secret.tmp")).is_ok_and(|bytes| bytes == b"do not touch"));
}

#[test]
fn a_junction_swapped_into_an_intermediate_component_is_detected() {
    let tree = Tree::new("intermediate");
    tree.file(r"a\b\x.tmp", b"x");
    let (opened, entries) = open_listed(&tree, "a");
    let volume = opened.identity.volume_serial;
    let b_identity = identity_of(volume, entry(&entries, "b"));
    drop(opened);
    let path = tree.path(r"a\b");
    assert!(WindowsScanPlatform.open_dir(&path, b_identity).is_ok());

    // Same object reached through a junction: identity matches, path does not.
    fs::rename(tree.path("a"), tree.path("a_real")).expect("renames");
    create_junction(&tree.path("a"), &tree.path("a_real"));
    assert_eq!(
        WindowsScanPlatform.open_dir(&path, b_identity).err(),
        Some(FsError::PathMismatch)
    );

    // A different object reached through a junction: identity does not match.
    let decoy = Tree::new("decoy");
    decoy.file(r"b\x.tmp", b"x");
    fs::remove_dir(tree.path("a")).expect("removes the first junction");
    create_junction(&tree.path("a"), &decoy.root);
    assert_eq!(
        WindowsScanPlatform.open_dir(&path, b_identity).err(),
        Some(FsError::IdentityMismatch)
    );
}

/// N-01: the window between validating a root's ancestors and opening the root
/// itself. The hook runs exactly inside it and tries the substitution.
#[test]
fn an_ancestor_cannot_be_swapped_for_a_junction_while_the_root_opens() {
    let tree = Tree::new("root-swap");
    tree.file(r"a\b\root\inside.tmp", b"inside");
    let decoy = Tree::new("root-swap-decoy");
    decoy.file(r"b\root\outside.tmp", b"outside");
    let root = tree.path(r"a\b\root");
    let (ancestor, moved) = (tree.path("a"), tree.path("a_moved"));

    let mut attempt = None;
    let mut opened = open_root_with(&root, || {
        attempt = Some(fs::rename(&ancestor, &moved).map(|()| {
            create_junction(&ancestor, &decoy.root);
        }));
    })
    .expect("the authorized root opens");
    let attempt = attempt.expect("the hook ran inside the window");
    assert!(
        attempt.is_err(),
        "a held ancestor must not be renamable during the open"
    );
    assert!(same_path(&opened.canonical, &root));
    let names: Vec<_> = list(&mut opened.dir)
        .into_iter()
        .filter_map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["inside.tmp"]);
    drop(opened);

    // Control: the chain is released when the open returns, so the same
    // substitution now succeeds, and the substituted path is refused.
    fs::rename(&ancestor, &moved).expect("nothing is held after the open");
    create_junction(&ancestor, &decoy.root);
    assert_eq!(open_root(&root).err(), Some(FsError::ReparsePoint));
    assert!(fs::read(decoy.path(r"b\root\outside.tmp")).is_ok_and(|b| b == b"outside"));
}

/// N-01: the root itself is not held before it is opened; replacing it with a
/// junction inside the window is caught when it is opened.
#[test]
fn a_root_replaced_by_a_junction_inside_the_window_is_refused() {
    let tree = Tree::new("root-final-swap");
    tree.file(r"a\root\inside.tmp", b"inside");
    let decoy = Tree::new("root-final-decoy");
    decoy.file("outside.tmp", b"outside");
    let root = tree.path(r"a\root");

    let result = open_root_with(&root, || {
        fs::rename(&root, tree.path(r"a\root_moved")).expect("the root itself is not held");
        create_junction(&root, &decoy.root);
    });
    assert_eq!(result.err(), Some(FsError::ReparsePoint));
}

/// N-01: 8.3 aliases in the requested path resolve to the long canonical root,
/// bound component by component. Skipped when the volume has no short names.
#[test]
fn short_name_aliases_resolve_to_the_long_canonical_root() {
    let tree = Tree::new("short-names");
    let long = tree.dir(r"A Rather Long Directory Name\Another Long Child Name");
    let wide = to_wide(&long);
    let mut buffer = vec![0u16; 1024];
    // SAFETY: `wide` is NUL-terminated; `buffer` is writable for its stated length.
    let written = unsafe {
        fs_sys::GetShortPathNameW(wide.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32)
    } as usize;
    assert!(written > 0 && written < buffer.len(), "short path resolves");
    let short = String::from_utf16(&buffer[..written]).expect("utf-16");
    if same_path(&short, &long) {
        eprintln!("skipped: 8.3 names are disabled on this volume");
        return;
    }
    let opened = open_root(&short).expect("the alias opens");
    assert!(same_path(&opened.canonical, &long));
}

/// N-02: the attributes returned by `open_dir` come from the opened handle,
/// not from the parent's listing.
#[test]
fn open_dir_reports_the_attributes_of_the_opened_handle() {
    let tree = Tree::new("attributes-on-open");
    let sub = tree.dir("sub");
    let (opened, entries) = open_listed(&tree, "");
    let listed = entry(&entries, "sub");
    assert_eq!(listed.attributes & attr::SYSTEM, 0);
    let expected = identity_of(opened.identity.volume_serial, listed);

    let wide = to_wide(&sub);
    // SAFETY: `wide` is NUL-terminated; only the test's own directory is changed.
    let set = unsafe {
        fs_sys::SetFileAttributesW(
            wide.as_ptr(),
            fs_sys::FILE_ATTRIBUTE_DIRECTORY | fs_sys::FILE_ATTRIBUTE_SYSTEM,
        )
    };
    assert_ne!(set, 0, "marks the fixture directory as system");
    let reopened = WindowsScanPlatform
        .open_dir(&sub, expected)
        .expect("same object");
    assert_ne!(reopened.attributes & attr::SYSTEM, 0);
    drop(reopened);
    // SAFETY: as above; restores the fixture so it can be removed.
    unsafe { fs_sys::SetFileAttributesW(wide.as_ptr(), fs_sys::FILE_ATTRIBUTE_NORMAL) };
}

#[test]
fn hard_links_share_one_identity() {
    let tree = Tree::new("hardlink");
    let original = tree.file("a.tmp", b"data");
    let link = tree.path("b.tmp");
    fs::hard_link(&original, &link).expect("hard link (no privileges needed)");

    let (opened, entries) = open_listed(&tree, "");
    let volume = opened.identity.volume_serial;
    let a = inspect_file(&original, identity_of(volume, entry(&entries, "a.tmp"))).expect("a");
    let b = inspect_file(&link, identity_of(volume, entry(&entries, "b.tmp"))).expect("b");
    assert_eq!(a.identity, b.identity);
    assert_eq!((a.links, b.links), (2, 2));
}

#[test]
fn symbolic_links_are_reparse_points_when_they_can_be_created() {
    let tree = Tree::new("symlink");
    let target = tree.file("target.tmp", b"x");
    let link = tree.path("link.tmp");
    if let Err(error) = std::os::windows::fs::symlink_file(&target, &link) {
        eprintln!("SKIPPED symbolic link test: needs Developer Mode or elevation ({error})");
        return;
    }
    let (opened, entries) = open_listed(&tree, "");
    let symlink = entry(&entries, "link.tmp");
    assert_eq!(symlink.reparse_tag, SYMLINK_TAG);
    let identity = identity_of(opened.identity.volume_serial, symlink);
    assert_eq!(
        inspect_file(&link, identity).unwrap_err(),
        FsError::ReparsePoint
    );
}

#[test]
fn reading_metadata_changes_nothing() {
    let tree = Tree::new("readonly");
    let file = tree.file("a.tmp", b"original content");
    let before = fs::metadata(&file).expect("metadata");

    let (opened, entries) = open_listed(&tree, "");
    let identity = identity_of(opened.identity.volume_serial, entry(&entries, "a.tmp"));
    for _ in 0..3 {
        inspect_file(&file, identity).expect("inspects");
    }
    drop(opened);

    let after = fs::metadata(&file).expect("metadata");
    assert_eq!(before.len(), after.len());
    assert_eq!(before.modified().ok(), after.modified().ok());
    assert_eq!(fs::read(&file).expect("reads"), b"original content");
    // No handle is left open: the test can still remove its own file.
    fs::remove_file(&file).expect("not locked by the scan");
}

#[test]
fn roots_must_be_local_and_well_formed() {
    assert_eq!(
        open_root(r"\\localhost\c$\Windows").err(),
        Some(FsError::PathMismatch)
    );
    assert_eq!(
        open_root(r"C:\Windows\..\Windows").err(),
        Some(FsError::PathMismatch)
    );
    let tree = Tree::new("missing");
    assert_eq!(open_root(&tree.path("nope")).err(), Some(FsError::NotFound));
    let file = tree.file("f.tmp", b"x");
    assert_eq!(open_root(&file).err(), Some(FsError::NotADirectory));
}

/// The real adapter with its bases pointed at a fixture tree and the clock
/// moved 30 days ahead, so freshly written fixtures count as old.
struct TreePlatform {
    local: String,
}

impl ScanPlatform for TreePlatform {
    type Dir = DirHandle;

    fn resolve_base(&self, base: KnownBase) -> Option<String> {
        (base == KnownBase::LocalAppData).then(|| self.local.clone())
    }
    fn protected_roots(&self) -> ProtectedRoots {
        ProtectedRoots::default()
    }
    fn now(&self) -> i64 {
        now_filetime() + 30 * DAY
    }
    fn open_root(&self, path: &str) -> Result<OpenedRoot<DirHandle>, FsError> {
        WindowsScanPlatform.open_root(path)
    }
    fn open_dir(
        &self,
        path: &str,
        expected: FileIdentity,
    ) -> Result<OpenedDir<DirHandle>, FsError> {
        WindowsScanPlatform.open_dir(path, expected)
    }
    fn read_dir(
        &self,
        dir: &mut DirHandle,
        sink: &mut dyn FnMut(DirEntry) -> ControlFlow<()>,
    ) -> Result<(), FsError> {
        WindowsScanPlatform.read_dir(dir, sink)
    }
    fn inspect_file(&self, path: &str, expected: FileIdentity) -> Result<FileDetails, FsError> {
        WindowsScanPlatform.inspect_file(path, expected)
    }
}

#[test]
fn scans_a_real_tree_end_to_end_without_modifying_it() {
    let tree = Tree::new("e2e");
    let outside = Tree::new("e2e-outside");
    outside.file("secret.tmp", b"outside");
    let a = tree.file(r"Local\Temp\a.tmp", &[1; 10_000]);
    tree.file(r"Local\Temp\sub\b.log", b"log");
    // Protected by type even though old and inside Temp: never opened.
    tree.file(r"Local\Temp\swap.VHDX", &[0; 4_096]);
    tree.file(r"Local\Temp\sub\helper.dll.tmp", b"MZ");
    fs::hard_link(&a, tree.path(r"Local\Temp\sub\a-link.tmp")).expect("hard link");
    create_junction(&tree.path(r"Local\Temp\j"), &outside.root);
    tree.file(r"Local\Microsoft\Windows\Explorer\thumbcache_256.db", b"db");
    tree.file(r"Local\Microsoft\Windows\Explorer\iconcache_256.db", b"db");
    let before = fs::metadata(&a).expect("metadata");

    let manager = ScanManager::new(
        TreePlatform {
            local: tree.path("Local"),
        },
        Limits::default(),
    );
    let status = manager
        .start(vec![CategoryId::UserTemp, CategoryId::ThumbnailCache])
        .expect("starts");
    let session = status.session_id.expect("id");
    let deadline = Instant::now() + Duration::from_secs(30);
    while manager.status().state.is_active() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let summary = manager.summary(&session).expect("summary");
    let json = serde_json::to_value(&summary).expect("serializes");
    assert_eq!(json["state"], "completed", "{json}");

    let temp = &json["categories"][0];
    assert_eq!(temp["candidates"], 2, "{temp}");
    assert_eq!(temp["needsReview"], 1);
    assert_eq!(temp["protected"], 2);
    assert_eq!(temp["eligible"], 1);
    assert_eq!(temp["skipped"]["duplicate"], 1);
    assert_eq!(temp["skipped"]["reparsePoint"], 1);
    assert_eq!(json["categories"][1]["candidates"], 1);
    assert_eq!(json["categories"][1]["skipped"]["notAllowlisted"], 1);

    let page = manager
        .candidates(
            &session,
            CategoryId::UserTemp,
            &CandidateQuery::default(),
            0,
            10,
        )
        .expect("page");
    assert_eq!(page.total, 4);
    let disk = page
        .items
        .iter()
        .find(|c| c.name == "swap.VHDX")
        .expect("virtual disk listed");
    assert_eq!(disk.eligibility, Eligibility::Protected);
    assert_eq!(disk.reclaimable_bytes, None);
    let mut paths: Vec<_> = page.items.iter().map(|c| c.display_path.clone()).collect();
    paths.sort();
    assert!(
        paths
            .iter()
            .all(|path| crate::safety::is_within(path, &tree.path(r"Local\Temp")))
    );
    assert!(!paths.iter().any(|path| path.contains("secret")));

    let after = fs::metadata(&a).expect("metadata");
    assert_eq!(before.modified().ok(), after.modified().ok());
    assert!(fs::metadata(outside.path("secret.tmp")).is_ok());
}

/// Manual validation against the real machine (read-only):
/// `cargo test --release real_machine -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real user folders; run manually"]
fn real_machine_scan_report() {
    let manager = ScanManager::new(WindowsScanPlatform, Limits::default());
    let started = Instant::now();
    let status = manager.start(CategoryId::ALL.to_vec()).expect("starts");
    let session = status.session_id.expect("id");
    let mut polls = 0u32;
    while manager.status().state.is_active() {
        polls += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
    let wall = started.elapsed();
    let summary = manager.summary(&session).expect("summary");
    println!("wall={wall:?} polls={polls}");
    println!("{}", serde_json::to_string_pretty(&summary).expect("json"));
    for category in CategoryId::ALL {
        let page = manager
            .candidates(&session, category, &CandidateQuery::default(), 0, 5)
            .expect("page");
        for item in page.items {
            println!(
                "{:?} | {} | {} | {:?} {:?}",
                category,
                item.display_path,
                item.logical_bytes,
                item.eligibility,
                item.eligibility_reason
            );
        }
        let search = CandidateQuery::parse(Some("swap.vhdx"), None, "size", "desc").expect("query");
        let found = manager
            .candidates(&session, category, &search, 0, 5)
            .expect("search");
        for item in found.items {
            println!(
                "SEARCH {:?} | {} | {:?} {:?} reclaimable={:?}",
                category,
                item.display_path,
                item.eligibility,
                item.eligibility_reason,
                item.reclaimable_bytes
            );
        }
    }
}
