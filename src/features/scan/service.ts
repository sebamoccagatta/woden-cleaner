import { invokeCommand } from "../../shared/ipc";
import type {
  CandidatePage,
  CandidateQuery,
  ScanCategoryId,
  ScanStatus,
  ScanSummary,
} from "../../shared/ipc/scan";

/** Typed wrappers over the scan commands. Only known category codes and opaque ids reach Rust. */
export function startScan(categories: ScanCategoryId[]): Promise<ScanStatus> {
  return invokeCommand("start_scan", { categories });
}

export function fetchScanStatus(): Promise<ScanStatus> {
  return invokeCommand("get_scan_status");
}

export function cancelScan(sessionId: string): Promise<ScanStatus> {
  return invokeCommand("cancel_scan", { sessionId });
}

export function fetchScanSummary(sessionId: string): Promise<ScanSummary> {
  return invokeCommand("get_scan_summary", { sessionId });
}

/** The query travels as known codes plus bounded text; Rust validates it again. */
export function fetchScanCandidates(
  sessionId: string,
  category: ScanCategoryId,
  query: CandidateQuery,
  offset: number,
  limit: number,
): Promise<CandidatePage> {
  const search = query.search.trim();
  return invokeCommand("get_scan_candidates", {
    sessionId,
    category,
    search: search === "" ? null : search,
    eligibility: query.eligibility,
    sort: query.sort,
    order: query.order,
    offset,
    limit,
  });
}
