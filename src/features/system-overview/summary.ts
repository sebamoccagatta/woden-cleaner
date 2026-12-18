import type { DriveInfo } from "../../shared/ipc/system";

export interface StorageSummary {
  totalBytes: number;
  usedBytes: number;
  availableBytes: number;
  usedPercent: number;
  /** Volumes included in the totals. */
  counted: number;
  /** Volumes left out because their capacity could not be read. */
  excluded: number;
}

/**
 * Totals across volumes. Each volume `id` is counted once, and volumes
 * without a readable capacity are reported as excluded instead of counted as zero.
 */
export function summarizeStorage(drives: readonly DriveInfo[]): StorageSummary | null {
  const seen = new Set<string>();
  let totalBytes = 0;
  let usedBytes = 0;
  let availableBytes = 0;
  let counted = 0;
  let excluded = 0;

  for (const drive of drives) {
    if (seen.has(drive.id)) continue;
    seen.add(drive.id);
    if (!drive.capacity) {
      excluded += 1;
      continue;
    }
    totalBytes += drive.capacity.totalBytes;
    usedBytes += drive.capacity.usedBytes;
    availableBytes += drive.capacity.availableBytes;
    counted += 1;
  }

  if (counted === 0 || totalBytes <= 0) return null;
  const usedPercent = Math.round((usedBytes / totalBytes) * 1000) / 10;
  return { totalBytes, usedBytes, availableBytes, usedPercent, counted, excluded };
}
