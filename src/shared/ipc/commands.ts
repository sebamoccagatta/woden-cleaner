import type { SystemOverview } from "./system";

/**
 * Typed registry of the Rust commands exposed to the frontend.
 *
 * Entries are added together with the real Rust command that implements them,
 * never as placeholders.
 *
 * Contract rules (docs/SECURITY.md, docs/ARCHITECTURE.md#contrato-ipc):
 * - Arguments carry backend-generated opaque IDs (CandidateId, PlanId) and
 *   bounded values (enums, flags). Never file paths for destructive operations.
 * - Results may include paths for display only; they must never be sent back
 *   as the input of an operation.
 *
 * Shape of an entry:
 *   scan_category: { args: { category: CleanupCategory }; result: ScanResult };
 *   get_system_overview: { result: SystemOverview };   // no args
 */
export interface CommandMap {
  /** Read-only snapshot of OS, CPU, memory, device name and local volumes. */
  get_system_overview: { result: SystemOverview };
}

export type CommandName = keyof CommandMap & string;

export type CommandArgs<K extends CommandName> = CommandMap[K] extends { args: infer A }
  ? A
  : undefined;

export type CommandResult<K extends CommandName> = CommandMap[K] extends { result: infer R }
  ? R
  : void;
