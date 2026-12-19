//! Real file-system tests of the cleanup adapter. Every file and folder lives
//! in a fixture created exclusively by the test itself under the system
//! temporary folder (`scan::tests::Tree`, backed by `FixtureDir`) and removed
//! afterwards. Deletion only ever happens
//! inside that fixture, with a `DestructivePermit` bound to it. No user data
//! is read or touched and nothing needs elevation.

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;

use windows_sys::Win32::Foundation::{
    CloseHandle, GENERIC_EXECUTE, GENERIC_READ, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY,
    SEC_IMAGE, UnmapViewOfFile,
};

use super::*;
use crate::platform::windows::scan::tests::{Tree, create_junction};

fn request<'a>(tree: &'a Tree, components: &'a [String]) -> TargetRequest<'a> {
    TargetRequest {
        root_path: &tree.root,
        expected_root: &tree.root,
        components,
    }
}

fn parts(relative: &str) -> Vec<String> {
    relative.split('\\').map(str::to_owned).collect()
}

#[test]
fn inspecting_reads_the_file_through_its_own_handle() {
    let tree = Tree::new("cleanup-inspect");
    let path = tree.file(r"a\b\one.tmp", b"hello");
    let components = parts(r"a\b\one.tmp");
    let (_, observed) = open_target(&request(&tree, &components), Access::Inspect).expect("opens");
    assert!(same_path(&observed.final_path, &path));
    assert_eq!(observed.logical_size, Some(5));
    assert_eq!(observed.links, 1);
    assert!(!observed.delete_pending);
    assert_eq!(observed.attributes & attr::DIRECTORY, 0);
}

#[test]
fn the_same_verified_handle_deletes_the_file_and_nothing_else() {
    let tree = Tree::new("cleanup-delete");
    let path = tree.file(r"a\one.tmp", b"bye");
    let sibling = tree.file(r"a\two.tmp", b"stay");
    let components = parts(r"a\one.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());

    let (target, _) = open_target(&request(&tree, &components), Access::Delete).expect("opens");
    WindowsCleanupPlatform
        .delete(target, &permit, &|_| true)
        .expect("deletes through the handle");
    assert!(fs::metadata(&path).is_err());
    assert!(fs::metadata(&sibling).is_ok());
    assert!(fs::metadata(tree.path("a")).is_ok());
}

#[test]
fn inspect_handles_and_foreign_paths_cannot_delete() {
    let tree = Tree::new("cleanup-refuse");
    let path = tree.file("one.tmp", b"x");
    let components = parts("one.tmp");

    let (target, _) = open_target(&request(&tree, &components), Access::Inspect).expect("opens");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    assert_eq!(
        WindowsCleanupPlatform
            .delete(target, &permit, &|_| true)
            .err(),
        Some(DeleteError::Refused(FsError::Unsupported))
    );

    let (target, _) = open_target(&request(&tree, &components), Access::Delete).expect("opens");
    let elsewhere = DestructivePermit::for_fixture(r"C:\woden-no-such-fixture");
    assert_eq!(
        WindowsCleanupPlatform
            .delete(target, &elsewhere, &|_| true)
            .err(),
        Some(DeleteError::Refused(FsError::AccessDenied))
    );
    assert!(fs::metadata(&path).is_ok());
}

#[test]
fn a_file_open_elsewhere_is_reported_in_use_and_kept() {
    let tree = Tree::new("cleanup-locked");
    let path = tree.file("one.tmp", b"x");
    let components = parts("one.tmp");
    let reader = fs::File::open(&path).expect("another program reads it");
    assert_eq!(
        open_target(&request(&tree, &components), Access::Delete).err(),
        Some(FsError::InUse)
    );
    // Inspecting shares everything and still works.
    assert!(open_target(&request(&tree, &components), Access::Inspect).is_ok());
    drop(reader);
    assert!(fs::metadata(&path).is_ok());
}

#[test]
fn while_held_for_deletion_nothing_can_write_rename_or_swap_it() {
    let tree = Tree::new("cleanup-held");
    let path = tree.file(r"a\one.tmp", b"x");
    let components = parts(r"a\one.tmp");
    let (target, _) = open_target(&request(&tree, &components), Access::Delete).expect("opens");

    assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
    assert!(fs::rename(&path, tree.path(r"a\moved.tmp")).is_err());
    // The folder above it cannot be renamed and replaced either.
    assert!(fs::rename(tree.path("a"), tree.path("a_moved")).is_err());
    drop(target);
    assert!(fs::rename(tree.path("a"), tree.path("a_moved")).is_ok());
}

#[test]
fn junctions_in_the_chain_are_never_followed() {
    let tree = Tree::new("cleanup-junction");
    let outside = Tree::new("cleanup-outside");
    let secret = outside.file("x.tmp", b"do not touch");
    create_junction(&tree.path("j"), &outside.root);

    // As an intermediate folder.
    let components = parts(r"j\x.tmp");
    assert_eq!(
        open_target(&request(&tree, &components), Access::Delete).err(),
        Some(FsError::ReparsePoint)
    );
    // As the root itself.
    let root = tree.path("j");
    let file = parts("x.tmp");
    let via_root = TargetRequest {
        root_path: &root,
        expected_root: &root,
        components: &file,
    };
    assert_eq!(
        open_target(&via_root, Access::Delete).err(),
        Some(FsError::ReparsePoint)
    );
    assert!(fs::metadata(&secret).is_ok());
}

#[test]
fn a_substituted_folder_reports_a_different_identity() {
    let tree = Tree::new("cleanup-substitute");
    tree.file(r"a\one.tmp", b"original");
    let components = parts(r"a\one.tmp");
    let (_, before) = open_target(&request(&tree, &components), Access::Inspect).expect("opens");

    fs::rename(tree.path("a"), tree.path("a_real")).expect("renames");
    tree.file(r"a\one.tmp", b"decoy");
    let (_, after) = open_target(&request(&tree, &components), Access::Inspect).expect("opens");
    assert_ne!(before.identity, after.identity);

    // A junction put in its place is refused outright.
    fs::remove_dir_all(tree.path("a")).expect("removes the decoy");
    create_junction(&tree.path("a"), &tree.path("a_real"));
    assert_eq!(
        open_target(&request(&tree, &components), Access::Inspect).err(),
        Some(FsError::ReparsePoint)
    );
}

#[test]
fn hard_links_are_visible_to_the_executor() {
    let tree = Tree::new("cleanup-links");
    let path = tree.file("one.tmp", b"x");
    fs::hard_link(&path, tree.path("other.tmp")).expect("links");
    let components = parts("one.tmp");
    let (_, observed) = open_target(&request(&tree, &components), Access::Inspect).expect("opens");
    assert_eq!(observed.links, 2);
}

#[test]
fn read_only_files_are_not_forced() {
    let tree = Tree::new("cleanup-readonly");
    let path = tree.file("one.tmp", b"x");
    let mut permissions = fs::metadata(&path).expect("meta").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions.clone()).expect("read-only");

    let components = parts("one.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let (target, observed) =
        open_target(&request(&tree, &components), Access::Delete).expect("opens");
    assert_ne!(observed.attributes & attr::READONLY, 0);
    assert!(matches!(
        WindowsCleanupPlatform.delete(target, &permit, &|_| true),
        Err(DeleteError::Refused(_))
    ));
    assert!(fs::metadata(&path).is_ok());

    // Let the fixture clean itself up.
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&path, permissions).expect("writable again");
}

#[test]
fn a_root_that_is_not_the_expected_one_is_refused() {
    let tree = Tree::new("cleanup-root");
    tree.file(r"a\one.tmp", b"x");
    let other = tree.path("a");
    let components = parts("one.tmp");
    let mismatch = TargetRequest {
        root_path: &other,
        expected_root: &tree.root,
        components: &components,
    };
    assert_eq!(
        open_target(&mismatch, Access::Inspect).err(),
        Some(FsError::PathMismatch)
    );
    let missing = parts(r"a\none.tmp");
    assert_eq!(
        open_target(&request(&tree, &missing), Access::Inspect).err(),
        Some(FsError::NotFound)
    );
    let folder = parts("a");
    assert!(open_target(&request(&tree, &folder), Access::Inspect).is_err());
}

// ------------------------------------------------- concurrent metadata (N-01)
//
// Experiments on the real Windows contract: what another program can still
// do to a file held with `Access::Delete` (DELETE, no sharing).

/// Another program's handle with attribute-write rights only, sharing all.
fn open_attribute_writer(path: &str) -> Option<Handle> {
    let wide = to_wide(path);
    // SAFETY: `wide` is NUL-terminated and outlives the call; only attribute
    // write rights on the test's own fixture file; no security attributes.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_WRITE_ATTRIBUTES | SYNCHRONIZE,
            SHARE_ALL,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    (handle != INVALID_HANDLE_VALUE).then_some(Handle(handle))
}

/// Sets attributes and the write time through `handle` (0 keeps a value).
fn set_basic(handle: &Handle, attributes: u32, written: i64) -> bool {
    let info = FILE_BASIC_INFO {
        CreationTime: 0,
        LastAccessTime: 0,
        LastWriteTime: written,
        ChangeTime: 0,
        FileAttributes: attributes,
    };
    // SAFETY: the handle is valid; `info` is a readable `FILE_BASIC_INFO` of
    // the stated size, the structure `FileBasicInfo` expects.
    unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileBasicInfo,
            (&raw const info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        ) != 0
    }
}

const HIDDEN: u32 = 0x2;
const ARCHIVE: u32 = 0x20;

fn same_metadata(a: &Observed, b: &Observed) -> bool {
    Observed {
        delete_pending: false,
        ..a.clone()
    } == Observed {
        delete_pending: false,
        ..b.clone()
    }
}

#[test]
fn attribute_only_handles_bypass_exclusive_sharing_and_are_caught_after_marking() {
    let tree = Tree::new("cleanup-attrs");
    let path = tree.file("one.tmp", b"x");
    let components = parts("one.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let (target, validated) =
        open_target(&request(&tree, &components), Access::Delete).expect("opens");

    // Between validation and marking, another program changes attributes and
    // times: Windows allows it despite the exclusive handle.
    let writer = open_attribute_writer(&path).expect("attribute-only open is allowed");
    assert!(set_basic(&writer, HIDDEN | ARCHIVE, 0));
    assert!(set_basic(&writer, 0, validated.times.written + 10_000_000));
    drop(writer);
    let seen = WindowsCleanupPlatform.observe(&target).expect("reads");
    assert_ne!(seen.attributes, validated.attributes);
    assert_ne!(seen.times.written, validated.times.written);

    // The check after marking sees it and withdraws the mark.
    let result =
        WindowsCleanupPlatform.delete(target, &permit, &|now| same_metadata(now, &validated));
    assert_eq!(result.err(), Some(DeleteError::ChangedAfterMark));
    assert!(fs::metadata(&path).is_ok(), "nothing deleted");
}

#[test]
fn once_marked_no_new_handle_can_be_opened_and_the_mark_can_be_withdrawn() {
    let tree = Tree::new("cleanup-marked");
    let path = tree.file("one.tmp", b"x");
    let components = parts("one.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let (target, _) = open_target(&request(&tree, &components), Access::Delete).expect("opens");
    let opened_while_marked = std::cell::Cell::new(None);
    let result = WindowsCleanupPlatform.delete(target, &permit, &|seen| {
        assert!(seen.delete_pending, "marked before the check");
        opened_while_marked.set(Some(open_attribute_writer(&path).is_some()));
        false
    });
    assert_eq!(opened_while_marked.get(), Some(false));
    assert_eq!(result.err(), Some(DeleteError::ChangedAfterMark));
    // Withdrawn: the file is back to normal and can be opened again.
    assert!(fs::metadata(&path).is_ok());
    assert!(open_attribute_writer(&path).is_some());
}

#[test]
fn a_handle_opened_before_the_mark_can_still_change_metadata_after_the_check() {
    // The residual window, demonstrated: it is narrowed, not closed.
    let tree = Tree::new("cleanup-residual");
    let path = tree.file("one.tmp", b"x");
    let components = parts("one.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let writer = open_attribute_writer(&path).expect("opened before");
    let (target, validated) =
        open_target(&request(&tree, &components), Access::Delete).expect("opens");
    let changed_after_check = std::cell::Cell::new(false);
    let result = WindowsCleanupPlatform.delete(target, &permit, &|seen| {
        let unchanged = same_metadata(seen, &validated);
        // After the last read, through the handle opened before the mark.
        changed_after_check.set(set_basic(&writer, HIDDEN | ARCHIVE, 0));
        unchanged
    });
    assert!(result.is_ok());
    assert!(changed_after_check.get(), "Windows allows the late change");
    // Deleted once the other program's handle closes.
    drop(writer);
    assert!(fs::metadata(&path).is_err());
}

#[test]
fn a_hard_link_added_while_held_is_caught_after_marking() {
    let tree = Tree::new("cleanup-late-link");
    let path = tree.file("one.tmp", b"x");
    let components = parts("one.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let (target, validated) =
        open_target(&request(&tree, &components), Access::Delete).expect("opens");
    assert_eq!(validated.links, 1);
    let linked = fs::hard_link(&path, tree.path("other.tmp"));
    eprintln!("hard link while held for deletion: {linked:?}");
    let result =
        WindowsCleanupPlatform.delete(target, &permit, &|now| same_metadata(now, &validated));
    if linked.is_ok() {
        assert_eq!(result.err(), Some(DeleteError::ChangedAfterMark));
        assert!(fs::metadata(&path).is_ok());
    } else {
        assert!(result.is_ok());
    }
}

// ---------------------------------------------------- mapped images (N-02)
//
// A copy of a system DLL is placed in the fixture and mapped, never run:
// `SEC_IMAGE` builds an image section without executing any code, and the
// view is only read.

/// A section over a fixture file, mapped once; the file and section handles
/// are closed right away, leaving only the view.
struct View(MEMORY_MAPPED_VIEW_ADDRESS);

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the address was returned by `MapViewOfFile` and is unmapped once.
        unsafe { UnmapViewOfFile(self.0) };
    }
}

fn map_view(path: &str, protection: u32) -> Option<View> {
    let file = fs::OpenOptions::new()
        .read(true)
        .access_mode(GENERIC_READ | GENERIC_EXECUTE)
        .open(path)
        .ok()?;
    // SAFETY: the file handle is valid for the call; no name or security
    // attributes; the mapping covers the whole file.
    let section = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            std::ptr::null(),
            protection,
            0,
            0,
            std::ptr::null(),
        )
    };
    drop(file);
    if section.is_null() {
        return None;
    }
    // SAFETY: `section` is a valid section handle; read-only view of all of it.
    let view = unsafe { MapViewOfFile(section, FILE_MAP_READ, 0, 0, 0) };
    // SAFETY: the section handle is valid and closed once; the view keeps the
    // section alive.
    unsafe { CloseHandle(section) };
    (!view.Value.is_null()).then_some(View(view))
}

fn image_fixture(tree: &Tree) -> Option<String> {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let path = tree.path("image.tmp");
    fs::copy(format!(r"{system}\System32\version.dll"), &path).ok()?;
    Some(path)
}

#[test]
fn a_file_mapped_as_an_image_is_refused_and_kept() {
    let tree = Tree::new("cleanup-image");
    let path = image_fixture(&tree).expect("copies a system DLL into the fixture");
    let view = map_view(&path, PAGE_READONLY | SEC_IMAGE).expect("maps an image section");
    let components = parts("image.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let opened = open_target(&request(&tree, &components), Access::Delete);
    eprintln!(
        "open with DELETE, no sharing, image mapped: {:?}",
        opened.as_ref().err()
    );
    if let Ok((target, _)) = opened {
        let result = WindowsCleanupPlatform.delete(target, &permit, &|_| true);
        eprintln!("mark with the image check: {result:?}");
        assert!(matches!(result, Err(DeleteError::Refused(_))));
    }
    assert!(fs::metadata(&path).is_ok(), "the mapped image is kept");
    drop(view);
}

#[test]
fn posix_semantics_on_a_mapped_image_are_recorded_not_assumed() {
    // MS-FSCC 2.4.12: without `FORCE_IMAGE_SECTION_CHECK`, a POSIX delete
    // *may* remove a file that has an image section. These are the flags the
    // adapter used before this fix, applied to the test's own copy. Whatever
    // this Windows build does is printed and checked for consistency; the
    // adapter does not rely on it (it always sets the image check).
    let tree = Tree::new("cleanup-image-posix");
    let path = image_fixture(&tree).expect("copies a system DLL into the fixture");
    let view = map_view(&path, PAGE_READONLY | SEC_IMAGE).expect("maps an image section");
    let components = parts("image.tmp");
    let Ok((target, _)) = open_target(&request(&tree, &components), Access::Delete) else {
        drop(view);
        return;
    };
    let posix = set_disposition(
        &target.file,
        FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    );
    let forced = set_disposition(
        &target.file,
        MARK_FLAGS | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    );
    eprintln!("POSIX without image check: {posix:?}; with it: {forced:?}");
    drop(target);
    let unlinked = fs::metadata(&path).is_err();
    eprintln!("unlinked while mapped: {unlinked}");
    assert_eq!(posix.is_ok(), unlinked);
    drop(view);
}

#[test]
fn a_file_mapped_as_data_is_reported_as_the_system_decides() {
    // Data sections are not image sections: documented separately, never
    // assumed to behave the same.
    let tree = Tree::new("cleanup-data-map");
    let path = tree.file("data.tmp", &[7u8; 8192]);
    let view = map_view(&path, PAGE_READONLY).expect("maps a data section");
    let components = parts("data.tmp");
    let permit = DestructivePermit::for_fixture(tree.root.clone());
    let opened = open_target(&request(&tree, &components), Access::Delete);
    eprintln!(
        "open with DELETE, no sharing, data mapped: {:?}",
        opened.as_ref().err()
    );
    if let Ok((target, _)) = opened {
        let result = WindowsCleanupPlatform.delete(target, &permit, &|_| true);
        eprintln!("mark with a data view mapped: {result:?}");
        let gone_while_mapped = fs::metadata(&path).is_err();
        eprintln!("gone while the view is mapped: {gone_while_mapped}");
    }
    drop(view);
}
