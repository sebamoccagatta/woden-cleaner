import type {
  Candidate,
  CategoryReport,
  ScanCategoryId,
  ScanStatus,
  ScanSummary,
  SkipCounts,
} from "../shared/ipc/scan";

export const NO_SKIPS: SkipCounts = {
  recent: 0,
  notAllowlisted: 0,
  reparsePoint: 0,
  cloudOrOffline: 0,
  protected: 0,
  invalidName: 0,
  uncertainMetadata: 0,
  vanished: 0,
  changedDuringScan: 0,
  duplicate: 0,
  unsupported: 0,
};

export function makeStatus(overrides: Partial<ScanStatus> = {}): ScanStatus {
  return {
    sessionId: null,
    state: "idle",
    categories: [],
    currentCategory: null,
    filesExamined: 0,
    directoriesExamined: 0,
    candidatesFound: 0,
    reclaimableBytes: 0,
    elapsedMs: 0,
    ...overrides,
  };
}

export function makeReport(
  category: ScanCategoryId,
  overrides: Partial<CategoryReport> = {},
): CategoryReport {
  return {
    category,
    status: "completed",
    filesExamined: 10,
    directoriesExamined: 2,
    candidates: 0,
    eligible: 0,
    needsReview: 0,
    protected: 0,
    notVerifiable: 0,
    logicalBytes: 0,
    reclaimableBytes: 0,
    reviewBytes: 0,
    excludedBytes: 0,
    inaccessibleDirectories: 0,
    depthLimitedDirectories: 0,
    skipped: NO_SKIPS,
    roots: [{ location: "userTemp", path: "C:\\Temp", status: "scanned" }],
    ...overrides,
  };
}

export function makeSummary(overrides: Partial<ScanSummary> = {}): ScanSummary {
  return {
    sessionId: "scan-1",
    state: "completed",
    startedAt: Date.UTC(2026, 11, 17, 12, 0),
    durationMs: 1500,
    categories: [
      makeReport("user-temp", {
        candidates: 3,
        eligible: 2,
        needsReview: 1,
        protected: 1,
        logicalBytes: 3000,
        reclaimableBytes: 8192,
        reviewBytes: 4096,
        excludedBytes: 37748736,
      }),
    ],
    totals: {
      filesExamined: 10,
      candidates: 3,
      eligible: 2,
      needsReview: 1,
      protected: 1,
      notVerifiable: 0,
      logicalBytes: 3000,
      reclaimableBytes: 8192,
      reviewBytes: 4096,
      excludedBytes: 37748736,
    },
    incompleteReasons: [],
    limits: { maxEntries: 500000, maxCandidates: 50000 },
    ...overrides,
  };
}

export function makeCandidate(index: number, overrides: Partial<Candidate> = {}): Candidate {
  return {
    id: `c${index}`,
    sessionId: "scan-1",
    category: "user-temp",
    name: `file${index}.tmp`,
    displayPath: `C:\\Temp\\file${index}.tmp`,
    logicalBytes: 1000,
    allocatedBytes: 4096,
    reclaimableBytes: 4096,
    lastModified: Date.UTC(2026, 10, 1),
    ageDays: 30,
    reason: "staleTemporaryFile",
    risk: "low",
    eligibility: "eligible",
    eligibilityReason: null,
    hardLinks: 1,
    cleanup: { authorizable: true, rule: "userTempFile", blocked: null },
    ...overrides,
  };
}
