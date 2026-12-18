const UNITS = ["B", "KiB", "MiB", "GiB", "TiB"] as const;
const LOCALE = "es-AR";

/** Decimal-comma number with a fixed number of decimals, e.g. "1,5". */
export function formatDecimal(value: number, fractionDigits: number): string {
  return value.toLocaleString(LOCALE, {
    minimumFractionDigits: fractionDigits,
    maximumFractionDigits: fractionDigits,
    useGrouping: false,
  });
}

/** Percentage as the UI shows it, e.g. "87,3 %". Whole numbers drop the decimal: "75 %". */
export function formatPercent(percent: number): string | null {
  if (!Number.isFinite(percent) || percent < 0) return null;
  return `${percent.toLocaleString(LOCALE, { maximumFractionDigits: 1, useGrouping: false })} %`;
}

/**
 * Formats a byte count with binary steps and IEC labels (1 KiB = 1024 B), so
 * the label always matches the math. Windows Explorer uses the same steps
 * but labels them "KB/MB/GB": the numbers match, only the label differs. Returns `null` for values that are not a finite,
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
  return `${formatDecimal(value, digits)} ${UNITS[unit]}`;
}
