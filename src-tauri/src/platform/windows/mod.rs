//! Win32 adapters for the read-only system information and the scan engine.
//! Every `unsafe` block in the crate lives under `platform/` with its
//! `// SAFETY:` justification.
//!
//! Only query APIs are used on user data: no process is spawned and no
//! administrator rights are needed. Directory enumeration happens in `scan`,
//! inside the authorized roots, and in `journal_store`, inside the app's own
//! journal folder. The only writes are the app's own journal records,
//! acknowledgements and instance lock (`journal_store`). The single
//! destructive call (`cleanup`, same-handle deletion) is reachable only with
//! a `DestructivePermit`, which production builds cannot create.

mod cleanup;
#[cfg(test)]
mod fixture;
mod journal_store;
mod known_folders;
mod machine;
mod registry;
mod scan;
mod volumes;
mod wide;

pub use cleanup::WindowsCleanupPlatform;
pub use journal_store::{JournalStore, StoreError};
pub use scan::WindowsScanPlatform;

#[cfg(test)]
pub(crate) use fixture::FixtureDir;

use windows_sys::Win32::Foundation::GetLastError;

use crate::system::{ProbeError, RawCpu, RawDrive, RawMemory, RawOs, SystemProbe};

/// Reads the real machine through Win32.
pub struct WindowsProbe;

impl SystemProbe for WindowsProbe {
    fn os(&self) -> Result<RawOs, ProbeError> {
        machine::os()
    }

    fn cpu(&self) -> Result<RawCpu, ProbeError> {
        machine::cpu()
    }

    fn memory(&self) -> Result<RawMemory, ProbeError> {
        machine::memory()
    }

    fn device_name(&self) -> Result<String, ProbeError> {
        machine::device_name()
    }

    fn drives(&self) -> Result<Vec<RawDrive>, ProbeError> {
        volumes::drives()
    }
}

/// Last Win32 error of the calling thread, for diagnostics only.
fn last_error() -> Option<u32> {
    // SAFETY: `GetLastError` has no preconditions and only reads thread-local state.
    Some(unsafe { GetLastError() })
}

fn failure(operation: &'static str) -> ProbeError {
    ProbeError {
        operation,
        code: last_error(),
    }
}
