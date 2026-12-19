import type { Tone } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { messages } from "../../shared/i18n";
import type { CategoryStatus, EntryTally, ScanSummary } from "../../shared/ipc/scan";

export type ScanOutcome = "completed" | "partial" | "cancelled" | "failed";

/** A finished session is "completed" only when nothing was left out. */
export function outcomeOf(summary: ScanSummary): ScanOutcome {
  if (summary.state === "cancelled") return "cancelled";
  if (summary.state === "failed") return "failed";
  return summary.incompleteReasons.length === 0 ? "completed" : "partial";
}

export const outcomeTone: Record<ScanOutcome, Exclude<Tone, "neutral">> = {
  completed: "success",
  partial: "warning",
  cancelled: "warning",
  failed: "danger",
};

export const categoryStatusTone: Record<CategoryStatus, Tone> = {
  pending: "neutral",
  running: "info",
  completed: "success",
  partial: "warning",
  unavailable: "neutral",
  cancelled: "warning",
  skipped: "neutral",
};

/**
 * Secondary estimates, always apart from the reclaimable figure: the space of
 * entries that need review, and what was excluded (never reclaimable).
 */
export function tallyNotes(tally: EntryTally): string[] {
  const t = messages.scan.stats;
  const noValue = messages.common.noValue;
  const notes: string[] = [];
  if (tally.needsReview > 0) {
    notes.push(t.review(formatBytes(tally.reviewBytes) ?? noValue));
  }
  const excluded = tally.protected + tally.notVerifiable;
  if (excluded > 0) {
    notes.push(t.excluded(excluded, formatBytes(tally.excludedBytes) ?? noValue));
  }
  return notes;
}
