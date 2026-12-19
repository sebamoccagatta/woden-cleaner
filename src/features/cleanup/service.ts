import { invokeCommand } from "../../shared/ipc";
import type { ExecutionStatus, PlanPreview } from "../../shared/ipc/cleanup";

/**
 * Typed wrappers over the cleanup commands. Only opaque ids and the plan's
 * confirmation code reach Rust; there is no wrapper that deletes, because no
 * such command exists.
 */
export function createCleanupPlan(sessionId: string, candidateIds: string[]): Promise<PlanPreview> {
  return invokeCommand("create_cleanup_plan", { sessionId, candidateIds });
}

export function fetchCleanupPlan(planId: string): Promise<PlanPreview> {
  return invokeCommand("get_cleanup_plan", { planId });
}

export async function invalidateCleanupPlan(planId: string): Promise<void> {
  await invokeCommand("invalidate_cleanup_plan", { planId });
}

export function simulateCleanup(planId: string, confirmation: string): Promise<ExecutionStatus> {
  return invokeCommand("simulate_cleanup", { planId, confirmation });
}

export function fetchCleanupExecution(planId: string): Promise<ExecutionStatus> {
  return invokeCommand("get_cleanup_execution", { planId });
}

export function cancelCleanup(planId: string): Promise<ExecutionStatus> {
  return invokeCommand("cancel_cleanup", { planId });
}
