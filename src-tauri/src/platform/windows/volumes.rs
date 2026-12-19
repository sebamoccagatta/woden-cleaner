//! Local volumes, read through volume-level queries only: nothing is opened for
//! data access and no directory or file is enumerated.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_MORE_DATA, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetLogicalDrives, GetVolumeInformationW, GetVolumeNameForVolumeMountPointW,
    IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING, QueryDosDeviceW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

use super::failure;
use super::wide::{from_wide, to_wide};
use crate::system::{ProbeError, RawDrive};

/// Window of 26 letters, A–Z.
const LETTERS: u8 = 26;
/// Targets of `SUBST` drives start with this prefix.
const SUBST_PREFIX: &str = r"\??\";

/// Closes the wrapped handle when dropped.
struct VolumeHandle(HANDLE);

impl Drop for VolumeHandle {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by `CreateFileW`, is valid, and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

/// Suppresses the "no disk in drive" system dialog for this thread while alive.
struct ErrorModeGuard(Option<u32>);

impl ErrorModeGuard {
    fn new() -> Self {
        let mut previous = 0u32;
        // SAFETY: `previous` is a valid, writable u32; the call only changes this thread's mode.
        let ok = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut previous) };
        Self((ok != 0).then_some(previous))
    }
}

impl Drop for ErrorModeGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            // SAFETY: restores the mode saved in `new`; a null old-mode pointer is allowed.
            unsafe { SetThreadErrorMode(previous, std::ptr::null_mut()) };
        }
    }
}

pub fn drives() -> Result<Vec<RawDrive>, ProbeError> {
    // SAFETY: no preconditions; returns 0 on failure.
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return Err(failure("GetLogicalDrives"));
    }

    let _guard = ErrorModeGuard::new();
    let system_letter = system_drive_letter();

    Ok((0..LETTERS)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| char::from(b'A' + bit))
        .filter_map(|letter| read_drive(letter, system_letter == Some(letter)))
        .collect())
}

fn system_drive_letter() -> Option<char> {
    let mut buffer = [0u16; 260];
    // SAFETY: `buffer` is writable for the stated number of UTF-16 units.
    let written = unsafe { GetSystemWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if written == 0 || written as usize >= buffer.len() {
        return None;
    }
    from_wide(&buffer)
        .chars()
        .next()
        .map(|letter| letter.to_ascii_uppercase())
}

/// `None` skips volumes that are not local storage (network, optical, RAM disk,
/// `SUBST` aliases) and removable drives with no media.
fn read_drive(letter: char, is_system: bool) -> Option<RawDrive> {
    let root = to_wide(&format!("{letter}:\\"));
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    let drive_type = unsafe { GetDriveTypeW(root.as_ptr()) };
    let is_removable = match drive_type {
        DRIVE_FIXED => false,
        DRIVE_REMOVABLE => true,
        _ => return None,
    };
    if is_subst(letter) {
        return None;
    }

    let (label, file_system) = volume_information(&root);
    if is_removable && file_system.is_none() {
        return None;
    }
    let space = space(&root);

    let handle = open_volume(letter);
    let layout = handle.as_ref().map(disk_layout);
    let disk_number = match layout {
        Some(DiskLayout::Single(number)) => Some(number),
        _ => None,
    };
    // A volume spanning several disks has no single answer for seek penalty.
    let seek_penalty = match (&handle, layout) {
        (Some(handle), Some(DiskLayout::Single(_))) => seek_penalty(handle),
        _ => None,
    };

    Some(RawDrive {
        letter,
        volume_guid: volume_guid(&root),
        label,
        file_system,
        total_bytes: space.as_ref().map(|space| space.total),
        available_bytes: space.as_ref().map(|space| space.available),
        volume_free_bytes: space.as_ref().map(|space| space.volume_free),
        is_system,
        is_removable,
        seek_penalty,
        disk_number,
    })
}

pub(super) fn is_subst(letter: char) -> bool {
    let device = to_wide(&format!("{letter}:"));
    let mut target = [0u16; 520];
    // SAFETY: `device` is NUL-terminated and `target` is writable for the stated length.
    let written =
        unsafe { QueryDosDeviceW(device.as_ptr(), target.as_mut_ptr(), target.len() as u32) };
    written != 0 && from_wide(&target).starts_with(SUBST_PREFIX)
}

fn volume_information(root: &[u16]) -> (Option<String>, Option<String>) {
    let mut label = [0u16; 261];
    let mut file_system = [0u16; 261];
    // SAFETY: `root` is NUL-terminated; both buffers are writable for the stated lengths;
    // the optional serial/flags out-parameters may be null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            file_system.as_mut_ptr(),
            file_system.len() as u32,
        )
    };
    if ok == 0 {
        return (None, None);
    }
    (Some(from_wide(&label)), Some(from_wide(&file_system)))
}

/// What `GetDiskFreeSpaceExW` returns. `total` and `available` are scoped to the
/// calling user (quotas apply); `volume_free` is the free space of the whole volume.
/// The physical size of a quota-limited volume is not available from this API.
struct Space {
    total: u64,
    available: u64,
    volume_free: u64,
}

fn space(root: &[u16]) -> Option<Space> {
    let (mut available, mut total, mut volume_free) = (0u64, 0u64, 0u64);
    // SAFETY: `root` is NUL-terminated and the three out-pointers are valid, writable u64s.
    let ok =
        unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut available, &mut total, &mut volume_free) };
    (ok != 0).then_some(Space {
        total,
        available,
        volume_free,
    })
}

/// The `{GUID}` of the volume, which identifies it regardless of how many
/// letters or mount points reach it.
fn volume_guid(root: &[u16]) -> Option<String> {
    let mut name = [0u16; 64];
    // SAFETY: `root` is NUL-terminated and `name` is writable for the stated length.
    let ok = unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32)
    };
    if ok == 0 {
        return None;
    }
    let text = from_wide(&name);
    let start = text.find('{')? + 1;
    let end = text.find('}')?;
    (end > start).then(|| text[start..end].to_owned())
}

/// Query-only handle (no access rights requested): enough for the IOCTLs below
/// and unable to read or write any data.
fn open_volume(letter: char) -> Option<VolumeHandle> {
    let path = to_wide(&format!(r"\\.\{letter}:"));
    // SAFETY: `path` is NUL-terminated; zero desired access means the handle can only be
    // used for metadata queries; security attributes and template are optional (null).
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    (handle != INVALID_HANDLE_VALUE).then_some(VolumeHandle(handle))
}

#[derive(Clone, Copy)]
enum DiskLayout {
    Single(u32),
    Spanned,
    Unknown,
}

fn disk_layout(volume: &VolumeHandle) -> DiskLayout {
    let mut extents = VOLUME_DISK_EXTENTS::default();
    let mut returned = 0u32;
    // SAFETY: `volume.0` is a valid handle; no input buffer is needed; the output buffer is
    // a writable VOLUME_DISK_EXTENTS (room for one extent) of the stated size; `returned` is valid.
    let ok = unsafe {
        DeviceIoControl(
            volume.0,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            std::ptr::null(),
            0,
            (&raw mut extents).cast::<c_void>(),
            size_of::<VOLUME_DISK_EXTENTS>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // SAFETY: `GetLastError` has no preconditions.
        return if unsafe { GetLastError() } == ERROR_MORE_DATA {
            DiskLayout::Spanned
        } else {
            DiskLayout::Unknown
        };
    }
    match extents.NumberOfDiskExtents {
        0 => DiskLayout::Unknown,
        1 => DiskLayout::Single(extents.Extents[0].DiskNumber),
        _ => DiskLayout::Spanned,
    }
}

/// `Some(true)` for rotating media, `Some(false)` for solid state, `None` if the device does not say.
fn seek_penalty(volume: &VolumeHandle) -> Option<bool> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut descriptor = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut returned = 0u32;
    // SAFETY: `volume.0` is a valid handle; the input is a fully initialised query of the
    // stated size; the output is a writable descriptor of the stated size; `returned` is valid.
    let ok = unsafe {
        DeviceIoControl(
            volume.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast::<c_void>(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&raw mut descriptor).cast::<c_void>(),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    (ok != 0 && returned as usize >= size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>())
        .then_some(descriptor.IncursSeekPenalty)
}
