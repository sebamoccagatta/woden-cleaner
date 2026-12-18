//! Serializable system-information models. Mirrored by
//! `src/shared/ipc/system.ts`: keep both files in sync.
//!
//! Rules: sizes are bytes (`u64` never exceeding 2^53 - 1 so JavaScript reads
//! them exactly), unknown values are `None`/`null` (never zero), and nothing
//! here is a path.

use serde::Serialize;

/// Sections of the overview, used to report which ones could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    Os,
    Cpu,
    Memory,
    Device,
    Storage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Architecture {
    X64,
    Arm64,
    X86,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OsInfo {
    /// "Windows 11", "Windows 10"…
    pub name: String,
    /// "Home", "Pro"… `None` when the edition code is not one we recognize.
    pub edition: Option<String>,
    /// `major.minor.build`, e.g. "10.0.26100".
    pub version: String,
    /// Feature release as Windows shows it, e.g. "24H2".
    pub release: Option<String>,
    pub build: u32,
    /// Architecture of the machine, not of this process.
    pub architecture: Architecture,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuInfo {
    pub model: Option<String>,
    pub physical_cores: Option<u32>,
    pub logical_processors: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInfo {
    /// Physical memory Windows can use (`GlobalMemoryStatusEx`).
    pub usable_bytes: u64,
    pub available_bytes: u64,
    /// `usable - available`.
    pub used_bytes: u64,
    /// Over the usable memory, 0–100, one decimal.
    pub used_percent: f64,
    /// RAM physically installed, from the firmware tables
    /// (`GetPhysicallyInstalledSystemMemory`). `None` if unknown or inconsistent.
    pub installed_bytes: Option<u64>,
    /// `installed - usable`: reserved by hardware and firmware (graphics,
    /// devices, firmware…). Only present when `installed_bytes` is.
    pub reserved_bytes: Option<u64>,
}

/// Space as `GetDiskFreeSpaceExW` reports it **for the current user**. With
/// disk quotas, `total_bytes` is the user's limit, not the size of the volume;
/// without quotas both are the same.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    /// Capacity accessible to the user.
    pub total_bytes: u64,
    /// `total - available`, same (user) scope.
    pub used_bytes: u64,
    /// Free space the user can still write.
    pub available_bytes: u64,
    /// Occupancy in the user's scope, 0–100, one decimal. Not a health indicator.
    pub used_percent: f64,
    /// Free space of the whole volume, regardless of quotas. Informative only:
    /// never combined with the user-scoped figures.
    pub volume_free_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageKind {
    Ssd,
    Hdd,
    /// Could not be determined reliably (virtual, removable, spanned…).
    Unknown,
}

/// A local **volume** (what Windows assigns a letter to), not a physical disk.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveInfo {
    /// Opaque and stable while the volume exists; for display keys only.
    pub id: String,
    /// "C:".
    pub letter: String,
    pub label: Option<String>,
    pub file_system: Option<String>,
    /// `None` when the volume answered but its size could not be read or
    /// was inconsistent.
    pub capacity: Option<Capacity>,
    pub is_system: bool,
    pub is_removable: bool,
    pub storage_kind: StorageKind,
    /// Physical disk number when the volume lives on exactly one disk.
    pub disk_number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    pub drives: Vec<DriveInfo>,
}

/// Everything the dashboard needs. A `None` section is "not available", and
/// `unavailable` lists them so the UI can say so instead of showing zeros.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverview {
    pub os: Option<OsInfo>,
    pub cpu: Option<CpuInfo>,
    pub memory: Option<MemoryInfo>,
    pub device_name: Option<String>,
    pub storage: Option<StorageInfo>,
    pub unavailable: Vec<Section>,
}
