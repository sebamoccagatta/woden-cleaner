import type { ExecutionStatus, PlanPreview } from "./cleanup";
import type { HistoryPage } from "./history";
import type {
  CandidatePage,
  CandidateSort,
  Eligibility,
  ScanCategoryId,
  ScanStatus,
  ScanSummary,
  SortOrder,
} from "./scan";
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
  /** Starts a read-only scan of known categories on a worker thread. */
  start_scan: { args: { categories: ScanCategoryId[] }; result: ScanStatus };
  /** Progress counters of the current session (`idle` when there is none). */
  get_scan_status: { result: ScanStatus };
  /** Cooperative, idempotent cancellation. */
  cancel_scan: { args: { sessionId: string }; result: ScanStatus };
  get_scan_summary: { args: { sessionId: string }; result: ScanSummary };
  /**
   * One page of a category's entries; `limit` is 1–100. Search, filter and
   * order are applied by the backend to the whole category.
   */
  get_scan_candidates: {
    args: {
      sessionId: string;
      category: ScanCategoryId;
      search: string | null;
      eligibility: Eligibility | null;
      sort: CandidateSort;
      order: SortOrder;
      offset: number;
      limit: number;
    };
    result: CandidatePage;
  };
  /**
   * Builds an immutable plan from candidate ids of a finished session. Rust
   * resolves and authorizes every id; unknown or blocked ids are reported.
   */
  create_cleanup_plan: {
    args: { sessionId: string; candidateIds: string[] };
    result: PlanPreview;
  };
  get_cleanup_plan: { args: { planId: string }; result: PlanPreview };
  invalidate_cleanup_plan: { args: { planId: string }; result: null };
  /**
   * Consumes the plan (single use) and revalidates every file without
   * deleting anything. There is no command for real deletion.
   */
  simulate_cleanup: {
    args: { planId: string; confirmation: string };
    result: ExecutionStatus;
  };
  get_cleanup_execution: { args: { planId: string }; result: ExecutionStatus };
  /** Cooperative; nothing already handled is rolled back. */
  cancel_cleanup: { args: { planId: string }; result: ExecutionStatus };
  /**
   * One page (newest first) of the read-only summaries of past real
   * executions. Reading never creates, repairs or deletes anything.
   */
  get_cleanup_history: { args: { page: number }; result: HistoryPage };
  /**
   * Hides a run that needs attention from the notices. Stored apart from the
   * run's record, which is never modified. Takes a run id, never a path.
   */
  acknowledge_cleanup_run: { args: { planId: string }; result: null };
}

export type CommandName = keyof CommandMap & string;

export type CommandArgs<K extends CommandName> = CommandMap[K] extends { args: infer A }
  ? A
  : undefined;

export type CommandResult<K extends CommandName> = CommandMap[K] extends { result: infer R }
  ? R
  : void;
