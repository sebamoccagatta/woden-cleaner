//! Read-only Win32 adapter of the scan engine.
//!
//! Handles are opened with `FILE_FLAG_OPEN_REPARSE_POINT`, so a reparse point
//! is opened itself and never resolved, and only with `FILE_READ_ATTRIBUTES`
//! (files) or `FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES` (directories): no
//! handle can read contents, write, delete or change permissions. Share modes
//! include delete so the scan never blocks other programs, with one bounded
//! exception: while a category root is being opened, the directories above it
//! are held without delete sharing so they cannot be renamed and replaced by a
//! junction in the meantime (see `open_root_with`). File contents are
//! never read, which also means cloud placeholders are never hydrated.
//!
//! `FILE_FLAG_BACKUP_SEMANTICS` is required to open directories; it does not
//! bypass access checks unless the backup privilege is enabled, and the app
//! never enables it.

use std::ffi::c_void;
use std::ops::ControlFlow;
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BAD_NETPATH, ERROR_CANT_ACCESS_FILE,
    ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING, ERROR_DELETE_PENDING, ERROR_DIRECTORY,
    ERROR_FILE_NOT_FOUND, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_LOCK_VIOLATION,
    ERROR_NO_MORE_FILES, ERROR_NOT_READY, ERROR_NOT_SUPPORTED, ERROR_PATH_NOT_FOUND,
    ERROR_SHARING_VIOLATION, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_BASIC_INFO, FILE_COMPRESSION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_EXTD_DIR_INFO, FILE_ID_INFO, FILE_INFO_BY_HANDLE_CLASS,
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileBasicInfo, FileCompressionInfo,
    FileIdExtdDirectoryInfo, FileIdInfo, FileStandardInfo, GetDriveTypeW,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, OPEN_EXISTING, SYNCHRONIZE,
    VOLUME_NAME_DOS,
};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;

use super::wide::to_wide;
use super::{known_folders, last_error, volumes};
use crate::safety::{
    AttributeVerdict, ProtectedRoots, attr, classify_root_component, is_direct_child, same_path,
    validate_root,
};
use crate::scanner::{
    DirEntry, FileDetails, FileIdentity, FileTimes, FsError, KnownBase, OpenedDir, OpenedRoot,
    ScanPlatform,
};

/// `FILETIME` value of 1970-01-01T00:00:00Z.
const UNIX_EPOCH_FILETIME: i64 = 116_444_736_000_000_000;
/// Directory listing buffer: 64 KiB, 8-byte aligned as the API requires.
const LISTING_WORDS: usize = 8 * 1024;
/// Longest path `GetFinalPathNameByHandleW` may return, in UTF-16 units.
const MAX_FINAL_PATH: usize = 32_768;
const VERBATIM: &str = r"\\?\";
const VERBATIM_UNC: &str = r"\\?\UNC\";
pub(super) const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
/// Listing and attribute rights only; never data, write or delete access.
pub(super) const DIRECTORY_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE;

/// Real file system, read-only.
pub struct WindowsScanPlatform;

/// Closes the wrapped handle when dropped.
pub struct Handle(pub(super) HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by `CreateFileW`, is valid, and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

// SAFETY: a kernel file handle is valid in the whole process, not only on
// the thread that opened it, and `Handle` owns it exclusively (closed once,
// on drop). Moving it to another thread (the cleanup worker holding the
// instance lock and its record) is therefore sound. It is not `Sync`: shared
// references across threads are not needed and stay impossible.
unsafe impl Send for Handle {}

/// An open directory plus its listing buffer.
pub struct DirHandle {
    handle: Handle,
    buffer: Vec<u64>,
}

impl ScanPlatform for WindowsScanPlatform {
    type Dir = DirHandle;

    fn resolve_base(&self, base: KnownBase) -> Option<String> {
        known_folders::base(base)
    }

    fn protected_roots(&self) -> ProtectedRoots {
        known_folders::protected_roots()
    }

    fn now(&self) -> i64 {
        now_filetime()
    }

    fn open_root(&self, path: &str) -> Result<OpenedRoot<DirHandle>, FsError> {
        open_root(path)
    }

    fn open_dir(
        &self,
        path: &str,
        expected: FileIdentity,
    ) -> Result<OpenedDir<DirHandle>, FsError> {
        let (handle, attributes) = open_directory(path)?;
        if identity(&handle)? != expected {
            return Err(FsError::IdentityMismatch);
        }
        if !same_path(&final_path(&handle)?, path) {
            return Err(FsError::PathMismatch);
        }
        Ok(OpenedDir {
            dir: DirHandle::new(handle),
            attributes,
        })
    }

    fn read_dir(
        &self,
        dir: &mut DirHandle,
        sink: &mut dyn FnMut(DirEntry) -> ControlFlow<()>,
    ) -> Result<(), FsError> {
        read_dir(dir, sink)
    }

    fn inspect_file(&self, path: &str, expected: FileIdentity) -> Result<FileDetails, FsError> {
        inspect_file(path, expected)
    }
}

impl DirHandle {
    pub(super) fn new(handle: Handle) -> Self {
        Self {
            handle,
            buffer: vec![0u64; LISTING_WORDS],
        }
    }

    pub(super) fn handle(&self) -> &Handle {
        &self.handle
    }
}

pub(super) fn now_filetime() -> i64 {
    let ticks = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_nanos() / 100).unwrap_or(i64::MAX)
        });
    UNIX_EPOCH_FILETIME.saturating_add(ticks)
}

pub(super) fn map_error(code: u32) -> FsError {
    match code {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_DELETE_PENDING => FsError::NotFound,
        ERROR_ACCESS_DENIED => FsError::AccessDenied,
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION => FsError::InUse,
        ERROR_DIRECTORY => FsError::NotADirectory,
        ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED => {
            FsError::Unsupported
        }
        ERROR_BAD_NETPATH | ERROR_NOT_READY | ERROR_CLOUD_FILE_PROVIDER_NOT_RUNNING => {
            FsError::NotLocal
        }
        ERROR_CANT_ACCESS_FILE => FsError::ReparsePoint,
        _ => FsError::Other,
    }
}

pub(super) fn last_fs_error() -> FsError {
    map_error(last_error().unwrap_or(0))
}

/// Opens `path` without following a final reparse point. The verbatim prefix
/// stops Win32 from rewriting the path (trailing dots, `..`, device names);
/// components were already validated by `safety`.
fn open(path: &str, access: u32, flags: u32) -> Result<Handle, FsError> {
    open_shared(path, access, flags, SHARE_ALL)
}

pub(super) fn open_shared(
    path: &str,
    access: u32,
    flags: u32,
    share: u32,
) -> Result<Handle, FsError> {
    let wide = to_wide(&format!("{VERBATIM}{path}"));
    // SAFETY: `wide` is NUL-terminated and outlives the call; the access mask only
    // contains read-attribute/list rights; security attributes and template are null.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            flags | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(last_fs_error());
    }
    Ok(Handle(handle))
}

/// Opens a directory for listing and checks it is a plain directory. Returns
/// the attributes read through the handle so callers re-apply their policy to
/// the object actually opened, not to an older listing.
fn open_directory(path: &str) -> Result<(Handle, u32), FsError> {
    let handle = open(path, DIRECTORY_ACCESS, FILE_FLAG_BACKUP_SEMANTICS)?;
    let attributes = directory_attributes(&handle)?;
    Ok((handle, attributes))
}

/// Attributes of an open directory; reparse points and non-directories fail.
pub(super) fn directory_attributes(handle: &Handle) -> Result<u32, FsError> {
    let basic: FILE_BASIC_INFO = query(handle)?;
    if basic.FileAttributes & attr::REPARSE_POINT != 0 {
        return Err(FsError::ReparsePoint);
    }
    if basic.FileAttributes & attr::DIRECTORY == 0 {
        return Err(FsError::NotADirectory);
    }
    Ok(basic.FileAttributes)
}

/// Applies the root-component policy (`classify_root_component`) to an open
/// component of a root path.
pub(super) fn check_root_component(handle: &Handle) -> Result<(), FsError> {
    let attributes = directory_attributes(handle)?;
    match classify_root_component(attributes, 0) {
        AttributeVerdict::Allowed => Ok(()),
        AttributeVerdict::ReparsePoint => Err(FsError::ReparsePoint),
        AttributeVerdict::CloudOrOffline => Err(FsError::NotLocal),
        AttributeVerdict::Protected | AttributeVerdict::Unsupported => Err(FsError::Unsupported),
    }
}

/// Marker for the `FILE_*_INFO` structures paired with their information class.
pub(super) trait FileInfo: Default {
    const CLASS: FILE_INFO_BY_HANDLE_CLASS;
}
impl FileInfo for FILE_BASIC_INFO {
    const CLASS: FILE_INFO_BY_HANDLE_CLASS = FileBasicInfo;
}
impl FileInfo for FILE_STANDARD_INFO {
    const CLASS: FILE_INFO_BY_HANDLE_CLASS = FileStandardInfo;
}
impl FileInfo for FILE_ID_INFO {
    const CLASS: FILE_INFO_BY_HANDLE_CLASS = FileIdInfo;
}
impl FileInfo for FILE_COMPRESSION_INFO {
    const CLASS: FILE_INFO_BY_HANDLE_CLASS = FileCompressionInfo;
}

/// Reads one metadata structure through the handle; `FileInfo` pairs the
/// structure with its information class at compile time.
pub(super) fn query<T: FileInfo>(handle: &Handle) -> Result<T, FsError> {
    let mut value = T::default();
    // SAFETY: `handle` is valid; `value` is a writable `T` of the stated size, and
    // `T::CLASS` is the information class whose output structure is `T`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.0,
            T::CLASS,
            (&raw mut value).cast::<c_void>(),
            size_of::<T>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_fs_error());
    }
    Ok(value)
}

pub(super) fn identity(handle: &Handle) -> Result<FileIdentity, FsError> {
    let info: FILE_ID_INFO = query(handle)?;
    Ok(FileIdentity {
        volume_serial: info.VolumeSerialNumber,
        file_id: info.FileId.Identifier,
    })
}

/// Normalized DOS path of the object behind the handle, without the verbatim
/// prefix. Paths on network shares are rejected.
pub(super) fn final_path(handle: &Handle) -> Result<String, FsError> {
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: `handle` is valid and `buffer` is writable for the stated length.
        let written = unsafe {
            GetFinalPathNameByHandleW(
                handle.0,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                VOLUME_NAME_DOS,
            )
        } as usize;
        if written == 0 {
            return Err(last_fs_error());
        }
        if written < buffer.len() {
            buffer.truncate(written);
            break;
        }
        if written > MAX_FINAL_PATH {
            return Err(FsError::Unsupported);
        }
        // Too small: `written` is the size needed, including the terminator.
        buffer = vec![0u16; written + 1];
    }
    let path = String::from_utf16(&buffer).map_err(|_| FsError::PathMismatch)?;
    if path.starts_with(VERBATIM_UNC) {
        return Err(FsError::NotLocal);
    }
    Ok(path.strip_prefix(VERBATIM).unwrap_or(&path).to_owned())
}

fn open_root(path: &str) -> Result<OpenedRoot<DirHandle>, FsError> {
    open_root_with(path, || {})
}

/// Opens an authorized root bound to the chain of components above it.
///
/// Every ancestor below the volume root is opened, checked and kept open with
/// listing rights and a share mode that denies delete access. Renaming or
/// deleting a directory needs delete access to it, so while the chain is held
/// no ancestor can be renamed away and replaced by a junction. (The share mode
/// only binds because the handle asks for `FILE_LIST_DIRECTORY`: handles with
/// attribute rights alone take no part in sharing checks.) Only then is the
/// root opened, without following a final reparse point.
///
/// Each opened object is then bound to its parent by the location the file
/// system reports for it: its final path must be exactly one component below
/// the final path of the already verified parent. Final paths are long names,
/// so 8.3 aliases and case differences in `path` resolve to the same chain,
/// while an object reached through a substituted component reports where it
/// really is and fails. Being on the same volume is not enough. Anything that
/// cannot be verified fails; the held handles are closed when this returns.
///
/// `before_final` runs after the chain is held and before the root is opened;
/// tests use it to attempt a substitution inside that window.
fn open_root_with(
    path: &str,
    before_final: impl FnOnce(),
) -> Result<OpenedRoot<DirHandle>, FsError> {
    validate_root(path).map_err(|_| FsError::PathMismatch)?;
    let letter = char::from(path.as_bytes()[0]).to_ascii_uppercase();
    let volume_root = format!("{letter}:\\");
    let volume_wide = to_wide(&volume_root);
    // SAFETY: `volume_wide` is a NUL-terminated UTF-16 string that outlives the call.
    let drive_type = unsafe { GetDriveTypeW(volume_wide.as_ptr()) };
    if drive_type != DRIVE_FIXED || volumes::is_subst(letter) {
        return Err(FsError::NotLocal);
    }
    let components: Vec<&str> = path[3..].split('\\').filter(|c| !c.is_empty()).collect();
    let Some((_, ancestors)) = components.split_last() else {
        // The volume root itself is never a category root.
        return Err(FsError::Unsupported);
    };

    let mut held: Vec<Handle> = Vec::with_capacity(ancestors.len());
    let mut prefix = format!("{letter}:");
    let mut verified_parent = volume_root;
    for component in ancestors {
        prefix.push('\\');
        prefix.push_str(component);
        let handle = open_shared(
            &prefix,
            DIRECTORY_ACCESS,
            FILE_FLAG_BACKUP_SEMANTICS,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        )?;
        check_root_component(&handle)?;
        let located = final_path(&handle)?;
        if !is_direct_child(&located, &verified_parent) {
            return Err(FsError::PathMismatch);
        }
        verified_parent = located;
        held.push(handle);
    }

    before_final();

    let (handle, _) = open_directory(path)?;
    check_root_component(&handle)?;
    let identity = identity(&handle)?;
    let canonical = final_path(&handle)?;
    if !is_direct_child(&canonical, &verified_parent) || validate_root(&canonical).is_err() {
        return Err(FsError::PathMismatch);
    }
    drop(held);
    Ok(OpenedRoot {
        dir: DirHandle::new(handle),
        identity,
        canonical,
    })
}

pub(super) fn read_dir(
    dir: &mut DirHandle,
    sink: &mut dyn FnMut(DirEntry) -> ControlFlow<()>,
) -> Result<(), FsError> {
    let byte_len = dir.buffer.len() * size_of::<u64>();
    let name_offset = std::mem::offset_of!(FILE_ID_EXTD_DIR_INFO, FileName);
    loop {
        // SAFETY: the handle is a directory opened with list rights; the buffer is
        // writable, 8-byte aligned and `byte_len` bytes long.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                dir.handle.0,
                FileIdExtdDirectoryInfo,
                dir.buffer.as_mut_ptr().cast::<c_void>(),
                byte_len as u32,
            )
        };
        if ok == 0 {
            return match last_error() {
                Some(ERROR_NO_MORE_FILES) => Ok(()),
                code => Err(map_error(code.unwrap_or(0))),
            };
        }

        let base = dir.buffer.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            if offset + name_offset > byte_len {
                return Err(FsError::Other);
            }
            // SAFETY: `offset + name_offset <= byte_len`, so the fixed part of the
            // record is inside the buffer; `read_unaligned` makes no alignment assumption.
            let info = unsafe {
                base.add(offset)
                    .cast::<FILE_ID_EXTD_DIR_INFO>()
                    .read_unaligned()
            };
            let name_bytes = info.FileNameLength as usize;
            if offset + name_offset + name_bytes > byte_len {
                return Err(FsError::Other);
            }
            let units: Vec<u16> = (0..name_bytes / 2)
                .map(|index| {
                    // SAFETY: the name lies within the buffer (checked above).
                    unsafe {
                        base.add(offset + name_offset + index * 2)
                            .cast::<u16>()
                            .read_unaligned()
                    }
                })
                .collect();
            let name = String::from_utf16(&units).ok();
            let is_dot = matches!(name.as_deref(), Some("." | ".."));
            if !is_dot {
                let entry = DirEntry {
                    name,
                    file_id: info.FileId.Identifier,
                    attributes: info.FileAttributes,
                    reparse_tag: info.ReparsePointTag,
                    logical_size: u64::try_from(info.EndOfFile).ok(),
                    times: FileTimes {
                        created: info.CreationTime,
                        written: info.LastWriteTime,
                        changed: info.ChangeTime,
                    },
                };
                if sink(entry).is_break() {
                    return Ok(());
                }
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
        }
    }
}

fn inspect_file(path: &str, expected: FileIdentity) -> Result<FileDetails, FsError> {
    let handle = open(path, FILE_READ_ATTRIBUTES, 0)?;
    let basic: FILE_BASIC_INFO = query(&handle)?;
    if basic.FileAttributes & attr::REPARSE_POINT != 0 {
        return Err(FsError::ReparsePoint);
    }
    if basic.FileAttributes & attr::DIRECTORY != 0 {
        return Err(FsError::NotADirectory);
    }
    let identity = identity(&handle)?;
    if identity != expected {
        return Err(FsError::IdentityMismatch);
    }
    if !same_path(&final_path(&handle)?, path) {
        return Err(FsError::PathMismatch);
    }
    let standard: FILE_STANDARD_INFO = query(&handle)?;
    let allocated_size = if basic.FileAttributes & (attr::COMPRESSED | attr::SPARSE_FILE) != 0 {
        // The standard allocation is not what compressed or sparse files occupy.
        query::<FILE_COMPRESSION_INFO>(&handle)
            .ok()
            .and_then(|info| u64::try_from(info.CompressedFileSize).ok())
    } else {
        u64::try_from(standard.AllocationSize).ok()
    };
    Ok(FileDetails {
        identity,
        attributes: basic.FileAttributes,
        times: FileTimes {
            created: basic.CreationTime,
            written: basic.LastWriteTime,
            changed: basic.ChangeTime,
        },
        logical_size: u64::try_from(standard.EndOfFile).ok(),
        allocated_size,
        links: standard.NumberOfLinks,
        delete_pending: standard.DeletePending,
    })
}

#[cfg(test)]
pub(super) mod tests;
