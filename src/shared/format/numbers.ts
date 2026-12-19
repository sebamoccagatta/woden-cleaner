const LOCALE = "es-AR";

/** Whole count with thousands separators, e.g. "12.345". */
export function formatCount(value: number): string {
  return Math.max(0, Math.trunc(value)).toLocaleString(LOCALE);
}

/** Elapsed time, e.g. "850 ms", "12,4 s", "3 min 05 s". */
export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0 ms";
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const seconds = ms / 1000;
  if (seconds < 60) {
    return `${seconds.toLocaleString(LOCALE, { maximumFractionDigits: 1, minimumFractionDigits: 1 })} s`;
  }
  const minutes = Math.floor(seconds / 60);
  const rest = Math.floor(seconds % 60);
  return `${minutes} min ${String(rest).padStart(2, "0")} s`;
}

/** Local date of a Unix-epoch millisecond timestamp, e.g. "17/12/2026". */
export function formatDate(ms: number): string {
  return new Date(ms).toLocaleDateString(LOCALE);
}

/** Local time of day, e.g. "14:05". */
export function formatTime(ms: number): string {
  return new Date(ms).toLocaleTimeString(LOCALE, { hour: "2-digit", minute: "2-digit" });
}
