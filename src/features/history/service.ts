import { invokeCommand } from "../../shared/ipc";
import type { HistoryPage } from "../../shared/ipc/history";

/**
 * Typed wrappers over the history commands. Reading is read-only; the
 * acknowledgement sends a run id only, never a path, and never modifies the
 * run's record.
 */
export function fetchCleanupHistory(page: number): Promise<HistoryPage> {
  return invokeCommand("get_cleanup_history", { page });
}

export async function acknowledgeCleanupRun(planId: string): Promise<void> {
  await invokeCommand("acknowledge_cleanup_run", { planId });
}
