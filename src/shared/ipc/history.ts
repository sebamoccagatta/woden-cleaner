/**
 * Cleanup history contract, mirrored from `src-tauri/src/cleanup/history.rs`
 * (docs/CLEANUP-PRODUCTION-DESIGN.md, "Recuperación al iniciar" and
 * "Historial").
 *
 * Read-only: Rust reads the journals of past real executions within global
 * limits and summarizes them. Nothing here retries, repairs or deletes, and
 * a record never authorizes an operation. The only write is an
 * acknowledgement, stored apart from the record and addressed by run id
 * (never a path).
 */

import type { OutcomeReason, ProductionBlock } from "./cleanup";

/** Precedence: activityUnknown > corrupt > uncertain > interrupted > terminal. */
export type RunStatus =
  | "activityUnknown"
  | "corrupt"
  | "uncertain"
  | "interrupted"
  | "failed"
  | "cancelled"
  | "completed";

export type JournalProblem =
  | "unfinished"
  | "unreadable"
  | "tooLarge"
  | "linked"
  | "truncated"
  | "invalidRecord"
  | "empty"
  | "missingBegin"
  | "duplicateBegin"
  | "planMismatch"
  | "outOfOrder"
  | "duplicateOperation"
  | "outcomeWithoutIntent"
  | "intentWithoutOutcome"
  | "countMismatch"
  | "recordAfterFinish";

export type UncertainReason = "noOutcome" | "deleteUncertain";

export interface UncertainItem {
  candidateId: string;
  name: string;
  reason: UncertainReason;
}

/** Problems of the storage of execution records only. */
export type StorageProblem = "unavailable" | "tooManyRecords" | "storageFull" | "lowDiskSpace";

/**
 * Whether a new execution record can be created now. `recordable` is `true`
 * exactly when `problem` is `null`; `false`: no destructive operation may
 * start until it is resolved. Acknowledgements never affect it.
 */
export interface StorageState {
  recordable: boolean;
  problem: StorageProblem | null;
}

/**
 * Whether the acknowledgement markers were all read. `limitReached`: no
 * more can be stored. `unavailable`: they could not be read, so runs show as
 * not reviewed and none can be stored.
 */
export type AcknowledgementsState = "complete" | "limitReached" | "unavailable";

/** A file a production run refused before acting, read back from its record. */
export interface RejectedItem {
  candidateId: string;
  name: string;
  reason: OutcomeReason;
  productionBlocked: ProductionBlock | null;
}

export interface RunSummary {
  /**
   * Whether the bytes were read and inspected: `readable` only when they
   * were; `notInspected` when opened but deliberately not read (several
   * names, too large).
   */
  availability: "readable" | "blocked" | "unavailable" | "notInspected";
  planId: string;
  status: RunStatus;
  /** State a coherent `finish` recorded. */
  terminal: "completed" | "cancelled" | "failed" | null;
  /** Milliseconds since the Unix epoch. */
  startedAt: number | null;
  finishedAt: number | null;
  files: number | null;
  deleted: number;
  skipped: number;
  failed: number;
  /** Estimates recorded before acting. */
  estimatedLogicalBytes: number | null;
  estimatedAllocatedBytes: number | null;
  /** Sizes of the files recorded as deleted. */
  deletedLogicalBytes: number;
  deletedAllocatedBytes: number;
  /** Volume free space observed before and after. */
  freeSpaceBefore: number | null;
  freeSpaceAfter: number | null;
  /** Never retried. Listed whatever the status. */
  uncertain: UncertainItem[];
  /** Files refused before acting, with their cause. */
  rejections: RejectedItem[];
  problem: JournalProblem | null;
  needsAttention: boolean;
  /**
   * Needs attention and was read and inspected. Decided in Rust, which
   * checks it again when the acknowledgement arrives.
   */
  acknowledgeable: boolean;
  acknowledged: boolean;
}

export interface HistoryPage {
  runs: RunSummary[];
  page: number;
  pageSize: number;
  total: number;
  /** Runs that need attention and were not acknowledged. */
  attention: number;
  /** `false` when a limit stopped the listing. */
  complete: boolean;
  storage: StorageState;
  acknowledgements: AcknowledgementsState;
}
