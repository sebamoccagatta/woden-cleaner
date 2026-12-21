//! Win32/NT adapter of the cleanup executor (`docs/CLEANUP.md`, "APIs nativas").
//!
//! A file is reached from its authorized root one component at a time:
//!
//! 1. The root and every directory above it are opened by path, checked with
//!    the root-component policy and bound to their parent by final path, the
//!    same way the scanner opens roots. All of them stay open with listing
//!    rights and a share mode without delete, so none can be renamed and
//!    replaced while the file is handled.
//! 2. Every directory below the root, and then the file, is opened with
//!    `NtCreateFile` *relative to the handle of its parent*
//!    (`OBJECT_ATTRIBUTES.RootDirectory`) and `FILE_OPEN_REPARSE_POINT`: the
//!    name is looked up inside that exact directory object, never re-parsed
//!    from a path, and a reparse point is opened itself instead of followed.
//!    Directories are held like the root chain.
//! 3. The file's metadata is read through its own handle.
//!
//! Deletion marks that same handle with `FileDispositionInfoEx`
//! (`DELETE | FORCE_IMAGE_SECTION_CHECK`, classic semantics, no
//! `POSIX_SEMANTICS`): a file mapped as an executable image is refused
//! (`STATUS_CANNOT_DELETE`) instead of unlinked. Once marked, the file is
//! delete-pending: nobody can open it any more. Its metadata is then read
//! again through the same handle; any difference withdraws the mark
//! (`DO_NOT_DELETE`) and nothing is deleted. Otherwise the handle is closed
//! and the file goes away when its last handle closes.
//!
//! The handle is opened with `DELETE` and no sharing, so it fails while any
//! other program has the file open for reading, writing or deleting, and
//! nobody can open it that way while it is held. Handles opened only for
//! attributes do not take part in sharing: a program that already holds one
//! (or opens one before the mark) can still change attributes and times.
//! The post-mark check narrows that window; it cannot close it
//! (`docs/CLEANUP.md`, "Metadatos concurrentes"). No path is deleted,
//! nothing is opened for data access, no ownership or permission is changed
//! and no privilege is enabled.
//!
//! `delete` can only be called with a `DestructivePermit`. The normal binary
//! cannot build one (a fixture permit exists only in test builds and a
//! production permit needs a `ProductionCategory`, which has no values), so
//! it only ever opens files with `Access::Inspect` or
//! `Access::InspectHeader`. A production run would open each file with
//! `Access::DeleteWithHeader` and read its header through that handle.

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT,
    FILE_SYNCHRONOUS_IO_NONALERT, NTCREATEFILE_CREATE_DISPOSITION, NTCREATEFILE_CREATE_OPTIONS,
    NtCreateFile,
};
use windows_sys::Win32::Foundation::{
    ERROR_HANDLE_EOF, GetLastError, HANDLE, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError,
    UNICODE_STRING,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_BASIC_INFO, FILE_COMPRESSION_INFO, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_DO_NOT_DELETE, FILE_DISPOSITION_FLAG_FORCE_IMAGE_SECTION_CHECK,
    FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileDispositionInfoEx,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationByHandleW, ReadFile, SYNCHRONIZE,
    SetFileInformationByHandle,
};
use windows_sys::Win32::System::IO::{IO_STATUS_BLOCK, OVERLAPPED};
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;

use super::known_folders;
use super::scan::{
    DIRECTORY_ACCESS, Handle, SHARE_ALL, check_root_component, directory_attributes, final_path,
    identity, last_fs_error, map_error, now_filetime, open_shared, query,
};
use super::volumes;
use super::wide::to_wide;
use crate::cleanup::{
    Access, CleanupPlatform, DeleteError, DestructivePermit, Observed, RootFacts, TargetRequest,
};
use crate::safety::{
    AttributeVerdict, attr, classify_directory, is_direct_child, same_path, validate_component,
    validate_root,
};
use crate::scanner::{FileTimes, FsError, KnownBase};

/// Directories are held without delete sharing: they cannot be renamed or
/// deleted while the file below them is handled.
pub(super) const HOLD_SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;
/// Longest component accepted, in UTF-16 units (NTFS allows 255).
const MAX_COMPONENT_UNITS: usize = 255;

/// Real file system. The normal binary only inspects (no permit exists).
pub struct WindowsCleanupPlatform;

/// The opened file plus every directory held above it. The file handle is
/// declared first so it is closed before the directories.
pub struct Target {
    file: Handle,
    access: Access,
    chain: Vec<Handle>,
    /// Position of the authorized root in `chain`.
    root: usize,
}

impl CleanupPlatform for WindowsCleanupPlatform {
    type Target = Target;

    fn resolve_base(&self, base: KnownBase) -> Option<String> {
        known_folders::base(base)
    }

    fn now(&self) -> i64 {
        now_filetime()
    }

    fn open_target(
        &self,
        request: &TargetRequest<'_>,
        access: Access,
    ) -> Result<(Target, Observed), FsError> {
        open_target(request, access)
    }

    fn observe(&self, target: &Target) -> Result<Observed, FsError> {
        observe(&target.file)
    }

    fn inspect_root(&self, root_path: &str) -> Result<RootFacts, FsError> {
        let (chain, _) = hold_root(root_path)?;
        root_facts(chain.last().ok_or(FsError::Other)?)
    }

    fn root_facts(&self, target: &Target) -> Result<RootFacts, FsError> {
        root_facts(target.chain.get(target.root).ok_or(FsError::Other)?)
    }

    fn read_header(&self, target: &Target, buffer: &mut [u8]) -> Result<usize, FsError> {
        if !target.access.reads_header() {
            return Err(FsError::Unsupported);
        }
        read_at_start(&target.file, buffer)
    }

    fn delete(
        &self,
        target: Target,
        permit: &DestructivePermit,
        verify: &dyn Fn(&Observed) -> bool,
    ) -> Result<(), DeleteError> {
        delete(target, permit, verify)
    }

    fn free_space(&self, path: &str) -> Option<u64> {
        free_space(path)
    }
}

pub(super) fn open_target(
    request: &TargetRequest<'_>,
    access: Access,
) -> Result<(Target, Observed), FsError> {
    let (file_name, folders) = request
        .components
        .split_last()
        .ok_or(FsError::PathMismatch)?;
    let (mut chain, root_path) = hold_root(request.root_path)?;
    if !same_path(&root_path, request.expected_root) {
        return Err(FsError::PathMismatch);
    }
    let root = chain.len().checked_sub(1).ok_or(FsError::Other)?;

    let mut parent_path = root_path;
    for name in folders {
        let parent = chain.last().ok_or(FsError::Other)?;
        let handle = open_relative(
            parent,
            name,
            DIRECTORY_ACCESS,
            HOLD_SHARE,
            FILE_DIRECTORY_FILE,
        )?;
        let attributes = directory_attributes(&handle)?;
        match classify_directory(attributes, 0) {
            AttributeVerdict::Allowed => {}
            AttributeVerdict::ReparsePoint => return Err(FsError::ReparsePoint),
            AttributeVerdict::CloudOrOffline => return Err(FsError::NotLocal),
            AttributeVerdict::Protected | AttributeVerdict::Unsupported => {
                return Err(FsError::Unsupported);
            }
        }
        let located = final_path(&handle)?;
        if !is_direct_child(&located, &parent_path) {
            return Err(FsError::PathMismatch);
        }
        parent_path = located;
        chain.push(handle);
    }

    let parent = chain.last().ok_or(FsError::Other)?;
    let (rights, share) = match access {
        Access::Inspect => (FILE_READ_ATTRIBUTES | SYNCHRONIZE, SHARE_ALL),
        // Reads the header only; sharing everything, it blocks nobody.
        Access::InspectHeader => (
            FILE_READ_ATTRIBUTES | FILE_READ_DATA | SYNCHRONIZE,
            SHARE_ALL,
        ),
        // No sharing: fails if anyone holds data or delete access, and keeps
        // everyone from gaining it while the handle is open.
        Access::Delete => (DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE, 0),
        // The same, plus read-data rights: a production run reads the header
        // through the very handle it may delete with. Sharing nothing, the
        // header cannot change while the handle is held.
        Access::DeleteWithHeader => (
            DELETE | FILE_READ_ATTRIBUTES | FILE_READ_DATA | SYNCHRONIZE,
            0,
        ),
    };
    let file = open_relative(parent, file_name, rights, share, FILE_NON_DIRECTORY_FILE)?;
    let observed = observe(&file)?;
    if !is_direct_child(&observed.final_path, &parent_path) {
        return Err(FsError::PathMismatch);
    }
    Ok((
        Target {
            file,
            access,
            chain,
            root,
        },
        observed,
    ))
}

/// Opens the root and every directory above it by path, binding each one to
/// its parent, and keeps all of them open without delete sharing. Returns the
/// handles (the root last) and the root's canonical path.
pub(super) fn hold_root(path: &str) -> Result<(Vec<Handle>, String), FsError> {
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
    if components.is_empty() {
        return Err(FsError::Unsupported);
    }
    let mut held = Vec::with_capacity(components.len());
    let mut prefix = format!("{letter}:");
    let mut verified = volume_root;
    for component in components {
        prefix.push('\\');
        prefix.push_str(component);
        let handle = open_shared(
            &prefix,
            DIRECTORY_ACCESS,
            FILE_FLAG_BACKUP_SEMANTICS,
            HOLD_SHARE,
        )?;
        check_root_component(&handle)?;
        let located = final_path(&handle)?;
        if !is_direct_child(&located, &verified) {
            return Err(FsError::PathMismatch);
        }
        verified = located;
        held.push(handle);
    }
    if validate_root(&verified).is_err() {
        return Err(FsError::PathMismatch);
    }
    Ok((held, verified))
}

/// `NtCreateFile` of one plain name inside the directory `parent`, never
/// following a reparse point and only opening existing objects.
fn open_relative(
    parent: &Handle,
    name: &str,
    access: u32,
    share: u32,
    kind: NTCREATEFILE_CREATE_OPTIONS,
) -> Result<Handle, FsError> {
    create_relative(parent, name, access, share, FILE_OPEN, kind)
}

/// `NtCreateFile` of one plain name inside the directory `parent` with an
/// explicit disposition (`FILE_OPEN`, `FILE_CREATE`, `FILE_OPEN_IF`). A
/// reparse point is never followed: with `FILE_OPEN_REPARSE_POINT` it is
/// opened itself (and refused by the caller's attribute check), and
/// `FILE_CREATE` fails on any existing name, reparse points included.
pub(super) fn create_relative(
    parent: &Handle,
    name: &str,
    access: u32,
    share: u32,
    disposition: NTCREATEFILE_CREATE_DISPOSITION,
    options: NTCREATEFILE_CREATE_OPTIONS,
) -> Result<Handle, FsError> {
    validate_component(name).map_err(|_| FsError::PathMismatch)?;
    let mut units: Vec<u16> = name.encode_utf16().collect();
    if units.is_empty() || units.len() > MAX_COMPONENT_UNITS {
        return Err(FsError::PathMismatch);
    }
    let bytes = u16::try_from(units.len() * 2).map_err(|_| FsError::PathMismatch)?;
    let object_name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: units.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.0,
        ObjectName: &raw const object_name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: std::ptr::null(),
        SecurityQualityOfService: std::ptr::null(),
    };
    let mut status_block = IO_STATUS_BLOCK::default();
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: every pointer refers to a live local value for the whole call:
    // `object_name` points into `units` (length in bytes, no terminator
    // needed), `attributes` names a valid open directory handle as its root.
    // No allocation size or extended attributes are passed; new files get
    // normal attributes and the inherited security. On success `handle`
    // receives a new handle owned by the returned `Handle`.
    let status = unsafe {
        NtCreateFile(
            &raw mut handle,
            access,
            &raw const attributes,
            &raw mut status_block,
            std::ptr::null(),
            0,
            share,
            disposition,
            options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        // SAFETY: `RtlNtStatusToDosError` only translates the value.
        return Err(map_error(unsafe { RtlNtStatusToDosError(status) }));
    }
    if handle.is_null() {
        return Err(FsError::Other);
    }
    Ok(Handle(handle))
}

/// Metadata read through the file's own handle. Reparse points and
/// directories are refused here as well, whatever the open options said.
pub(super) fn observe(file: &Handle) -> Result<Observed, FsError> {
    let basic: FILE_BASIC_INFO = query(file)?;
    if basic.FileAttributes & attr::REPARSE_POINT != 0 {
        return Err(FsError::ReparsePoint);
    }
    if basic.FileAttributes & attr::DIRECTORY != 0 {
        return Err(FsError::NotADirectory);
    }
    let standard: FILE_STANDARD_INFO = query(file)?;
    let allocated_size = if basic.FileAttributes & (attr::COMPRESSED | attr::SPARSE_FILE) != 0 {
        query::<FILE_COMPRESSION_INFO>(file)
            .ok()
            .and_then(|info| u64::try_from(info.CompressedFileSize).ok())
    } else {
        u64::try_from(standard.AllocationSize).ok()
    };
    Ok(Observed {
        identity: identity(file)?,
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
        final_path: final_path(file)?,
    })
}

/// Disposition flags used to mark a file. Classic semantics plus the image
/// section check: a file mapped as an executable image is never deleted.
pub(super) const MARK_FLAGS: u32 =
    FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_FORCE_IMAGE_SECTION_CHECK;

/// Marks the verified handle for deletion, checks the file again through it
/// and closes it. Never touches a path. Read-only files are not forced
/// (`IGNORE_READONLY_ATTRIBUTE` is not set; the policy already refuses them).
fn delete(
    target: Target,
    permit: &DestructivePermit,
    verify: &dyn Fn(&Observed) -> bool,
) -> Result<(), DeleteError> {
    if !target.access.deletes() {
        return Err(DeleteError::Refused(FsError::Unsupported));
    }
    let path = final_path(&target.file).map_err(DeleteError::Refused)?;
    if !permit.allows(&path) {
        return Err(DeleteError::Refused(FsError::AccessDenied));
    }
    set_disposition(&target.file, MARK_FLAGS).map_err(DeleteError::Refused)?;
    // Delete-pending from here: no new handle can be opened. Changes made
    // through handles opened before are still possible and checked now.
    let unchanged = observe(&target.file).is_ok_and(|mut seen| {
        // NTFS reports the link count without the name being deleted once it
        // is delete-pending (observed: 1 -> 0). Add it back; a file system
        // that does not subtract it reads 2 and the file is kept.
        if seen.delete_pending {
            seen.links = seen.links.saturating_add(1);
        }
        verify(&seen)
    });
    if !unchanged {
        return match set_disposition(&target.file, FILE_DISPOSITION_FLAG_DO_NOT_DELETE) {
            Ok(()) => Err(DeleteError::ChangedAfterMark),
            Err(_) => Err(DeleteError::Unreverted),
        };
    }
    // Closing the handle deletes the file once no other handle remains; the
    // directories are released after.
    drop(target);
    Ok(())
}

/// `FileDispositionInfoEx` on a handle opened with `DELETE`.
pub(super) fn set_disposition(file: &Handle, flags: u32) -> Result<(), FsError> {
    let info = FILE_DISPOSITION_INFO_EX { Flags: flags };
    // SAFETY: the handle is valid and was opened with `DELETE`; `info` is a
    // readable `FILE_DISPOSITION_INFO_EX` of the stated size, the structure
    // `FileDispositionInfoEx` expects.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.0,
            FileDispositionInfoEx,
            (&raw const info).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_fs_error());
    }
    Ok(())
}

/// Identity and volume of a held root folder, read from its own handle.
/// `hold_root` already refused anything but a fixed local drive.
fn root_facts(root: &Handle) -> Result<RootFacts, FsError> {
    Ok(RootFacts {
        identity: identity(root)?,
        ntfs: volume_is_ntfs(root)?,
        local_fixed: true,
    })
}

/// `true` when the volume holding `handle` reports exactly `NTFS`.
pub(super) fn volume_is_ntfs(handle: &Handle) -> Result<bool, FsError> {
    let mut name = [0u16; 32];
    // SAFETY: the handle is valid; `name` is a writable buffer of the stated
    // length in characters; every other output is optional and passed null.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            handle.0,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    if ok == 0 {
        return Err(last_fs_error());
    }
    let len = name
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(name.len());
    Ok(String::from_utf16(&name[..len]).is_ok_and(|fs| fs == "NTFS"))
}

/// Reads from offset 0 until `buffer` is full or the file ends, through a
/// handle opened for synchronous I/O with read-data access.
pub(super) fn read_at_start(file: &Handle, buffer: &mut [u8]) -> Result<usize, FsError> {
    let mut total = 0usize;
    while total < buffer.len() {
        let rest = &mut buffer[total..];
        let wanted = u32::try_from(rest.len()).unwrap_or(u32::MAX);
        let offset = u64::try_from(total).map_err(|_| FsError::Other)?;
        let mut overlapped = OVERLAPPED::default();
        overlapped.Anonymous.Anonymous.Offset = offset as u32;
        overlapped.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
        let mut read = 0u32;
        // SAFETY: the handle is valid and synchronous; `rest` is writable for
        // `wanted` bytes; `overlapped` only carries the offset and lives for
        // the whole (synchronous) call; `read` receives the byte count.
        let ok = unsafe {
            ReadFile(
                file.0,
                rest.as_mut_ptr(),
                wanted,
                &raw mut read,
                &raw mut overlapped,
            )
        };
        if ok == 0 {
            // Reading at or past the end of the file reports EOF.
            if last_error_is_eof() {
                break;
            }
            return Err(last_fs_error());
        }
        if read == 0 {
            break;
        }
        total += read as usize;
    }
    Ok(total)
}

fn last_error_is_eof() -> bool {
    // SAFETY: reads the calling thread's last-error value.
    unsafe { GetLastError() == ERROR_HANDLE_EOF }
}

pub(super) fn free_space(path: &str) -> Option<u64> {
    validate_root(path).ok()?;
    let letter = char::from(*path.as_bytes().first()?).to_ascii_uppercase();
    let wide = to_wide(&format!("{letter}:\\"));
    let mut available = 0u64;
    // SAFETY: `wide` is NUL-terminated and outlives the call; `available` is a
    // valid out-pointer and the other outputs are optional (null).
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(test)]
mod tests;
