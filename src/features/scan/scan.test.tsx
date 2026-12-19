import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount, formatDuration } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import { makeCandidate, makeReport, makeStatus, makeSummary } from "../../tests/scanFixtures";
import { CleanupPage } from "../cleanup/CleanupPage";
import { CleanupProvider } from "../cleanup/CleanupProvider";
import { CandidateList, CANDIDATE_PAGE_SIZE } from "./CandidateList";
import type { CandidatePage, CandidateQuery, ScanStatus, ScanSummary } from "../../shared/ipc/scan";
import { ScanProvider } from "./ScanProvider";
import * as service from "./service";
import { SCAN_POLL_MS, useScanSource } from "./useScanSource";

vi.mock("./service", () => ({
  startScan: vi.fn(),
  fetchScanStatus: vi.fn(),
  cancelScan: vi.fn(),
  fetchScanSummary: vi.fn(),
  fetchScanCandidates: vi.fn(),
}));
const api = vi.mocked(service);

/** A promise settled by the test, to reproduce answers arriving out of order. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

const running = (extra: Partial<ScanStatus> = {}) =>
  makeStatus({ sessionId: "scan-1", state: "running", categories: ["user-temp"], ...extra });

beforeEach(() => {
  for (const fn of Object.values(api)) fn.mockReset();
  api.fetchScanStatus.mockResolvedValue(makeStatus());
});

afterEach(() => {
  vi.useRealTimers();
});

describe("useScanSource", () => {
  it("reads the status once on mount and never starts a scan or polls while idle", async () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useScanSource());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SCAN_POLL_MS * 5);
    });
    expect(result.current.status?.state).toBe("idle");
    expect(api.fetchScanStatus).toHaveBeenCalledTimes(1);
    expect(api.startScan).not.toHaveBeenCalled();
  });

  it("polls only while active, then loads the summary and stops", async () => {
    vi.useFakeTimers();
    api.startScan.mockResolvedValue(running());
    api.fetchScanStatus
      .mockResolvedValueOnce(makeStatus())
      .mockResolvedValueOnce(running({ filesExamined: 40 }))
      .mockResolvedValue(makeStatus({ sessionId: "scan-1", state: "completed" }));
    api.fetchScanSummary.mockResolvedValue(makeSummary());
    const { result } = renderHook(() => useScanSource());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });

    act(() => result.current.start());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current.isActive).toBe(true);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(SCAN_POLL_MS);
    });
    expect(result.current.status?.filesExamined).toBe(40);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SCAN_POLL_MS);
    });
    expect(result.current.status?.state).toBe("completed");
    expect(result.current.summary?.sessionId).toBe("scan-1");

    const calls = api.fetchScanStatus.mock.calls.length;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SCAN_POLL_MS * 10);
    });
    expect(api.fetchScanStatus).toHaveBeenCalledTimes(calls);
  });

  it("cancels the running session and reports the cancelled state", async () => {
    api.fetchScanStatus.mockResolvedValue(running());
    api.cancelScan.mockResolvedValue(makeStatus({ sessionId: "scan-1", state: "cancelling" }));
    const { result } = renderHook(() => useScanSource());
    await waitFor(() => expect(result.current.isActive).toBe(true));
    act(() => result.current.cancel());
    await waitFor(() => expect(result.current.status?.state).toBe("cancelling"));
    expect(api.cancelScan).toHaveBeenCalledWith("scan-1");
  });

  it("surfaces a failed start and resyncs with the backend", async () => {
    api.startScan.mockRejectedValue({ code: "scanAlreadyRunning", message: "x" });
    const { result } = renderHook(() => useScanSource());
    await waitFor(() => expect(result.current.status).not.toBeNull());
    act(() => result.current.start());
    await waitFor(() => expect(result.current.error?.kind).toBe("start"));
    expect(result.current.error?.error.code).toBe("scanAlreadyRunning");
    expect(api.fetchScanStatus.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("ignores a summary of the previous session that arrives after a new one started", async () => {
    const summaryA = deferred<ScanSummary>();
    api.fetchScanStatus.mockResolvedValue(makeStatus({ sessionId: "scan-a", state: "completed" }));
    api.fetchScanSummary.mockReturnValueOnce(summaryA.promise);
    api.startScan.mockResolvedValue(
      makeStatus({ sessionId: "scan-b", state: "running", categories: ["user-temp"] }),
    );
    const { result } = renderHook(() => useScanSource());
    await waitFor(() => expect(api.fetchScanSummary).toHaveBeenCalledWith("scan-a"));

    act(() => result.current.start());
    await waitFor(() => expect(result.current.status?.sessionId).toBe("scan-b"));
    await act(async () => summaryA.resolve(makeSummary({ sessionId: "scan-a" })));

    expect(result.current.summary).toBeNull();
    expect(result.current.status?.sessionId).toBe("scan-b");
    expect(result.current.status?.state).toBe("running");
  });

  it("ignores a late summary error of the previous session", async () => {
    const summaryA = deferred<ScanSummary>();
    api.fetchScanStatus.mockResolvedValue(makeStatus({ sessionId: "scan-a", state: "completed" }));
    api.fetchScanSummary.mockReturnValueOnce(summaryA.promise);
    api.startScan.mockResolvedValue(
      makeStatus({ sessionId: "scan-b", state: "running", categories: ["user-temp"] }),
    );
    const { result } = renderHook(() => useScanSource());
    await waitFor(() => expect(api.fetchScanSummary).toHaveBeenCalled());

    act(() => result.current.start());
    await waitFor(() => expect(result.current.status?.sessionId).toBe("scan-b"));
    await act(async () => summaryA.reject({ code: "staleSession", message: "x" }));

    expect(result.current.error).toBeNull();
  });

  it("never lets an older status poll overwrite a newer cancel answer", async () => {
    vi.useFakeTimers();
    const poll = deferred<ScanStatus>();
    api.fetchScanStatus.mockResolvedValueOnce(running()).mockReturnValueOnce(poll.promise);
    api.cancelScan.mockResolvedValue(makeStatus({ sessionId: "scan-1", state: "cancelling" }));
    const { result } = renderHook(() => useScanSource());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    // The poll leaves, then the cancel is answered before it.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SCAN_POLL_MS);
    });
    expect(api.fetchScanStatus).toHaveBeenCalledTimes(2);
    act(() => result.current.cancel());
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current.status?.state).toBe("cancelling");

    await act(async () => {
      poll.resolve(running({ filesExamined: 3 }));
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current.status?.state).toBe("cancelling");
    expect(result.current.status?.filesExamined).toBe(0);
  });

  it("ignores a cancel answer or error for a session that is no longer on screen", async () => {
    const cancelA = deferred<ScanStatus>();
    api.fetchScanStatus
      .mockResolvedValueOnce(running({ sessionId: "scan-a" }))
      .mockResolvedValue(makeStatus({ sessionId: "scan-a", state: "completed" }));
    api.fetchScanSummary.mockResolvedValue(makeSummary({ sessionId: "scan-a" }));
    api.cancelScan.mockReturnValueOnce(cancelA.promise);
    api.startScan.mockResolvedValue(running({ sessionId: "scan-b" }));
    const { result } = renderHook(() => useScanSource());
    await waitFor(() => expect(result.current.isActive).toBe(true));
    act(() => result.current.cancel());
    // Session A finishes on its own (next poll) and session B starts.
    await waitFor(() => expect(result.current.summary?.sessionId).toBe("scan-a"), {
      timeout: SCAN_POLL_MS * 4,
    });
    act(() => result.current.start());
    await waitFor(() => expect(result.current.status?.sessionId).toBe("scan-b"));

    await act(async () => cancelA.reject({ code: "staleSession", message: "x" }));
    expect(result.current.error).toBeNull();
    expect(result.current.status?.sessionId).toBe("scan-b");
    expect(result.current.status?.state).toBe("running");
  });

  it("still ignores duplicate start requests", async () => {
    const started = deferred<ScanStatus>();
    api.startScan.mockReturnValue(started.promise);
    const { result } = renderHook(() => useScanSource());
    await waitFor(() => expect(result.current.status).not.toBeNull());
    act(() => result.current.start());
    act(() => result.current.start());
    expect(api.startScan).toHaveBeenCalledTimes(1);
    await act(async () => started.resolve(running()));
  });

  it("keeps the category selection in canonical order", async () => {
    const { result } = renderHook(() => useScanSource());
    act(() => result.current.toggle("user-temp"));
    expect(result.current.selection).not.toContain("user-temp");
    act(() => result.current.toggle("user-temp"));
    expect(result.current.selection).toEqual([
      "user-temp",
      "windows-temp",
      "thumbnail-cache",
      "error-reports",
    ]);
  });
});

describe("CandidateList", () => {
  const DEFAULT: CandidateQuery = { search: "", eligibility: null, sort: "size", order: "desc" };
  const list = messages.scan.list;
  const nav = (name: string) => within(screen.getByRole("navigation", { name }));
  const page = (offset: number, count: number, total: number) => ({
    items: Array.from({ length: count }, (_, i) => makeCandidate(offset + i)),
    total,
    offset,
    limit: CANDIDATE_PAGE_SIZE,
  });

  it("shows one bounded page at a time with pagination above and below", async () => {
    api.fetchScanCandidates.mockImplementation((_s, _c, _q, offset) =>
      Promise.resolve(page(offset, Math.min(CANDIDATE_PAGE_SIZE, 60 - offset), 60)),
    );
    const user = userEvent.setup();
    render(<CandidateList sessionId="scan-1" category="user-temp" />);
    expect(await screen.findByText("file0.tmp")).toBeInTheDocument();
    expect(screen.getByText(list.range(1, 25, 60))).toBeInTheDocument();
    expect(screen.queryByText("file25.tmp")).not.toBeInTheDocument();
    expect(nav(list.paginationTop).getByRole("button", { name: list.previous })).toBeDisabled();
    expect(nav(list.paginationBottom).getByRole("button", { name: list.previous })).toBeDisabled();

    await user.click(nav(list.paginationTop).getByRole("button", { name: list.next }));
    expect(await screen.findByText("file25.tmp")).toBeInTheDocument();
    expect(api.fetchScanCandidates).toHaveBeenLastCalledWith(
      "scan-1",
      "user-temp",
      DEFAULT,
      25,
      CANDIDATE_PAGE_SIZE,
    );
    await user.click(nav(list.paginationBottom).getByRole("button", { name: list.next }));
    expect(await screen.findByText("file50.tmp")).toBeInTheDocument();
    expect(nav(list.paginationTop).getByRole("button", { name: list.next })).toBeDisabled();
    expect(nav(list.paginationBottom).getByRole("button", { name: list.next })).toBeDisabled();
  });

  it("explains reasons, risks, hard links and unknown sizes", async () => {
    api.fetchScanCandidates.mockResolvedValue({
      items: [
        makeCandidate(1, {
          risk: "medium",
          eligibility: "needsReview",
          eligibilityReason: "hardLinked",
          hardLinks: 2,
          allocatedBytes: null,
          reclaimableBytes: null,
        }),
      ],
      total: 1,
      offset: 0,
      limit: 25,
    });
    render(<CandidateList sessionId="scan-1" category="user-temp" />);
    const rows = within(await screen.findByRole("list"));
    expect(rows.getByText(messages.scan.risk.medium)).toBeInTheDocument();
    expect(rows.getByText(messages.scan.eligibility.needsReview)).toBeInTheDocument();
    expect(screen.getByText(messages.scan.eligibilityReason.hardLinked)).toBeInTheDocument();
    expect(
      screen.getByText(`${messages.scan.reason.staleTemporaryFile} · ${messages.scan.age(30)}`),
    ).toBeInTheDocument();
    expect(screen.getAllByText(messages.scan.candidate.unknown)).toHaveLength(2);
    expect(screen.getByText("C:\\Temp\\file1.tmp")).toBeInTheDocument();
    // A single page needs no pagination.
    expect(screen.queryByRole("navigation")).not.toBeInTheDocument();
  });

  it("marks protected and unverifiable entries as excluded from the estimate", async () => {
    api.fetchScanCandidates.mockResolvedValue({
      items: [
        makeCandidate(1, {
          name: "swap.vhdx",
          risk: "high",
          eligibility: "protected",
          eligibilityReason: "virtualDisk",
          allocatedBytes: null,
          reclaimableBytes: null,
          hardLinks: null,
        }),
        makeCandidate(2, {
          eligibility: "notVerifiable",
          eligibilityReason: "uncertainTimestamps",
          ageDays: null,
          reclaimableBytes: null,
        }),
      ],
      total: 2,
      offset: 0,
      limit: 25,
    });
    render(<CandidateList sessionId="scan-1" category="user-temp" />);
    expect(await screen.findByText("swap.vhdx")).toBeInTheDocument();
    const rows = within(screen.getByRole("list"));
    expect(rows.getByText(messages.scan.risk.high)).toBeInTheDocument();
    expect(rows.getByText(messages.scan.eligibility.protected)).toBeInTheDocument();
    expect(screen.getByText(messages.scan.eligibilityReason.virtualDisk)).toBeInTheDocument();
    expect(rows.getByText(messages.scan.eligibility.notVerifiable)).toBeInTheDocument();
    expect(
      screen.getByText(messages.scan.eligibilityReason.uncertainTimestamps),
    ).toBeInTheDocument();
    expect(
      screen.getByText(`${messages.scan.reason.staleTemporaryFile} · ${messages.scan.ageUnknown}`),
    ).toBeInTheDocument();
    expect(screen.getAllByText(messages.scan.candidate.excluded)).toHaveLength(2);
  });

  it("sends search, filter and order to the backend and restarts from the first page", async () => {
    api.fetchScanCandidates.mockImplementation((_s, _c, _q, offset) =>
      Promise.resolve(page(offset, Math.min(CANDIDATE_PAGE_SIZE, 60 - offset), 60)),
    );
    const user = userEvent.setup();
    render(
      <CandidateList
        sessionId="scan-1"
        category="user-temp"
        report={makeReport("user-temp", { eligible: 40, protected: 20 })}
      />,
    );
    expect(await screen.findByText("file0.tmp")).toBeInTheDocument();
    await user.click(nav(list.paginationTop).getByRole("button", { name: list.next }));
    expect(await screen.findByText("file25.tmp")).toBeInTheDocument();

    await user.type(screen.getByRole("searchbox", { name: list.search }), "Swap");
    await waitFor(() =>
      expect(api.fetchScanCandidates).toHaveBeenLastCalledWith(
        "scan-1",
        "user-temp",
        { ...DEFAULT, search: "Swap" },
        0,
        CANDIDATE_PAGE_SIZE,
      ),
    );

    const filter = screen.getByRole("combobox", { name: list.filter });
    expect(
      within(filter).getByRole("option", {
        name: list.filterOption(messages.scan.eligibility.protected, "20"),
      }),
    ).toBeInTheDocument();
    await user.selectOptions(filter, "protected");
    await user.selectOptions(screen.getByRole("combobox", { name: list.sort }), "age-asc");
    await waitFor(() =>
      expect(api.fetchScanCandidates).toHaveBeenLastCalledWith(
        "scan-1",
        "user-temp",
        { search: "Swap", eligibility: "protected", sort: "age", order: "asc" },
        0,
        CANDIDATE_PAGE_SIZE,
      ),
    );
  });

  it("explains an empty search and clears it", async () => {
    api.fetchScanCandidates.mockImplementation((_s, _c, query) =>
      Promise.resolve(
        query.eligibility === null
          ? page(0, 1, 1)
          : { items: [], total: 0, offset: 0, limit: CANDIDATE_PAGE_SIZE },
      ),
    );
    const user = userEvent.setup();
    render(<CandidateList sessionId="scan-1" category="user-temp" />);
    expect(await screen.findByText("file0.tmp")).toBeInTheDocument();
    await user.selectOptions(screen.getByRole("combobox", { name: list.filter }), "notVerifiable");
    expect(await screen.findByText(list.noMatches)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: list.clearFilters }));
    expect(await screen.findByText("file0.tmp")).toBeInTheDocument();
  });

  it("shows an error with retry and recovers", async () => {
    api.fetchScanCandidates
      .mockRejectedValueOnce({ code: "staleSession", message: "x" })
      .mockResolvedValue(page(0, 1, 1));
    const user = userEvent.setup();
    render(<CandidateList sessionId="scan-1" category="user-temp" />);
    expect(await screen.findByRole("alert")).toHaveTextContent(messages.scan.list.error);
    await user.click(screen.getByRole("button", { name: messages.scan.list.retry }));
    expect(await screen.findByText("file0.tmp")).toBeInTheDocument();
  });

  it("never presents a page of another session as current", async () => {
    const pageB = deferred<CandidatePage>();
    const lateA = deferred<CandidatePage>();
    api.fetchScanCandidates
      .mockResolvedValueOnce({
        items: [makeCandidate(0, { name: "from-a.tmp" })],
        total: 1,
        offset: 0,
        limit: CANDIDATE_PAGE_SIZE,
      })
      .mockReturnValueOnce(lateA.promise)
      .mockReturnValueOnce(pageB.promise);
    const { container, rerender } = render(
      <CandidateList sessionId="scan-a" category="user-temp" />,
    );
    await screen.findByText("from-a.tmp");
    const busy = () => container.querySelector("[aria-busy]")?.getAttribute("aria-busy");

    // A new order for A is still pending when the list switches to session B.
    await userEvent.selectOptions(screen.getByRole("combobox", { name: list.sort }), "age-desc");
    expect(api.fetchScanCandidates).toHaveBeenCalledTimes(2);
    rerender(<CandidateList sessionId="scan-b" category="user-temp" />);
    expect(busy()).toBe("true");

    await act(async () =>
      lateA.resolve({
        items: [makeCandidate(1, { name: "late-a.tmp" })],
        total: 1,
        offset: 0,
        limit: CANDIDATE_PAGE_SIZE,
      }),
    );
    expect(screen.queryByText("late-a.tmp")).not.toBeInTheDocument();
    expect(busy()).toBe("true");

    await act(async () =>
      pageB.resolve({
        items: [makeCandidate(2, { name: "from-b.tmp", sessionId: "scan-b" })],
        total: 1,
        offset: 0,
        limit: CANDIDATE_PAGE_SIZE,
      }),
    );
    expect(screen.getByText("from-b.tmp")).toBeInTheDocument();
    expect(busy()).toBe("false");
  });

  it("is loading, not ready, as soon as the session changes with the same query", async () => {
    const pageB = deferred<CandidatePage>();
    api.fetchScanCandidates
      .mockResolvedValueOnce({
        items: [makeCandidate(0, { name: "from-a.tmp" })],
        total: 1,
        offset: 0,
        limit: CANDIDATE_PAGE_SIZE,
      })
      .mockReturnValueOnce(pageB.promise);
    const { container, rerender } = render(
      <CandidateList sessionId="scan-a" category="user-temp" />,
    );
    await screen.findByText("from-a.tmp");
    const busy = () => container.querySelector("[aria-busy]")?.getAttribute("aria-busy");
    expect(busy()).toBe("false");

    rerender(<CandidateList sessionId="scan-b" category="user-temp" />);
    expect(busy()).toBe("true");
    await act(async () =>
      pageB.resolve({ items: [], total: 0, offset: 0, limit: CANDIDATE_PAGE_SIZE }),
    );
    expect(busy()).toBe("false");
  });

  it("shows an empty category honestly", async () => {
    api.fetchScanCandidates.mockResolvedValue({ items: [], total: 0, offset: 0, limit: 25 });
    render(<CandidateList sessionId="scan-1" category="user-temp" />);
    expect(await screen.findByText(messages.scan.list.empty)).toBeInTheDocument();
  });
});

describe("CleanupPage", () => {
  const renderPage = () =>
    render(
      <ScanProvider>
        <CleanupProvider>
          <CleanupPage />
        </CleanupProvider>
      </ScanProvider>,
    );

  it("starts as 'not analyzed' with the clean button disabled and explained", async () => {
    renderPage();
    expect(await screen.findByText(messages.sections.cleanup.emptyTitle)).toBeInTheDocument();
    expect(screen.getByText(messages.states.notAnalyzed.label)).toBeInTheDocument();
    const clean = screen.getByRole("button", { name: messages.cleanupPage.cleanAction });
    expect(clean).toBeDisabled();
    expect(clean).toHaveAccessibleDescription(messages.cleanupPage.cleanUnavailable);
  });

  it("groups results by category, flags partial scans and keeps cleaning disabled", async () => {
    api.fetchScanStatus.mockResolvedValue(makeStatus({ sessionId: "scan-1", state: "completed" }));
    api.fetchScanSummary.mockResolvedValue(
      makeSummary({
        incompleteReasons: ["inaccessibleLocations", "entryLimit"],
        categories: [
          makeReport("user-temp", { candidates: 1, reclaimableBytes: 4096 }),
          makeReport("windows-temp", {
            status: "unavailable",
            roots: [{ location: "windowsTemp", path: null, status: "inaccessible" }],
          }),
        ],
      }),
    );
    api.fetchScanCandidates.mockResolvedValue({
      items: [makeCandidate(1)],
      total: 1,
      offset: 0,
      limit: 25,
    });
    renderPage();
    expect(await screen.findByText("Análisis finalizado con omisiones")).toBeInTheDocument();
    expect(
      screen.getByText(messages.scan.stats.excluded(1, formatBytes(37748736) ?? "")),
    ).toBeInTheDocument();
    expect(
      screen.getByText(messages.scan.stats.review(formatBytes(4096) ?? "")),
    ).toBeInTheDocument();
    expect(screen.getByText(messages.scan.incomplete.inaccessibleLocations)).toBeInTheDocument();
    expect(
      screen.getByText(messages.scan.incomplete.entryLimit(formatCount(500000))),
    ).toBeInTheDocument();
    expect(screen.getByText(messages.scan.categoryStatus.unavailable)).toBeInTheDocument();
    expect(screen.getByText(messages.scan.rootStatus.inaccessible)).toBeInTheDocument();
    expect(await screen.findByText("file1.tmp")).toBeInTheDocument();
    expect(screen.getByText(messages.scan.disclaimer)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: messages.cleanupPage.cleanAction })).toBeDisabled();
  });

  it("shows indeterminate progress with real counters while running", async () => {
    api.fetchScanStatus.mockResolvedValue(
      running({ currentCategory: "user-temp", filesExamined: 1234, candidatesFound: 7 }),
    );
    renderPage();
    const bar = await screen.findByRole("progressbar");
    expect(bar).not.toHaveAttribute("aria-valuenow");
    expect(bar).toHaveAccessibleName(messages.scan.progress.label);
    expect(screen.getByText(formatCount(1234))).toBeInTheDocument();
    expect(screen.getByText(messages.scan.categories["user-temp"].label)).toBeInTheDocument();
  });
});

describe("formatters", () => {
  it("formats counts and durations", () => {
    expect(formatCount(12345)).toBe("12.345");
    expect(formatCount(-3)).toBe("0");
    expect(formatDuration(850)).toBe("850 ms");
    expect(formatDuration(12400)).toBe("12,4 s");
    expect(formatDuration(185000)).toBe("3 min 05 s");
    expect(formatDuration(Number.NaN)).toBe("0 ms");
  });
});
