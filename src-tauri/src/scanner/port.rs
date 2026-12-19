//! What the scanner needs from the operating system. The Windows adapter lives
//! in `platform::windows::scan`; tests use an in-memory fake. Every operation
//! is read-only by contract: implementations must never request write, delete,
//! ownership or permission-change access, and must never read file contents.

use std::ops::ControlFlow;

use crate::safety::ProtectedRoots;

/// Native identity of a file: the volume serial plus the 128-bit file ID. Two
/// names with the same identity are the same physical file (hard links).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    pub volume_serial: u64,
    pub file_id: [u8; 16],
}

/// Timestamps as Windows `FILETIME` values (100 ns ticks since 1601-01-01 UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileTimes {
    pub created: i64,
    pub written: i64,
    /// Metadata change time: also moves on renames and attribute changes.
    pub changed: i64,
}

/// One entry of a directory listing, as returned by the file system.
#[derive(Debug, Clone)]
pub struct DirEntry {
    /// `None` when the name is not valid UTF-16 and could not be addressed safely.
    pub name: Option<String>,
    pub file_id: [u8; 16],
    pub attributes: u32,
    pub reparse_tag: u32,
    /// `None` when the file system reported a negative (corrupt) size.
    pub logical_size: Option<u64>,
    pub times: FileTimes,
}

/// Metadata read through a handle opened on the file itself.
#[derive(Debug, Clone)]
pub struct FileDetails {
    pub identity: FileIdentity,
    pub attributes: u32,
    pub times: FileTimes,
    pub logical_size: Option<u64>,
    /// Space allocated on disk; `None` when it cannot be determined.
    pub allocated_size: Option<u64>,
    pub links: u32,
    pub delete_pending: bool,
}

pub struct OpenedRoot<D> {
    pub dir: D,
    pub identity: FileIdentity,
    /// Long, canonical spelling of the root as reported by the handle.
    pub canonical: String,
}

/// A subdirectory opened for listing, with the attributes read through its own
/// handle so the caller can re-apply the policy it applied to the listing.
pub struct OpenedDir<D> {
    pub dir: D,
    pub attributes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsError {
    NotFound,
    AccessDenied,
    InUse,
    ReparsePoint,
    NotADirectory,
    /// The object opened is not the one the listing described.
    IdentityMismatch,
    /// The handle resolves to a different path than the one built.
    PathMismatch,
    /// Network, removable, `SUBST` or otherwise non-local storage.
    NotLocal,
    /// The file system does not support a required query.
    Unsupported,
    Other,
}

/// Base folders resolved through the operating system, never from environment
/// variables or the frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownBase {
    LocalAppData,
    ProgramData,
    Windows,
}

pub trait ScanPlatform: Send + Sync + 'static {
    type Dir;

    fn resolve_base(&self, base: KnownBase) -> Option<String>;
    fn protected_roots(&self) -> ProtectedRoots;
    /// Current time as a `FILETIME` value.
    fn now(&self) -> i64;

    /// Opens a category root after checking that it is local, that no
    /// component of its path is a reparse point or an offline/cloud object, and
    /// that the object opened is bound to the verified chain of components
    /// (not to a look-alike reached through a substituted component).
    fn open_root(&self, path: &str) -> Result<OpenedRoot<Self::Dir>, FsError>;
    /// Opens a subdirectory and verifies it is still the object `expected`
    /// identified when its parent was listed. The returned attributes come from
    /// the handle, not from the listing.
    fn open_dir(&self, path: &str, expected: FileIdentity)
    -> Result<OpenedDir<Self::Dir>, FsError>;
    /// Streams the entries of `dir` (without `.` and `..`) until the end or
    /// until `sink` breaks.
    fn read_dir(
        &self,
        dir: &mut Self::Dir,
        sink: &mut dyn FnMut(DirEntry) -> ControlFlow<()>,
    ) -> Result<(), FsError>;
    /// Reads metadata of a file without following reparse points and verifies
    /// both its identity and its final path.
    fn inspect_file(&self, path: &str, expected: FileIdentity) -> Result<FileDetails, FsError>;
}
