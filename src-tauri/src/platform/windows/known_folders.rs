//! Known folders resolved with `SHGetKnownFolderPath`, which reads the user's
//! shell configuration instead of environment variables (that any parent
//! process can change). Only drive-absolute results are accepted: a folder
//! redirected to a network share is treated as unavailable.

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_LocalAppData,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_ProgramData,
    FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_RoamingAppData, FOLDERID_SkyDrive,
    FOLDERID_System, FOLDERID_Videos, FOLDERID_Windows, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows_sys::core::{GUID, PWSTR};

use crate::safety::{ProtectedRoots, join, validate_root};
use crate::scanner::KnownBase;

/// Upper bound when reading the returned string, in UTF-16 units.
const MAX_PATH_UNITS: usize = 32_768;
/// Must match `identifier` in `tauri.conf.json`: the app's own data folders.
pub(super) const APP_IDENTIFIER: &str = "com.woden.cleaner";

pub fn base(base: KnownBase) -> Option<String> {
    let id = match base {
        KnownBase::LocalAppData => &FOLDERID_LocalAppData,
        KnownBase::ProgramData => &FOLDERID_ProgramData,
        KnownBase::Windows => &FOLDERID_Windows,
    };
    known_folder(id)
}

pub fn protected_roots() -> ProtectedRoots {
    let resolve =
        |ids: &[&GUID]| -> Vec<String> { ids.iter().filter_map(|id| known_folder(id)).collect() };
    let exact = resolve(&[
        &FOLDERID_Profile,
        &FOLDERID_LocalAppData,
        &FOLDERID_RoamingAppData,
        &FOLDERID_ProgramData,
        &FOLDERID_Windows,
    ]);
    let mut subtree = resolve(&[
        &FOLDERID_Documents,
        &FOLDERID_Desktop,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
        &FOLDERID_SkyDrive,
        &FOLDERID_ProgramFiles,
        &FOLDERID_ProgramFilesX86,
        &FOLDERID_System,
    ]);
    for app_base in [&FOLDERID_LocalAppData, &FOLDERID_RoamingAppData] {
        if let Some(folder) = known_folder(app_base) {
            subtree.push(join(&folder, APP_IDENTIFIER));
        }
    }
    ProtectedRoots::new(exact, subtree)
}

fn known_folder(id: &GUID) -> Option<String> {
    let mut raw: PWSTR = std::ptr::null_mut();
    // SAFETY: `id` points to a valid GUID; a null token means the current user;
    // `raw` is a valid out-pointer that receives a CoTaskMem-allocated string.
    let result =
        unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, std::ptr::null_mut(), &mut raw) };
    let path = if result >= 0 && !raw.is_null() {
        // SAFETY: on success `raw` is a NUL-terminated UTF-16 string owned by us
        // until freed below; reading stops at the terminator or the bound.
        unsafe { read_terminated(raw) }
    } else {
        None
    };
    // SAFETY: `raw` is null or was allocated by the shell; both are accepted by
    // `CoTaskMemFree`, and the documentation requires freeing it even on failure.
    unsafe { CoTaskMemFree(raw.cast()) };
    path.filter(|path| validate_root(path).is_ok())
}

/// # Safety
/// `raw` must point to a readable, NUL-terminated UTF-16 string.
unsafe fn read_terminated(raw: PWSTR) -> Option<String> {
    let mut len = 0;
    // SAFETY: guaranteed by the caller; `len` never passes the terminator.
    while len < MAX_PATH_UNITS && unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    if len == MAX_PATH_UNITS {
        return None;
    }
    // SAFETY: the first `len` units were just read and are initialized.
    let units = unsafe { std::slice::from_raw_parts(raw, len) };
    String::from_utf16(units).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_the_scan_bases_as_drive_absolute_paths() {
        for kind in [
            KnownBase::LocalAppData,
            KnownBase::ProgramData,
            KnownBase::Windows,
        ] {
            let path = base(kind).expect("known folder");
            assert_eq!(validate_root(&path), Ok(()), "{path}");
        }
    }

    #[test]
    fn protects_the_profile_and_personal_folders() {
        let roots = protected_roots();
        let profile = known_folder(&FOLDERID_Profile).expect("profile");
        let documents = known_folder(&FOLDERID_Documents).expect("documents");
        let local = base(KnownBase::LocalAppData).expect("local");
        assert!(roots.contains(&profile));
        assert!(roots.contains(&join(&documents, "x.docx")));
        assert!(roots.contains(&local));
        assert!(!roots.contains(&join(&local, "Temp")));
        assert!(roots.contains(&join(&join(&local, APP_IDENTIFIER), "EBWebView")));
    }
}
