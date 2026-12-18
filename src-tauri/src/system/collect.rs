//! Turns raw readings into the public overview. The OS is reached only through
//! [`SystemProbe`], so all of this logic is testable with a fake probe and
//! never depends on the machine running the tests.

use std::collections::HashSet;

use super::models::{
    Architecture, CpuInfo, DriveInfo, OsInfo, Section, StorageInfo, StorageKind, SystemOverview,
};
use super::usage;

/// A read that failed. Internal only: it is never serialized to the frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeError {
    pub operation: &'static str,
    pub code: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawOs {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    /// Product type from `GetProductInfo`.
    pub product_type: Option<u32>,
    /// `PROCESSOR_ARCHITECTURE_*` of the machine.
    pub architecture_code: Option<u16>,
    pub release: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawCpu {
    pub model: Option<String>,
    pub physical_cores: Option<u32>,
    pub logical_processors: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawMemory {
    /// Usable by Windows, from `GlobalMemoryStatusEx`.
    pub usable_bytes: u64,
    pub available_bytes: u64,
    /// Installed RAM in KiB, from `GetPhysicallyInstalledSystemMemory`.
    pub installed_kib: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawDrive {
    pub letter: char,
    /// GUID of the volume, used only to avoid listing one volume twice. Never
    /// sent to the frontend.
    pub volume_guid: Option<String>,
    pub label: Option<String>,
    pub file_system: Option<String>,
    /// Capacity accessible to the current user (`GetDiskFreeSpaceExW`).
    pub total_bytes: Option<u64>,
    /// Free space available to the current user.
    pub available_bytes: Option<u64>,
    /// Free space of the whole volume, regardless of quotas.
    pub volume_free_bytes: Option<u64>,
    pub is_system: bool,
    pub is_removable: bool,
    /// `Some(true)` for rotating media, `Some(false)` for solid state.
    pub seek_penalty: Option<bool>,
    pub disk_number: Option<u32>,
}

/// Read-only access to the machine. The Windows implementation lives in
/// `platform::windows`.
pub trait SystemProbe {
    fn os(&self) -> Result<RawOs, ProbeError>;
    fn cpu(&self) -> Result<RawCpu, ProbeError>;
    fn memory(&self) -> Result<RawMemory, ProbeError>;
    fn device_name(&self) -> Result<String, ProbeError>;
    fn drives(&self) -> Result<Vec<RawDrive>, ProbeError>;
}

// Product types from `GetProductInfo` that map to an edition users recognize.
const EDITIONS: &[(u32, &str)] = &[
    (0x62, "Home"),
    (0x63, "Home"),
    (0x64, "Home"),
    (0x65, "Home"),
    (0x30, "Pro"),
    (0x31, "Pro"),
    (0xA1, "Pro for Workstations"),
    (0xA2, "Pro for Workstations"),
    (0xA4, "Pro Education"),
    (0xA5, "Pro Education"),
    (0x04, "Enterprise"),
    (0x1B, "Enterprise"),
    (0x7D, "Enterprise LTSC"),
    (0x79, "Education"),
    (0x7A, "Education"),
];

const PROCESSOR_ARCHITECTURE_INTEL: u16 = 0;
const PROCESSOR_ARCHITECTURE_AMD64: u16 = 9;
const PROCESSOR_ARCHITECTURE_ARM64: u16 = 12;

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty())
}

pub fn describe_os(raw: RawOs) -> OsInfo {
    let name = match (raw.major, raw.build) {
        (10, build) if build >= 22000 => "Windows 11".to_owned(),
        (10, _) => "Windows 10".to_owned(),
        (major, _) => format!("Windows {major}.{}", raw.minor),
    };
    let edition = raw.product_type.and_then(|code| {
        EDITIONS
            .iter()
            .find(|(known, _)| *known == code)
            .map(|(_, label)| (*label).to_owned())
    });
    let architecture = match raw.architecture_code {
        Some(PROCESSOR_ARCHITECTURE_AMD64) => Architecture::X64,
        Some(PROCESSOR_ARCHITECTURE_ARM64) => Architecture::Arm64,
        Some(PROCESSOR_ARCHITECTURE_INTEL) => Architecture::X86,
        _ => Architecture::Unknown,
    };

    OsInfo {
        name,
        edition,
        version: format!("{}.{}.{}", raw.major, raw.minor, raw.build),
        release: non_empty(raw.release),
        build: raw.build,
        architecture,
    }
}

/// `None` when nothing useful is known. Zero counts and cores exceeding
/// logical processors are treated as unknown, not trusted.
pub fn describe_cpu(raw: RawCpu) -> Option<CpuInfo> {
    let logical = raw.logical_processors.filter(|count| *count > 0);
    let physical = raw
        .physical_cores
        .filter(|count| *count > 0)
        .filter(|count| logical.is_none_or(|logical| *count <= logical));
    let model = non_empty(raw.model);

    if model.is_none() && physical.is_none() && logical.is_none() {
        return None;
    }
    Some(CpuInfo {
        model,
        physical_cores: physical,
        logical_processors: logical,
    })
}

fn describe_drive(raw: RawDrive) -> DriveInfo {
    // The letter is unique after deduplication and reveals nothing new; the
    // volume GUID is a persistent machine identifier the UI does not need.
    let id = format!("drive-{}", raw.letter.to_ascii_lowercase());
    // Removable media and spanned volumes are not classified: the answer
    // would not be reliable.
    let storage_kind = match (raw.is_removable, raw.seek_penalty) {
        (false, Some(true)) => StorageKind::Hdd,
        (false, Some(false)) => StorageKind::Ssd,
        _ => StorageKind::Unknown,
    };
    let capacity = match (raw.total_bytes, raw.available_bytes) {
        (Some(total), Some(available)) => usage::capacity(total, available, raw.volume_free_bytes),
        _ => None,
    };

    DriveInfo {
        id,
        letter: format!("{}:", raw.letter.to_ascii_uppercase()),
        label: non_empty(raw.label),
        file_system: non_empty(raw.file_system),
        capacity,
        is_system: raw.is_system,
        is_removable: raw.is_removable,
        storage_kind,
        disk_number: raw.disk_number,
    }
}

/// Maps volumes, listing each real volume once even if it is reachable from
/// several letters, ordered by letter.
pub fn describe_drives(mut raw: Vec<RawDrive>) -> Vec<DriveInfo> {
    raw.sort_by_key(|drive| drive.letter.to_ascii_uppercase());
    let mut seen = HashSet::new();
    raw.into_iter()
        .filter(|drive| match &drive.volume_guid {
            Some(guid) => seen.insert(guid.to_ascii_lowercase()),
            None => true,
        })
        .map(describe_drive)
        .collect()
}

pub fn collect(probe: &dyn SystemProbe) -> SystemOverview {
    let os = probe.os().ok().map(describe_os);
    let cpu = probe.cpu().ok().and_then(describe_cpu);
    let memory = probe
        .memory()
        .ok()
        .and_then(|raw| usage::memory(raw.usable_bytes, raw.available_bytes, raw.installed_kib));
    let device_name = probe
        .device_name()
        .ok()
        .and_then(|name| non_empty(Some(name)));
    let storage = probe.drives().ok().map(|drives| StorageInfo {
        drives: describe_drives(drives),
    });

    let unavailable = [
        (os.is_none(), Section::Os),
        (cpu.is_none(), Section::Cpu),
        (memory.is_none(), Section::Memory),
        (device_name.is_none(), Section::Device),
        (storage.is_none(), Section::Storage),
    ]
    .into_iter()
    .filter_map(|(missing, section)| missing.then_some(section))
    .collect();

    SystemOverview {
        os,
        cpu,
        memory,
        device_name,
        storage,
        unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn err(operation: &'static str) -> ProbeError {
        ProbeError {
            operation,
            code: Some(5),
        }
    }

    fn drive(letter: char) -> RawDrive {
        RawDrive {
            letter,
            volume_guid: Some(format!("guid-{letter}")),
            label: Some("Datos".to_owned()),
            file_system: Some("NTFS".to_owned()),
            total_bytes: Some(500 * GIB),
            available_bytes: Some(100 * GIB),
            volume_free_bytes: Some(100 * GIB),
            is_system: false,
            is_removable: false,
            seek_penalty: Some(false),
            disk_number: Some(0),
        }
    }

    struct FakeProbe {
        os: Result<RawOs, ProbeError>,
        cpu: Result<RawCpu, ProbeError>,
        memory: Result<RawMemory, ProbeError>,
        device: Result<String, ProbeError>,
        drives: Result<Vec<RawDrive>, ProbeError>,
    }

    impl FakeProbe {
        fn healthy() -> Self {
            Self {
                os: Ok(RawOs {
                    major: 10,
                    minor: 0,
                    build: 26100,
                    product_type: Some(0x30),
                    architecture_code: Some(PROCESSOR_ARCHITECTURE_AMD64),
                    release: Some("24H2".to_owned()),
                }),
                cpu: Ok(RawCpu {
                    model: Some("  Test   CPU  @ 3.0GHz ".to_owned()),
                    physical_cores: Some(6),
                    logical_processors: Some(12),
                }),
                memory: Ok(RawMemory {
                    usable_bytes: 16 * GIB,
                    available_bytes: 4 * GIB,
                    installed_kib: Some(16 << 20),
                }),
                device: Ok("TEST-PC".to_owned()),
                drives: Ok(vec![drive('C'), drive('D')]),
            }
        }
    }

    impl SystemProbe for FakeProbe {
        fn os(&self) -> Result<RawOs, ProbeError> {
            self.os.clone()
        }
        fn cpu(&self) -> Result<RawCpu, ProbeError> {
            self.cpu.clone()
        }
        fn memory(&self) -> Result<RawMemory, ProbeError> {
            self.memory.clone()
        }
        fn device_name(&self) -> Result<String, ProbeError> {
            self.device.clone()
        }
        fn drives(&self) -> Result<Vec<RawDrive>, ProbeError> {
            self.drives.clone()
        }
    }

    #[test]
    fn collects_a_complete_overview() {
        let overview = collect(&FakeProbe::healthy());
        assert!(overview.unavailable.is_empty());

        let os = overview.os.expect("os");
        assert_eq!(os.name, "Windows 11");
        assert_eq!(os.edition.as_deref(), Some("Pro"));
        assert_eq!(os.version, "10.0.26100");
        assert_eq!(os.release.as_deref(), Some("24H2"));
        assert_eq!(os.architecture, Architecture::X64);

        let cpu = overview.cpu.expect("cpu");
        assert_eq!(cpu.model.as_deref(), Some("Test CPU @ 3.0GHz"));
        assert_eq!(cpu.physical_cores, Some(6));
        assert_eq!(cpu.logical_processors, Some(12));

        assert_eq!(overview.memory.expect("memory").used_bytes, 12 * GIB);
        assert_eq!(overview.device_name.as_deref(), Some("TEST-PC"));
        assert_eq!(overview.storage.expect("storage").drives.len(), 2);
    }

    #[test]
    fn a_failing_section_does_not_hide_the_others() {
        let mut probe = FakeProbe::healthy();
        probe.memory = Err(err("memory"));
        probe.drives = Err(err("drives"));

        let overview = collect(&probe);
        assert!(overview.memory.is_none());
        assert!(overview.storage.is_none());
        assert!(overview.os.is_some() && overview.cpu.is_some());
        assert_eq!(
            overview.unavailable,
            vec![Section::Memory, Section::Storage]
        );
    }

    #[test]
    fn every_section_can_be_unavailable_at_once() {
        let probe = FakeProbe {
            os: Err(err("os")),
            cpu: Err(err("cpu")),
            memory: Err(err("memory")),
            device: Err(err("device")),
            drives: Err(err("drives")),
        };
        let overview = collect(&probe);
        assert_eq!(overview.unavailable.len(), 5);
        assert!(overview.os.is_none() && overview.storage.is_none());
    }

    #[test]
    fn an_empty_drive_list_is_a_result_not_an_error() {
        let mut probe = FakeProbe::healthy();
        probe.drives = Ok(vec![]);
        let overview = collect(&probe);
        assert_eq!(overview.storage.expect("storage").drives.len(), 0);
        assert!(overview.unavailable.is_empty());
    }

    #[test]
    fn inconsistent_memory_is_unavailable() {
        let mut probe = FakeProbe::healthy();
        probe.memory = Ok(RawMemory {
            usable_bytes: GIB,
            available_bytes: 2 * GIB,
            installed_kib: None,
        });
        assert!(collect(&probe).memory.is_none());
    }

    #[test]
    fn windows_10_and_11_are_told_apart_by_build() {
        let raw = |build| RawOs {
            major: 10,
            minor: 0,
            build,
            product_type: None,
            architecture_code: None,
            release: None,
        };
        assert_eq!(describe_os(raw(19045)).name, "Windows 10");
        assert_eq!(describe_os(raw(22000)).name, "Windows 11");
        assert_eq!(describe_os(raw(22000)).edition, None);
        assert_eq!(describe_os(raw(22000)).architecture, Architecture::Unknown);
    }

    #[test]
    fn unknown_edition_and_architecture_are_not_guessed() {
        let os = describe_os(RawOs {
            major: 10,
            minor: 0,
            build: 26100,
            product_type: Some(0xFFFF),
            architecture_code: Some(5),
            release: Some("   ".to_owned()),
        });
        assert_eq!(os.edition, None);
        assert_eq!(os.architecture, Architecture::Unknown);
        assert_eq!(os.release, None);
    }

    #[test]
    fn cpu_with_inconsistent_counts_drops_only_the_bad_field() {
        let cpu = describe_cpu(RawCpu {
            model: None,
            physical_cores: Some(16),
            logical_processors: Some(8),
        })
        .expect("logical count is still known");
        assert_eq!(cpu.physical_cores, None);
        assert_eq!(cpu.logical_processors, Some(8));
    }

    #[test]
    fn cpu_without_any_data_is_unavailable() {
        assert_eq!(
            describe_cpu(RawCpu {
                model: Some("  ".to_owned()),
                physical_cores: Some(0),
                logical_processors: Some(0),
            }),
            None
        );
    }

    #[test]
    fn a_volume_reachable_from_two_letters_is_listed_once() {
        let mut alias = drive('E');
        alias.volume_guid = Some("GUID-C".to_owned());
        let drives = describe_drives(vec![alias, drive('C')]);
        assert_eq!(drives.len(), 1);
        assert_eq!(drives[0].letter, "C:");
    }

    #[test]
    fn drives_are_ordered_by_letter_and_ids_are_not_paths() {
        let drives = describe_drives(vec![drive('D'), drive('C')]);
        assert_eq!(drives[0].letter, "C:");
        assert_eq!(drives[1].letter, "D:");
        assert_eq!(drives[0].id, "drive-c");
        assert!(!drives[0].id.contains("guid"));
    }

    #[test]
    fn drives_without_guid_are_not_deduplicated() {
        let mut a = drive('C');
        let mut b = drive('D');
        a.volume_guid = None;
        b.volume_guid = None;
        let drives = describe_drives(vec![a, b]);
        assert_eq!(drives.len(), 2);
        assert_eq!(drives[1].id, "drive-d");
    }

    #[test]
    fn drive_with_unreadable_size_keeps_its_identity_without_capacity() {
        let mut raw = drive('C');
        raw.total_bytes = None;
        raw.label = Some("   ".to_owned());
        let info = describe_drive(raw);
        assert_eq!(info.capacity, None);
        assert_eq!(info.label, None);
        assert_eq!(info.file_system.as_deref(), Some("NTFS"));
    }

    #[test]
    fn drive_with_inconsistent_size_has_no_capacity() {
        let mut raw = drive('C');
        raw.available_bytes = Some(raw.total_bytes.unwrap_or(0) + 1);
        assert_eq!(describe_drive(raw).capacity, None);
    }

    #[test]
    fn storage_kind_is_only_reported_when_reliable() {
        let kind = |removable, penalty| {
            let mut raw = drive('C');
            raw.is_removable = removable;
            raw.seek_penalty = penalty;
            describe_drive(raw).storage_kind
        };
        assert_eq!(kind(false, Some(true)), StorageKind::Hdd);
        assert_eq!(kind(false, Some(false)), StorageKind::Ssd);
        assert_eq!(kind(false, None), StorageKind::Unknown);
        assert_eq!(kind(true, Some(false)), StorageKind::Unknown);
    }

    #[test]
    fn overview_serializes_with_camel_case_and_null_for_unknowns() {
        let mut probe = FakeProbe::healthy();
        probe.cpu = Err(err("cpu"));
        probe.drives = Ok(vec![RawDrive {
            total_bytes: None,
            seek_penalty: None,
            ..drive('C')
        }]);

        let json = serde_json::to_value(collect(&probe)).expect("serializes");
        assert_eq!(json["cpu"], serde_json::Value::Null);
        assert_eq!(json["deviceName"], "TEST-PC");
        assert_eq!(json["unavailable"], serde_json::json!(["cpu"]));
        assert_eq!(json["os"]["architecture"], "x64");
        assert_eq!(json["memory"]["usedPercent"], 75.0);
        assert_eq!(json["memory"]["usableBytes"], 16 * GIB);
        assert_eq!(json["memory"]["installedBytes"], 16 * GIB);
        assert_eq!(json["memory"]["reservedBytes"], 0);
        assert!(json["memory"].get("totalBytes").is_none());
        let drive = &json["storage"]["drives"][0];
        assert_eq!(drive["capacity"], serde_json::Value::Null);
        assert_eq!(drive["fileSystem"], "NTFS");
        assert_eq!(drive["storageKind"], "unknown");
        assert_eq!(drive["isSystem"], false);
        assert!(drive.get("totalBytes").is_none());
        assert_eq!(drive["id"], "drive-c");
        assert!(drive.get("volumeGuid").is_none());

        let mut probe = FakeProbe::healthy();
        probe.memory = Ok(RawMemory {
            usable_bytes: 16 * GIB,
            available_bytes: 4 * GIB,
            installed_kib: None,
        });
        let json = serde_json::to_value(collect(&probe)).expect("serializes");
        assert_eq!(json["memory"]["installedBytes"], serde_json::Value::Null);
        assert_eq!(json["memory"]["reservedBytes"], serde_json::Value::Null);
        let drive = &json["storage"]["drives"][0];
        assert_eq!(drive["capacity"]["volumeFreeBytes"], 100 * GIB);
    }
}
