const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

/**
 * Formats a byte count with binary steps (1 KB = 1024 B), the convention
 * Windows uses in Explorer. Returns `null` for values that are not a finite,
 * non-negative number so callers show "no data" instead of a wrong figure.
 */
export function formatBytes(bytes: number, fractionDigits = 1): string | null {
  if (!Number.isFinite(bytes) || bytes < 0) return null;

  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }

  const digits = unit === 0 ? 0 : fractionDigits;
  return `${value.toFixed(digits)} ${UNITS[unit]}`;
}
