//! What the cleanup executor needs from the operating system. The Windows
//! adapter lives in `platform::windows::cleanup`; tests use an in-memory fake
//! and real fixtures created by the tests themselves.

use super::journal::Journal;
pub use super::permit::DestructivePermit;
pub use super::production::RootFacts;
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
    /// Attribute and read-data rights, sharing everything: lets the strict
    /// production rule read a file's header without blocking anyone.
    InspectHeader,
    /// Delete and attribute rights, sharing nothing: fails if any other
    /// handle with data or delete access is open, and keeps others from
    /// writing, renaming or deleting the file while it is held.
    Delete,
    /// `Delete` plus read-data rights, sharing nothing: a production run
    /// reads the header through the very handle it may delete with.
    DeleteWithHeader,
}

impl Access {
    /// Opened for deletion (no sharing).
    pub fn deletes(self) -> bool {
        matches!(self, Access::Delete | Access::DeleteWithHeader)
    }

    /// Opened with read-data rights, so the header can be read.
    pub fn reads_header(self) -> bool {
        matches!(self, Access::InspectHeader | Access::DeleteWithHeader)
    }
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

/// Why the persistent journal cannot take a real execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JournalError {
    /// Another instance (or process) holds the instance lock.
    LockHeld,
    /// Nothing more can be recorded safely (records, bytes, free space).
    Exhausted,
    /// The folder, the lock or the record could not be opened or validated.
    Unavailable,
}

/// The persistent journal of real executions, as the manager needs it:
/// a capacity check, the instance lock held for a whole execution and the
/// exclusive creation of one record per plan. Implemented by the Windows
/// journal store, and by an in-memory double in tests.
pub trait RunJournal: Send + 'static {
    /// Held for a whole real execution; dropping it releases the lock.
    type Lock: Send + 'static;
    type Writer: Journal + Send + 'static;

    /// A new record could be stored safely now (a check, not a reservation).
    fn check_capacity(&self) -> Result<(), JournalError>;
    fn lock(&self) -> Result<Self::Lock, JournalError>;
    /// Creates the record of `plan_id` exclusively.
    fn create(&self, plan_id: &str) -> Result<Self::Writer, JournalError>;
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
    /// Opens an authorized root the way `open_target` does and reports its
    /// identity and volume. Read-only; used when a plan is built.
    fn inspect_root(&self, root_path: &str) -> Result<RootFacts, FsError>;
    /// Identity and volume of the root held by an open target.
    fn root_facts(&self, target: &Self::Target) -> Result<RootFacts, FsError>;
    /// Reads the first `buffer.len()` bytes of the file through the target's
    /// own handle (opened with `Access::InspectHeader` or
    /// `Access::DeleteWithHeader`). Returns how many bytes were read: fewer
    /// means the file is shorter.
    fn read_header(&self, target: &Self::Target, buffer: &mut [u8]) -> Result<usize, FsError>;
    /// Marks the file opened with `Access::Delete` (or
    /// `Access::DeleteWithHeader`) for deletion through that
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
