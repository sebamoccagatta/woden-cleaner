//! Read-only system information: OS, CPU, memory, device name and local
//! volumes. Domain logic is independent of Tauri and of the real machine; the
//! Windows readings live behind [`SystemProbe`] in `platform::windows`.

mod collect;
mod models;
mod usage;

pub use collect::{ProbeError, RawCpu, RawDrive, RawMemory, RawOs, SystemProbe, collect};
pub use models::SystemOverview;
pub use usage::MAX_SAFE_BYTES;
