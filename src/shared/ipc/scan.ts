/**
 * Read-only scan contract, mirrored from `src-tauri/src/scanner/models.rs`.
 *
 * Byte counts never exceed `Number.MAX_SAFE_INTEGER`; unknown values are `null`,
 * never zero. Paths are for display only and are never sent back to Rust:
 * candidates are addressed by opaque ids valid within their session.
 */

import type { CleanupAuthorization } from "./cleanup";

export const SCAN_CATEGORY_IDS = [
  "user-temp",
  "windows-temp",
  "thumbnail-cache",
  "error-reports",
] as const;

export type ScanCategoryId = (typeof SCAN_CATEGORY_IDS)[number];

/** Largest page `get_scan_candidates` accepts (validated again in Rust). */
export const MAX_CANDIDATE_PAGE = 100;

export type ScanState = "idle" | "running" | "cancelling" | "completed" | "cancelled" | "failed";

export type CategoryStatus =
  "pending" | "running" | "completed" | "partial" | "unavailable" | "cancelled" | "skipped";

export type RootStatus =
  | "pending"
  | "scanned"
  | "partial"
  | "missing"
  | "inaccessible"
  | "unverifiable"
  | "protected"
  | "cancelled";

export type RootLocation =
  | "userTemp"
  | "windowsTemp"
  | "explorerCache"
  | "userReportArchive"
  | "userReportQueue"
  | "systemReportArchive"
  | "systemReportQueue";

export type IncompleteReason =
  | "cancelled"
  | "entryLimit"
  | "candidateLimit"
  | "depthLimit"
  | "inaccessibleLocations"
  | "skippedItems";

export type DetectionReason =
  | "staleTemporaryFile"
  | "staleSystemTemporaryFile"
  | "thumbnailCacheFile"
  | "archivedErrorReport"
  | "queuedErrorReport";

/** How delicate the file type is. Independent from eligibility. */
export type RiskLevel = "low" | "medium" | "high";

/**
 * What a future cleanup could do with an entry. A review hint, never an
 * authorization: removal always revalidates. Only `eligible` adds to the
 * reclaimable estimate; `needsReview` has its own; `protected` and
 * `notVerifiable` never add to any estimate.
 */
export const ELIGIBILITIES = ["eligible", "needsReview", "protected", "notVerifiable"] as const;

export type Eligibility = (typeof ELIGIBILITIES)[number];

/** Why an entry is not plainly `eligible`; `null` when it is. */
export type EligibilityReason =
  | "virtualDisk"
  | "database"
  | "credential"
  | "sensitiveConfig"
  | "executable"
  | "nativeModule"
  | "installer"
  | "unrecognizedType"
  | "hardLinked"
  | "inaccessible"
  | "uncertainTimestamps"
  | "unknownAllocation"
  | "unreadableMetadata";

export const CANDIDATE_SORTS = ["size", "age", "risk"] as const;

export type CandidateSort = (typeof CANDIDATE_SORTS)[number];

export type SortOrder = "asc" | "desc";

/** Longest search text accepted (validated again in Rust). */
export const MAX_SEARCH_LENGTH = 200;

/** Applied by the backend to every entry of the category before paging. */
export interface CandidateQuery {
  search: string;
  eligibility: Eligibility | null;
  sort: CandidateSort;
  order: SortOrder;
}

export interface ScanStatus {
  sessionId: string | null;
  state: ScanState;
  categories: ScanCategoryId[];
  currentCategory: ScanCategoryId | null;
  filesExamined: number;
  directoriesExamined: number;
  candidatesFound: number;
  reclaimableBytes: number;
  elapsedMs: number;
}

export interface SkipCounts {
  recent: number;
  notAllowlisted: number;
  reparsePoint: number;
  cloudOrOffline: number;
  protected: number;
  invalidName: number;
  uncertainMetadata: number;
  vanished: number;
  changedDuringScan: number;
  duplicate: number;
  unsupported: number;
}

export interface RootReport {
  location: RootLocation;
  path: string | null;
  status: RootStatus;
}

/** Entries and space by eligibility, for a category or for the session. */
export interface EntryTally {
  /** `eligible + needsReview`: the actual candidates. */
  candidates: number;
  eligible: number;
  needsReview: number;
  protected: number;
  notVerifiable: number;
  /** Logical size of the candidates. */
  logicalBytes: number;
  /** Estimate over `eligible` entries only. */
  reclaimableBytes: number;
  /** Separate estimate over `needsReview` entries. */
  reviewBytes: number;
  /** Logical size of protected and not verifiable entries: never reclaimable. */
  excludedBytes: number;
}

export interface CategoryReport extends EntryTally {
  category: ScanCategoryId;
  status: CategoryStatus;
  filesExamined: number;
  directoriesExamined: number;
  inaccessibleDirectories: number;
  depthLimitedDirectories: number;
  skipped: SkipCounts;
  roots: RootReport[];
}

export interface ScanTotals extends EntryTally {
  filesExamined: number;
}

export interface ScanSummary {
  sessionId: string;
  state: ScanState;
  /** Milliseconds since the Unix epoch. */
  startedAt: number;
  durationMs: number;
  categories: CategoryReport[];
  totals: ScanTotals;
  /** Empty only when every selected category was examined completely. */
  incompleteReasons: IncompleteReason[];
  limits: { maxEntries: number; maxCandidates: number };
}

export interface Candidate {
  id: string;
  sessionId: string;
  category: ScanCategoryId;
  name: string;
  displayPath: string;
  logicalBytes: number;
  allocatedBytes: number | null;
  reclaimableBytes: number | null;
  /** Milliseconds since the Unix epoch. */
  lastModified: number | null;
  /** `null` when the timestamps could not be trusted. */
  ageDays: number | null;
  reason: DetectionReason;
  risk: RiskLevel;
  eligibility: Eligibility;
  eligibilityReason: EligibilityReason | null;
  /** `null` when the file was not opened (protected entries). */
  hardLinks: number | null;
  /** Whether it may enter a cleanup plan, decided by the backend. */
  cleanup: CleanupAuthorization;
}

export interface CandidatePage {
  items: Candidate[];
  /** Entries matching the query, across every page. */
  total: number;
  offset: number;
  limit: number;
}

export function isActiveScanState(state: ScanState): boolean {
  return state === "running" || state === "cancelling";
}
