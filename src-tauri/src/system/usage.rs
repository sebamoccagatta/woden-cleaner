//! Pure space arithmetic. No I/O, so every edge case is testable.

use super::models::{Capacity, MemoryInfo};

/// Largest integer JavaScript represents exactly (2^53 - 1). Bigger byte
/// counts would silently lose precision across IPC, so they are rejected.
pub const MAX_SAFE_BYTES: u64 = (1 << 53) - 1;

/// Occupancy in percent with one decimal. `None` for a zero total or for
/// `used > total` instead of a made-up number.
pub fn used_percent(used: u64, total: u64) -> Option<f64> {
    if total == 0 || used > total {
        return None;
    }
    let tenths = (u128::from(used) * 1000 + u128::from(total) / 2) / u128::from(total);
    Some(tenths as f64 / 10.0)
}

/// `(total, used, available, percent)` when the pair is coherent.
fn figures(total: u64, available: u64) -> Option<(u64, u64, u64, f64)> {
    if total == 0 || total > MAX_SAFE_BYTES || available > total {
        return None;
    }
    let used = total - available;
    Some((total, used, available, used_percent(used, total)?))
}

/// User-scoped capacity from `GetDiskFreeSpaceExW`: `total` and `available`
/// are both "for the calling user", so `used` never mixes scopes.
/// `volume_free` (whole volume) is kept apart and dropped if it contradicts
/// the user figures (a user cannot have more free space than the volume).
pub fn capacity(total: u64, available: u64, volume_free: Option<u64>) -> Option<Capacity> {
    let (total_bytes, used_bytes, available_bytes, used_percent) = figures(total, available)?;
    Some(Capacity {
        total_bytes,
        used_bytes,
        available_bytes,
        used_percent,
        volume_free_bytes: volume_free.filter(|free| *free >= available && *free <= MAX_SAFE_BYTES),
    })
}

/// `usable` and `available` come from `GlobalMemoryStatusEx`; `installed_kib`
/// from `GetPhysicallyInstalledSystemMemory`, in KiB. Installed memory below
/// the usable amount is impossible, so it is discarded rather than trusted.
pub fn memory(usable: u64, available: u64, installed_kib: Option<u64>) -> Option<MemoryInfo> {
    let (usable_bytes, used_bytes, available_bytes, used_percent) = figures(usable, available)?;
    let installed_bytes = installed_kib
        .and_then(|kib| kib.checked_mul(1024))
        .filter(|bytes| *bytes >= usable_bytes && *bytes <= MAX_SAFE_BYTES);

    Some(MemoryInfo {
        usable_bytes,
        available_bytes,
        used_bytes,
        used_percent,
        installed_bytes,
        reserved_bytes: installed_bytes.map(|installed| installed - usable_bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;
    const KIB_PER_GIB: u64 = 1 << 20;

    #[test]
    fn computes_used_space_and_percentage() {
        let c = capacity(500 * GIB, 125 * GIB, Some(125 * GIB)).expect("coherent");
        assert_eq!(c.used_bytes, 375 * GIB);
        assert_eq!(c.available_bytes, 125 * GIB);
        assert_eq!(c.used_percent, 75.0);
        assert_eq!(c.volume_free_bytes, Some(125 * GIB));
    }

    #[test]
    fn used_space_stays_in_the_user_scope_under_quotas() {
        // Quota of 100 GiB on a volume with 400 GiB free: the user has 30 GiB left.
        let c = capacity(100 * GIB, 30 * GIB, Some(400 * GIB)).expect("coherent");
        assert_eq!(c.total_bytes, 100 * GIB);
        assert_eq!(c.used_bytes, 70 * GIB);
        assert_eq!(c.used_percent, 70.0);
        assert_eq!(c.volume_free_bytes, Some(400 * GIB));
    }

    #[test]
    fn volume_free_space_below_the_user_free_space_is_discarded() {
        let c = capacity(100 * GIB, 30 * GIB, Some(10 * GIB)).expect("user figures stay");
        assert_eq!(c.volume_free_bytes, None);
        assert_eq!(c.used_bytes, 70 * GIB);
        assert_eq!(
            capacity(GIB, 0, None).expect("unknown").volume_free_bytes,
            None
        );
        assert_eq!(
            capacity(GIB, 0, Some(MAX_SAFE_BYTES + 1))
                .expect("too big")
                .volume_free_bytes,
            None
        );
    }

    #[test]
    fn rounds_percentage_to_one_decimal() {
        assert_eq!(used_percent(1, 3), Some(33.3));
        assert_eq!(used_percent(2, 3), Some(66.7));
        assert_eq!(used_percent(1, 1000), Some(0.1));
    }

    #[test]
    fn handles_empty_and_full_volumes() {
        assert_eq!(capacity(GIB, GIB, None).expect("empty").used_percent, 0.0);
        assert_eq!(capacity(GIB, 0, None).expect("full").used_percent, 100.0);
    }

    #[test]
    fn zero_capacity_is_unknown_not_zero_percent() {
        assert_eq!(used_percent(0, 0), None);
        assert_eq!(capacity(0, 0, Some(0)), None);
        assert_eq!(memory(0, 0, Some(0)), None);
    }

    #[test]
    fn inconsistent_data_is_rejected() {
        assert_eq!(capacity(GIB, GIB + 1, None), None);
        assert_eq!(used_percent(11, 10), None);
        assert_eq!(memory(GIB, 2 * GIB, None), None);
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        assert_eq!(used_percent(u64::MAX, u64::MAX), Some(100.0));
        assert_eq!(used_percent(u64::MAX - 1, u64::MAX), Some(100.0));
        assert_eq!(used_percent(0, u64::MAX), Some(0.0));
        let m = memory(GIB, 0, Some(u64::MAX)).expect("usable is fine");
        assert_eq!(m.installed_bytes, None);
    }

    #[test]
    fn sizes_that_javascript_cannot_represent_are_rejected() {
        assert!(capacity(MAX_SAFE_BYTES, 0, None).is_some());
        assert_eq!(capacity(MAX_SAFE_BYTES + 1, 0, None), None);
        assert_eq!(capacity(u64::MAX, 0, None), None);
    }

    #[test]
    fn memory_percentage_is_over_usable_memory() {
        let m = memory(16 * GIB, 4 * GIB, None).expect("coherent");
        assert_eq!(m.usable_bytes, 16 * GIB);
        assert_eq!(m.used_bytes, 12 * GIB);
        assert_eq!(m.used_percent, 75.0);
        assert_eq!(m.installed_bytes, None);
        assert_eq!(m.reserved_bytes, None);
    }

    #[test]
    fn installed_memory_and_the_reserved_part_are_reported_apart() {
        let usable = 28 * GIB;
        let m = memory(usable, 7 * GIB, Some(32 * KIB_PER_GIB)).expect("coherent");
        assert_eq!(m.installed_bytes, Some(32 * GIB));
        assert_eq!(m.reserved_bytes, Some(4 * GIB));
        // The percentage ignores the reserved part.
        assert_eq!(m.used_percent, 75.0);
    }

    #[test]
    fn installed_equal_to_usable_reserves_nothing() {
        let m = memory(16 * GIB, 8 * GIB, Some(16 * KIB_PER_GIB)).expect("coherent");
        assert_eq!(m.reserved_bytes, Some(0));
    }

    #[test]
    fn installed_below_usable_is_inconsistent_and_dropped() {
        let m = memory(16 * GIB, 8 * GIB, Some(8 * KIB_PER_GIB)).expect("usable still valid");
        assert_eq!(m.installed_bytes, None);
        assert_eq!(m.reserved_bytes, None);
        assert_eq!(m.usable_bytes, 16 * GIB);
    }
}
