//! OS, processor, memory and device name readings.

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::SystemInformation::{
    ComputerNameDnsHostname, GetComputerNameExW, GetLogicalProcessorInformationEx,
    GetNativeSystemInfo, GetPhysicallyInstalledSystemMemory, GetProductInfo, GlobalMemoryStatusEx,
    MEMORYSTATUSEX, OSVERSIONINFOW, RelationProcessorCore, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::GetActiveProcessorCount;

use super::failure;
use super::registry::read_local_machine_string;
use super::wide::from_wide;
use crate::system::{ProbeError, RawCpu, RawMemory, RawOs};

const ALL_PROCESSOR_GROUPS: u16 = 0xFFFF;
const CURRENT_VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const CPU_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

pub fn os() -> Result<RawOs, ProbeError> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid, writable OSVERSIONINFOW with its size field set,
    // which is all `RtlGetVersion` requires. It never fails for this structure.
    let status = unsafe { RtlGetVersion(&mut info) };
    if status != 0 {
        return Err(ProbeError {
            operation: "RtlGetVersion",
            code: u32::try_from(status).ok(),
        });
    }

    let mut product_type = 0u32;
    // SAFETY: `product_type` is a valid, writable u32 for the duration of the call.
    let has_product = unsafe {
        GetProductInfo(
            info.dwMajorVersion,
            info.dwMinorVersion,
            0,
            0,
            &mut product_type,
        )
    } != 0;

    let mut system = SYSTEM_INFO::default();
    // SAFETY: `system` is a valid, writable SYSTEM_INFO; the call cannot fail.
    unsafe { GetNativeSystemInfo(&mut system) };
    // SAFETY: the anonymous union is always initialised by `GetNativeSystemInfo`, and
    // `wProcessorArchitecture` is plain data valid for any bit pattern.
    let architecture = unsafe { system.Anonymous.Anonymous.wProcessorArchitecture };

    Ok(RawOs {
        major: info.dwMajorVersion,
        minor: info.dwMinorVersion,
        build: info.dwBuildNumber,
        product_type: has_product.then_some(product_type),
        architecture_code: Some(architecture),
        release: read_local_machine_string(CURRENT_VERSION_KEY, "DisplayVersion"),
    })
}

pub fn memory() -> Result<RawMemory, ProbeError> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a valid, writable MEMORYSTATUSEX with `dwLength` set.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(failure("GlobalMemoryStatusEx"));
    }
    Ok(RawMemory {
        usable_bytes: status.ullTotalPhys,
        available_bytes: status.ullAvailPhys,
        installed_kib: installed_memory_kib(),
    })
}

/// Installed RAM in KiB as the SMBIOS tables report it. Fails on machines with
/// missing or malformed tables (some virtual machines): then it is unknown.
fn installed_memory_kib() -> Option<u64> {
    let mut kib = 0u64;
    // SAFETY: `kib` is a valid, writable u64 for the duration of the call.
    let ok = unsafe { GetPhysicallyInstalledSystemMemory(&mut kib) };
    (ok != 0 && kib > 0).then_some(kib)
}

pub fn device_name() -> Result<String, ProbeError> {
    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    // SAFETY: `buffer` is writable for `size` UTF-16 units and `size` is a valid in/out length.
    let ok = unsafe { GetComputerNameExW(ComputerNameDnsHostname, buffer.as_mut_ptr(), &mut size) };
    if ok == 0 {
        return Err(failure("GetComputerNameExW"));
    }
    Ok(from_wide(&buffer))
}

pub fn cpu() -> Result<RawCpu, ProbeError> {
    // SAFETY: no preconditions; returns 0 on failure.
    let logical = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };

    Ok(RawCpu {
        model: read_local_machine_string(CPU_KEY, "ProcessorNameString"),
        physical_cores: physical_core_count(),
        logical_processors: (logical > 0).then_some(logical),
    })
}

fn physical_core_count() -> Option<u32> {
    let mut length = 0u32;
    // SAFETY: a null buffer with zero length is the documented way to ask for the required size.
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut length)
    };
    if length == 0 {
        return None;
    }

    // u64 elements keep the buffer 8-byte aligned, as the records require.
    let mut buffer = vec![0u64; (length as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buffer` is writable for at least `length` bytes and suitably aligned.
    let ok = unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            buffer.as_mut_ptr().cast(),
            &mut length,
        )
    };
    if ok == 0 {
        return None;
    }

    // SAFETY: `buffer` owns at least `length` initialised bytes; any bit pattern is a valid u8.
    let bytes =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length as usize) };
    Some(count_core_records(bytes)).filter(|count| *count > 0)
}

/// Counts `RelationProcessorCore` records in a `GetLogicalProcessorInformationEx` buffer.
/// Each record starts with `Relationship: i32` and `Size: u32`; the rest is skipped.
fn count_core_records(buffer: &[u8]) -> u32 {
    let mut offset = 0usize;
    let mut cores = 0u32;
    while let Some(header) = buffer.get(offset..offset + 8) {
        let relationship = i32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if size < 8 {
            break;
        }
        if relationship == RelationProcessorCore {
            cores += 1;
        }
        offset += size;
    }
    cores
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(relationship: i32, size: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(relationship.to_le_bytes());
        bytes.extend(size.to_le_bytes());
        bytes.resize(size as usize, 0);
        bytes
    }

    #[test]
    fn counts_only_core_records() {
        let mut buffer = record(RelationProcessorCore, 48);
        buffer.extend(record(RelationProcessorCore, 48));
        buffer.extend(record(RelationProcessorCore + 1, 32));
        assert_eq!(count_core_records(&buffer), 2);
    }

    #[test]
    fn stops_on_a_truncated_or_zero_sized_record() {
        assert_eq!(count_core_records(&[]), 0);
        assert_eq!(count_core_records(&[1, 2, 3]), 0);
        let mut zero_sized = record(RelationProcessorCore, 16);
        zero_sized[4..8].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(count_core_records(&zero_sized), 0);
    }
}
