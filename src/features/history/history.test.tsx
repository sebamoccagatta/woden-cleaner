import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { messages } from "../../shared/i18n";
import { invokeCommand } from "../../shared/ipc";
import type { HistoryPage as HistoryData, RunSummary } from "../../shared/ipc/history";
import { HistoryNotice } from "./HistoryNotice";
import { HistoryPage } from "./HistoryPage";
import * as service from "./service";

vi.mock("../../shared/ipc", async (original) => ({
  ...(await original<typeof import("../../shared/ipc")>()),
  invokeCommand: vi.fn(),
}));
const invoke = vi.mocked(invokeCommand);
/** Recorded calls as plain arrays (the typed signature is variadic). */
const calls = () => invoke.mock.calls as unknown as [string, Record<string, unknown>?][];

const t = messages.historyPage;
const ID = "plan-0123456789abcdef0123456789abcdef";

function makeRun(overrides: Partial<RunSummary> = {}): RunSummary {
  return {
    availability: "readable",
    planId: ID,
    status: "completed",
    terminal: "completed",
    startedAt: Date.UTC(2026, 11, 18, 15, 0),
    finishedAt: Date.UTC(2026, 11, 18, 15, 1),
    files: 3,
    deleted: 2,
    skipped: 1,
    failed: 0,
    estimatedLogicalBytes: 3000,
    estimatedAllocatedBytes: 12288,
    deletedLogicalBytes: 2000,
    deletedAllocatedBytes: 8192,
    freeSpaceBefore: 1_000_000,
    freeSpaceAfter: 1_008_192,
    uncertain: [],
    rejections: [],
    problem: null,
    needsAttention: false,
    acknowledgeable: false,
    acknowledged: false,
    ...overrides,
  };
}

function makePage(overrides: Partial<HistoryData> = {}): HistoryData {
  const runs = overrides.runs ?? [makeRun()];
  return {
    runs,
    page: 0,
    pageSize: 20,
    total: runs.length,
    attention: runs.filter((run) => run.needsAttention && !run.acknowledged).length,
    complete: true,
    storage: { recordable: true, problem: null },
    acknowledgements: "complete",
    ...overrides,
  };
}

beforeEach(() => {
  invoke.mockReset();
});

describe("history service", () => {
  it("sends only a page number or a run id, never a path", async () => {
    invoke.mockResolvedValueOnce(makePage());
    await service.fetchCleanupHistory(2);
    expect(invoke).toHaveBeenLastCalledWith("get_cleanup_history", { page: 2 });

    invoke.mockResolvedValueOnce(null);
    await service.acknowledgeCleanupRun(ID);
    expect(invoke).toHaveBeenLastCalledWith("acknowledge_cleanup_run", { planId: ID });
    for (const [, args] of calls()) {
      for (const value of Object.values(args ?? {})) {
        expect(String(value)).not.toMatch(/[\\/:]/);
      }
    }
  });
});

describe("HistoryPage", () => {
  it("shows date, status, counts and estimated and recorded sizes apart", async () => {
    invoke.mockResolvedValue(makePage());
    render(<HistoryPage />);
    expect(await screen.findByText(t.status.completed)).toBeInTheDocument();
    expect(screen.getByText(t.counts("2", "1", "0"))).toBeInTheDocument();
    expect(screen.getByText(/Estimado antes de actuar/)).toBeInTheDocument();
    expect(screen.getByText(/Registrado como eliminado/)).toBeInTheDocument();
    expect(screen.getByText(t.sizesNote)).toBeInTheDocument();
    expect(screen.getByText(t.readOnly)).toBeInTheDocument();
    // A finished run without problems offers nothing to acknowledge.
    expect(screen.queryByRole("button", { name: t.acknowledge })).not.toBeInTheDocument();
  });

  it("keeps uncertain operations visible under a terminal cancelled state", async () => {
    invoke.mockResolvedValue(
      makePage({
        runs: [
          makeRun({
            status: "uncertain",
            terminal: "cancelled",
            needsAttention: true,
            uncertain: [{ candidateId: "c1", name: "thumbcache_256.db", reason: "noOutcome" }],
          }),
        ],
      }),
    );
    render(<HistoryPage />);
    expect(await screen.findByText(t.status.uncertain)).toBeInTheDocument();
    expect(screen.getByText(t.terminal(t.terminalState.cancelled))).toBeInTheDocument();
    expect(screen.getByText(t.uncertainTitle)).toBeInTheDocument();
    expect(screen.getByText("thumbcache_256.db")).toBeInTheDocument();
    expect(screen.getByText(new RegExp(t.uncertainReason.noOutcome))).toBeInTheDocument();
  });

  it("never presents another instance's active run as interrupted", async () => {
    invoke.mockResolvedValue(
      makePage({
        runs: [
          makeRun({
            availability: "blocked",
            status: "activityUnknown",
            terminal: null,
            problem: "unreadable",
            needsAttention: true,
            acknowledgeable: false,
          }),
        ],
      }),
    );
    render(<HistoryPage />);
    expect(await screen.findByText(t.status.activityUnknown)).toBeInTheDocument();
    expect(screen.queryByText(t.status.interrupted)).not.toBeInTheDocument();
    expect(screen.getByText(t.availability.blocked)).toBeInTheDocument();
    // Needs attention, but nothing was inspected: no acknowledgement offered.
    expect(screen.queryByRole("button", { name: t.acknowledge })).not.toBeInTheDocument();
    expect(screen.getByText(t.notAcknowledgeable)).toBeInTheDocument();
  });

  it("offers no acknowledgement for a record that was not read", async () => {
    invoke.mockResolvedValue(
      makePage({
        runs: [
          makeRun({
            availability: "notInspected",
            status: "corrupt",
            terminal: null,
            problem: "linked",
            needsAttention: true,
            acknowledgeable: false,
          }),
        ],
      }),
    );
    render(<HistoryPage />);
    expect(await screen.findByText(t.availability.notInspected)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: t.acknowledge })).not.toBeInTheDocument();
  });

  it("acknowledges by run id and reloads, without touching anything else", async () => {
    const run = makeRun({
      status: "interrupted",
      terminal: null,
      needsAttention: true,
      acknowledgeable: true,
      problem: "unfinished",
    });
    invoke
      .mockResolvedValueOnce(makePage({ runs: [run] }))
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce(makePage({ runs: [{ ...run, acknowledged: true }] }));
    render(<HistoryPage />);
    await userEvent.click(await screen.findByRole("button", { name: t.acknowledge }));
    await waitFor(() => expect(screen.getByText(t.acknowledged)).toBeInTheDocument());
    expect(calls().map(([command]) => command)).toEqual([
      "get_cleanup_history",
      "acknowledge_cleanup_run",
      "get_cleanup_history",
    ]);
    expect(calls()[1]?.[1]).toEqual({ planId: ID });
  });

  it("reports a failed acknowledgement and keeps the notice", async () => {
    const run = makeRun({
      status: "corrupt",
      terminal: null,
      needsAttention: true,
      acknowledgeable: true,
      problem: "invalidRecord",
    });
    // Also what Rust answers when the record stopped being readable.
    invoke
      .mockResolvedValueOnce(makePage({ runs: [run] }))
      .mockRejectedValueOnce({ code: "runNotInspected", message: "" });
    render(<HistoryPage />);
    await userEvent.click(await screen.findByRole("button", { name: t.acknowledge }));
    expect(await screen.findByText(t.acknowledgeError)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: t.acknowledge })).toBeEnabled();
    expect(screen.getByText(t.problem(t.problemText.invalidRecord ?? ""))).toBeInTheDocument();
  });

  it("pages through the history", async () => {
    const page0 = makePage({ total: 25, runs: [makeRun()] });
    const page1 = makePage({ page: 1, total: 25, runs: [makeRun({ status: "failed" })] });
    invoke.mockResolvedValueOnce(page0).mockResolvedValueOnce(page1);
    render(<HistoryPage />);
    const nav = await screen.findByRole("navigation", { name: t.pagination });
    expect(within(nav).getByRole("button", { name: t.previous })).toBeDisabled();
    await userEvent.click(within(nav).getByRole("button", { name: t.next }));
    expect(await screen.findByText(t.status.failed)).toBeInTheDocument();
    expect(invoke).toHaveBeenLastCalledWith("get_cleanup_history", { page: 1 });
  });

  it("says when nothing can be recorded and when a limit hid records", async () => {
    invoke.mockResolvedValue(
      makePage({
        runs: [],
        total: 0,
        complete: false,
        storage: { recordable: false, problem: "lowDiskSpace" },
      }),
    );
    render(<HistoryPage />);
    expect(await screen.findByText(t.storage.title)).toBeInTheDocument();
    expect(screen.getByText(new RegExp(t.storage.problem.lowDiskSpace))).toBeInTheDocument();
    expect(screen.getByText(t.incomplete)).toBeInTheDocument();
    expect(screen.getByText(t.emptyTitle)).toBeInTheDocument();
  });

  it("reports the acknowledgement limit apart from record storage", async () => {
    invoke.mockResolvedValue(makePage({ acknowledgements: "limitReached" }));
    render(<HistoryPage />);
    expect(await screen.findByText(t.acknowledgements.limitReached)).toBeInTheDocument();
    // Records can still be stored: no contradictory storage notice.
    expect(screen.queryByText(t.storage.title)).not.toBeInTheDocument();
  });

  it("says when the review marks could not be read", async () => {
    invoke.mockResolvedValue(makePage({ acknowledgements: "unavailable" }));
    render(<HistoryPage />);
    expect(await screen.findByText(t.acknowledgements.unavailable)).toBeInTheDocument();
  });

  it("lists files refused before acting with their recorded cause", async () => {
    const run = messages.cleanupPage.run;
    invoke.mockResolvedValue(
      makePage({
        runs: [
          makeRun({
            rejections: [
              {
                candidateId: "a",
                name: "thumbcache_48.db",
                reason: "productionRejected",
                productionBlocked: "formatNotRecognized",
              },
              {
                candidateId: "b",
                name: "thumbcache_96.db",
                reason: "inUse",
                productionBlocked: null,
              },
            ],
          }),
        ],
      }),
    );
    render(<HistoryPage />);
    expect(await screen.findByText(t.rejectionsTitle)).toBeInTheDocument();
    expect(
      screen.getByText(new RegExp(run.production.block.formatNotRecognized)),
    ).toBeInTheDocument();
    expect(screen.getByText(new RegExp(run.reason.inUse))).toBeInTheDocument();
  });

  it("says an empty record cannot tell what happened", async () => {
    invoke.mockResolvedValue(
      makePage({
        runs: [
          makeRun({ status: "corrupt", terminal: null, problem: "empty", needsAttention: true }),
        ],
      }),
    );
    render(<HistoryPage />);
    expect(await screen.findByText(t.status.corrupt)).toBeInTheDocument();
    expect(screen.getByText(t.problem(t.problemText.empty ?? "missing text"))).toBeInTheDocument();
  });

  it("reports a failed read with a retry", async () => {
    invoke.mockRejectedValueOnce(new Error("io")).mockResolvedValueOnce(makePage());
    render(<HistoryPage />);
    await userEvent.click(await screen.findByRole("button", { name: t.retry }));
    expect(await screen.findByText(t.status.completed)).toBeInTheDocument();
  });
});

describe("HistoryNotice", () => {
  const n = messages.dashboard.historyNotice;

  it("stays hidden when nothing needs attention", async () => {
    invoke.mockResolvedValue(makePage());
    const { container } = render(<HistoryNotice onOpen={() => undefined} />);
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });

  it("keeps uncertainty visible when the history cannot be read", async () => {
    invoke.mockRejectedValue(new Error("io"));
    render(<HistoryNotice />);
    expect(await screen.findByText(n.unavailable)).toBeInTheDocument();
  });

  it("points to Historial for unacknowledged problems and exhausted storage", async () => {
    invoke.mockResolvedValue(
      makePage({ attention: 2, storage: { recordable: false, problem: "storageFull" } }),
    );
    const onOpen = vi.fn();
    render(<HistoryNotice onOpen={onOpen} />);
    expect(await screen.findByText(new RegExp(n.attention(2)))).toBeInTheDocument();
    expect(screen.getByText(new RegExp(n.storage))).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: n.open }));
    expect(onOpen).toHaveBeenCalledOnce();
  });
});
