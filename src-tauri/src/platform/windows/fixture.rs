//! Folders owned by one test (`AGENTS.md`, "Testing"; `docs/CLEANUP.md`,
//! "Fixtures de prueba").
//!
//! - Created with an exclusive `create_dir` under a unique, unpredictable
//!   name. A folder that already exists is never adopted: the creation fails
//!   and a new name is tried.
//! - The parent and every ancestor must be plain folders (no reparse point),
//!   checked before creating and again before removing.
//! - The folder is held open for the test's whole life with listing rights
//!   and no delete sharing, so it cannot be renamed or replaced, and its
//!   identity (volume serial + file id) is recorded.
//! - On drop it is removed only if the object at its path still has that
//!   identity: its contents are removed without following reparse points
//!   and the folder itself is deleted through the handle that was verified.
//!   Anything that cannot be proven is left in place.

use std::collections::hash_map::RandomState;
use std::fs;
use std::hash::BuildHasher;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, DELETE, FILE_DISPOSITION_FLAG_DELETE, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, SYNCHRONIZE,
};

use super::cleanup::set_disposition;
use super::scan::{Handle, directory_attributes, identity};
use super::wide::to_wide;
use crate::scanner::{FileIdentity, FsError};

const REPARSE_POINT: u32 = 0x400;
/// Names tried before giving up (collisions are practically impossible).
const ATTEMPTS: u32 = 16;
/// Shares reading and writing, never deletion: the folder cannot be renamed.
const NO_DELETE_SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;
const HOLD_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE;

pub(crate) struct FixtureDir {
    path: PathBuf,
    identity: FileIdentity,
    hold: Option<Handle>,
}

impl FixtureDir {
    /// A new folder under the system temporary folder.
    pub(crate) fn new(label: &str) -> Self {
        Self::create_in(&std::env::temp_dir(), label).expect("creates an exclusive fixture folder")
    }

    /// A new folder with a fresh unpredictable name inside `parent`.
    pub(crate) fn create_in(parent: &Path, label: &str) -> io::Result<Self> {
        for _ in 0..ATTEMPTS {
            let name = format!(
                "woden-test-{label}-{}-{:016x}",
                std::process::id(),
                RandomState::new().hash_one(SystemTime::now())
            );
            match Self::create_named(parent, &name) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                other => return other,
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no free fixture name",
        ))
    }

    /// Creates exactly `parent\name`; fails if anything already exists there.
    pub(crate) fn create_named(parent: &Path, name: &str) -> io::Result<Self> {
        check_ancestors(parent)?;
        let path = parent.join(name);
        fs::create_dir(&path)?;
        // From here the folder is ours: if it cannot be held, remove it.
        let held = open_dir(&path, HOLD_ACCESS).and_then(|handle| {
            directory_attributes(&handle).map_err(fs_error)?;
            let identity = identity(&handle).map_err(fs_error)?;
            Ok((handle, identity))
        });
        match held {
            Ok((hold, identity)) => Ok(Self {
                path,
                identity,
                hold: Some(hold),
            }),
            Err(error) => {
                let _ = fs::remove_dir(&path);
                Err(error)
            }
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Lets the folder be renamed (tests of the removal checks).
    #[cfg(test)]
    fn release_hold(&mut self) {
        self.hold = None;
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        // The hold shares no deletion: it must go before deleting.
        drop(self.hold.take());
        let Some(parent) = self.path.parent() else {
            return;
        };
        if check_ancestors(parent).is_err() {
            return;
        }
        // Delete access without delete sharing: from now on the folder
        // cannot be renamed by anyone else either.
        let Ok(handle) = open_dir(&self.path, DELETE | HOLD_ACCESS) else {
            return;
        };
        let ours = directory_attributes(&handle).is_ok()
            && identity(&handle).is_ok_and(|found| found == self.identity);
        if !ours {
            return;
        }
        if let Ok(entries) = fs::read_dir(&self.path) {
            for entry in entries.flatten() {
                let child = entry.path();
                // `remove_dir_all` removes a junction or symbolic link itself
                // without following it.
                if fs::remove_dir_all(&child).is_err() {
                    let _ = fs::remove_file(&child);
                }
            }
        }
        // Fails harmlessly if something is left inside.
        let _ = set_disposition(&handle, FILE_DISPOSITION_FLAG_DELETE);
    }
}

/// Every ancestor of `path`, and `path` itself, must be a plain folder.
fn check_ancestors(path: &Path) -> io::Result<()> {
    if !path.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "relative"));
    }
    for ancestor in path.ancestors() {
        let meta = fs::symlink_metadata(ancestor)?;
        if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fixture ancestor is not a plain folder",
            ));
        }
    }
    Ok(())
}

/// Opens a folder itself (never what a reparse point names).
fn open_dir(path: &Path, access: u32) -> io::Result<Handle> {
    let text = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "utf-8"))?;
    let wide = to_wide(&format!(r"\\?\{text}"));
    // SAFETY: `wide` is NUL-terminated and outlives the call; security
    // attributes and template are null. The handle is owned by `Handle`.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            NO_DELETE_SHARE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(handle))
}

fn fs_error(error: FsError) -> io::Error {
    io::Error::other(format!("{error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::scan::tests::create_junction;

    #[test]
    fn a_pre_existing_folder_is_refused_and_left_intact() {
        let owner = FixtureDir::new("sentinel-owner");
        let taken = owner.path().join("taken");
        fs::create_dir(&taken).expect("creates the pre-existing folder");
        let sentinel = taken.join("sentinel.txt");
        fs::write(&sentinel, b"keep me").expect("writes the sentinel");

        let refused = FixtureDir::create_named(owner.path(), "taken");
        assert_eq!(
            refused.err().map(|error| error.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read(&sentinel).expect("sentinel intact"), b"keep me");
    }

    #[test]
    fn a_reparse_point_ancestor_is_refused() {
        let owner = FixtureDir::new("ancestor-owner");
        let real = owner.path().join("real");
        fs::create_dir(&real).expect("creates the target");
        let link = owner.path().join("link");
        create_junction(link.to_str().expect("utf-8"), real.to_str().expect("utf-8"));
        assert!(FixtureDir::create_in(&link, "escape").is_err());
        assert_eq!(fs::read_dir(&real).expect("lists").count(), 0);
    }

    #[test]
    fn a_replaced_fixture_is_not_removed() {
        let owner = FixtureDir::new("replaced-owner");
        let mut fixture = FixtureDir::create_named(owner.path(), "victim").expect("fixture");
        // Held: nobody can rename it while the test runs.
        let moved = owner.path().join("moved");
        assert!(fs::rename(fixture.path(), &moved).is_err());

        fixture.release_hold();
        fs::rename(fixture.path(), &moved).expect("renames once released");
        fs::create_dir(owner.path().join("victim")).expect("someone else's folder");
        let sentinel = owner.path().join(r"victim\sentinel.txt");
        fs::write(&sentinel, b"not the test's").expect("writes");
        drop(fixture);
        // A different object sits at the path now: nothing is removed.
        assert_eq!(fs::read(&sentinel).expect("intact"), b"not the test's");
        assert!(moved.exists());
    }

    #[test]
    fn a_fixture_removes_only_itself_and_not_what_its_junctions_name() {
        let owner = FixtureDir::new("junction-owner");
        let outside = owner.path().join("outside");
        fs::create_dir(&outside).expect("creates");
        fs::write(outside.join("keep.txt"), b"outside").expect("writes");
        let fixture = FixtureDir::create_named(owner.path(), "inner").expect("fixture");
        let inner = fixture.path().to_path_buf();
        fs::write(inner.join("file.tmp"), b"x").expect("writes");
        create_junction(
            inner.join("link").to_str().expect("utf-8"),
            outside.to_str().expect("utf-8"),
        );
        drop(fixture);
        assert!(!inner.exists(), "fixture removed");
        assert!(outside.join("keep.txt").exists(), "junction target kept");
    }
}
