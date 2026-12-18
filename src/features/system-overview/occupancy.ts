/**
 * Visual thresholds for how full a volume is. They describe occupancy only,
 * never the physical health of the disk.
 */
export const WARNING_THRESHOLD_PERCENT = 85;
export const CRITICAL_THRESHOLD_PERCENT = 95;

export type OccupancyLevel = "normal" | "warning" | "critical";

export function occupancyLevel(usedPercent: number): OccupancyLevel {
  if (usedPercent >= CRITICAL_THRESHOLD_PERCENT) return "critical";
  if (usedPercent >= WARNING_THRESHOLD_PERCENT) return "warning";
  return "normal";
}
