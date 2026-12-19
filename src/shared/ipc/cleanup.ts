/**
 * Cleanup contract, mirrored from `src-tauri/src/cleanup` (docs/CLEANUP.md).
 *
 * The frontend only ever sends opaque ids (scan session, candidates, plan) and
 * the plan's confirmation code. Whether a candidate may enter a plan is
 * decided by Rust (`Candidate.cleanup`); plans are built, kept and consumed by
 * Rust. Real deletion is not reachable through IPC: the only execution is a
 * simulation that revalidates every file and deletes nothing.
 */

import type { ScanCategoryId } from "./scan";

/** Files one plan may hold (validated again in Rust). */
export const MAX_PLAN_ITEMS = 1000;

/** Justified rule under which a file may enter a plan. */
export type CleanupRule = "userTempFile" | "thumbnailCache" | "archivedErrorReport";

/** Why a candidate cannot enter a plan. Stable codes. */
export type BlockReason =
  | "needsReview"
  | "protected"
  | "notVerifiable"
  | "categoryDeferred"
  | "queuedReport"
  | "sharedLocation"
  | "typeNotAuthorized"
  | "outsideRuleScope"
  | "tooRecent"
  | "tooLarge"
  | "hardLinked"
  | "attributesNotAllowed"
  | "unknownMetadata"
  | "unknownCandidate";

/** Backend decision for one candidate. */
export interface CleanupAuthorization {
  authorizable: boolean;
  rule: CleanupRule | null;
  blocked: BlockReason | null;
}

export type PlanState =
  "ready" | "executing" | "executed" | "invalidated" | "superseded" | "expired";

export interface PlanPreviewItem {
  candidateId: string;
  category: ScanCategoryId;
  rule: CleanupRule;
  name: string;
  /** Display only; never sent back. */
  displayPath: string;
  logicalBytes: number;
  allocatedBytes: number;
}

export interface RejectedCandidate {
  candidateId: string;
  /** `null` when the id named nothing. */
  name: string | null;
  reason: BlockReason;
}

export interface PlanTotals {
  files: number;
  logicalBytes: number;
  /** Estimate: space the files occupy now, not space a removal frees. */
  allocatedBytes: number;
}

export interface PlanCategoryTotal {
  category: ScanCategoryId;
  files: number;
  allocatedBytes: number;
}

export interface PlanPreview {
  planId: string;
  scanSessionId: string;
  state: PlanState;
  /** Echoed back to bind a confirmation to this exact plan. */
  confirmation: string;
  /** Milliseconds since the Unix epoch. */
  createdAt: number;
  expiresAt: number;
  items: PlanPreviewItem[];
  rejected: RejectedCandidate[];
  duplicates: number;
  totals: PlanTotals;
  categories: PlanCategoryTotal[];
}

export type ExecutionMode = "simulation" | "fixtureDeletion";

export type RunState = "running" | "cancelling" | "completed" | "cancelled" | "failed";

export type ItemOutcomeKind = "wouldDelete" | "deleted" | "skipped" | "failed";

export type OutcomeReason =
  | "cancelled"
  | "vanished"
  | "inUse"
  | "accessDenied"
  | "reparsePoint"
  | "changedSincePlan"
  | "identityChanged"
  | "pathChanged"
  | "rootChanged"
  | "hardLinked"
  | "attributesNotAllowed"
  | "policyRejected"
  | "notLocal"
  | "unverifiable"
  | "outsideFixture"
  | "journalUnavailable"
  | "deleteRefused"
  | "deleteUncertain";

export interface ItemOutcome {
  candidateId: string;
  name: string;
  category: ScanCategoryId;
  outcome: ItemOutcomeKind;
  reason: OutcomeReason | null;
  blocked: BlockReason | null;
  logicalBytes: number;
  allocatedBytes: number;
}

export interface ExecutionTotals {
  selected: number;
  wouldDelete: number;
  deleted: number;
  skipped: number;
  failed: number;
  logicalBytes: number;
  /** Estimate of what a deletion frees, never a measurement. */
  allocatedBytes: number;
  /** Observed volume free space around a real run; `null` in simulations. */
  freeSpaceBefore: number | null;
  freeSpaceAfter: number | null;
}

export interface ExecutionReport {
  planId: string;
  scanSessionId: string;
  mode: ExecutionMode;
  state: "completed" | "cancelled" | "failed";
  startedAt: number;
  finishedAt: number;
  items: ItemOutcome[];
  totals: ExecutionTotals;
  failure: OutcomeReason | null;
  journalComplete: boolean;
}

export interface ExecutionStatus {
  planId: string;
  mode: ExecutionMode;
  state: RunState;
  processed: number;
  total: number;
  /** Present once the execution has finished. */
  report: ExecutionReport | null;
}

export function isActiveRunState(state: RunState): boolean {
  return state === "running" || state === "cancelling";
}
