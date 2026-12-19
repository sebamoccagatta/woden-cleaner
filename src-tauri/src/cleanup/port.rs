//! What the cleanup executor needs from the operating system. The Windows
//! adapter lives in `platform::windows::cleanup`; tests use an in-memory fake
//! and real fixtures created by the tests themselves.

use crate::safety::is_within;
use crate::scanner::{FileIdentity, FileTimes, FsError, KnownBase};

/// A file to reach from its authorized root, component by component.
#[derive(Debug, Clone, Copy)]
pub struct TargetRequest<'a> {
    /// Root path rebuilt by the backend from the known folder, never taken
    /// from the plan or the frontend.
    pub root_path: &'a str,
    /// Canonical root recorded at scan time; the opened root must match it.
    pub expected_root: &'a str,
    /// Names from the root down to the file (the file's name is the last).
    pub components: &'a [String],
}

/// What the file's own handle reports, read right before acting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub identity: FileIdentity,
    pub attributes: u32,
    pub times: FileTimes,
    pub logical_size: Option<u64>,
    pub allocated_size: Option<u64>,
    pub links: u32,
    pub delete_pending: bool,
    pub final_path: String,
}

/// How the file is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Attribute rights only, sharing everything: changes nothing for anyone.
    Inspect,
    /// Delete and attribute rights, sharing nothing: fails if any other
    /// handle with data or delete access is open, and keeps others from
    /// writing, renaming or deleting the file while it is held.
    Delete,
}

/// Why a deletion did not happen as planned.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteError {
    /// The system refused to mark the file (in use, mapped as an image,
    /// read-only, unsupported...). Nothing changed.
    Refused(FsError),
    /// The file was marked, the same handle then showed a change and the
    /// mark was withdrawn. Nothing was deleted.
    ChangedAfterMark,
    /// A change showed up after marking and withdrawing the mark failed: the
    /// file may be deleted when its handles close. Reported, never hidden.
    Unreverted,
}

/// The right to delete, valid only inside one fixture root.
///
/// It can only be built in test builds (`for_fixture` is `#[cfg(test)]`), so
/// the production binary contains no value of this type and no path that can
/// reach `CleanupPlatform::delete`. There is no flag, environment variable or
/// IPC argument that creates one.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug)]
pub struct DestructivePermit {
    fixture_root: String,
}

#[cfg_attr(not(test), allow(dead_code))]
impl DestructivePermit {
    #[cfg(test)]
    pub fn for_fixture(root: impl Into<String>) -> Self {
        Self {
            fixture_root: root.into(),
        }
    }

    /// `true` only for paths strictly inside the fixture root.
    pub fn allows(&self, path: &str) -> bool {
        is_within(path, &self.fixture_root)
    }
}

pub trait CleanupPlatform: Send + Sync + 'static {
    /// An open, verified file plus everything held to keep it in place.
    type Target;

    fn resolve_base(&self, base: KnownBase) -> Option<String>;
    /// Current time as a `FILETIME` value.
    fn now(&self) -> i64;
    /// Opens the root, every folder below it and the file, each relative to
    /// the handle of its parent, without following reparse points, and reads
    /// the file's metadata through its own handle.
    fn open_target(
        &self,
        request: &TargetRequest<'_>,
        access: Access,
    ) -> Result<(Self::Target, Observed), FsError>;
    /// Reads the metadata again through the target's own handle.
    fn observe(&self, target: &Self::Target) -> Result<Observed, FsError>;
    /// Marks the file opened with `Access::Delete` for deletion through that
    /// same handle, refusing files mapped as executable images. Then reads
    /// the metadata again through the handle and calls `verify`: if it
    /// fails, the mark is withdrawn and nothing is deleted. Otherwise the
    /// handle is closed and the file is deleted when its last handle closes.
    fn delete(
        &self,
        target: Self::Target,
        permit: &DestructivePermit,
        verify: &dyn Fn(&Observed) -> bool,
    ) -> Result<(), DeleteError>;
    /// Free bytes of the volume holding `path`, for observed-space metrics.
    fn free_space(&self, path: &str) -> Option<u64>;
}
