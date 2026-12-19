import { act, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { formatBytes } from "../../shared/format/bytes";
import { messages } from "../../shared/i18n";
import { IpcCommandError } from "../../shared/ipc";
import type { ExecutionStatus, PlanPreview } from "../../shared/ipc/cleanup";
import type { Candidate } from "../../shared/ipc/scan";
import { makeCandidate, makeStatus, makeSummary } from "../../tests/scanFixtures";
import { CandidateList } from "../scan/CandidateList";
import { ScanProvider } from "../scan/ScanProvider";
import * as scanService from "../scan/service";
import { CleanupPage } from "./CleanupPage";
import { CleanupProvider } from "./CleanupProvider";
import * as service from "./service";
import { usePlanFlow } from "./usePlanFlow";
import { useSelection } from "./useSelection";

vi.mock("../scan/service", () => ({
  startScan: vi.fn(),
  fetchScanStatus: vi.fn(),
  cancelScan: vi.fn(),
  fetchScanSummary: vi.fn(),
  fetchScanCandidates: vi.fn(),
}));
vi.mock("./service", () => ({
  createCleanupPlan: vi.fn(),
  fetchCleanupPlan: vi.fn(),
  invalidateCleanupPlan: vi.fn(),
  simulateCleanup: vi.fn(),
  fetchCleanupExecution: vi.fn(),
  cancelCleanup: vi.fn(),
}));
const scanApi = vi.mocked(scanService);
const api = vi.mocked(service);

const t = messages.cleanupPage;

const blocked = (index: number): Candidate =>
  makeCandidate(index, {
    name: `notes${index}.log`,
    cleanup: { authorizable: false, rule: null, blocked: "typeNotAuthorized" },
  });

function makePlan(overrides: Partial<PlanPreview> = {}): PlanPreview {
  return {
    planId: "plan-abc",
    scanSessionId: "scan-1",
    state: "ready",
    confirmation: "c0ffee",
    createdAt: Date.now(),
    expiresAt: Date.now() + 10 * 60_000,
    items: [
      {
        candidateId: "c1",
        category: "user-temp",
        rule: "userTempFile",
        name: "file1.tmp",
        displayPath: "C:\\Temp\\file1.tmp",
        logicalBytes: 1000,
        allocatedBytes: 4096,
      },
    ],
    rejected: [{ candidateId: "c9", name: "gone.tmp", reason: "unknownCandidate" }],
    duplicates: 0,
    totals: { files: 1, logicalBytes: 1000, allocatedBytes: 4096 },
    categories: [{ category: "user-temp", files: 1, allocatedBytes: 4096 }],
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const RUNNING: ExecutionStatus = {
  planId: "plan-abc",
  mode: "simulation",
  state: "running",
  processed: 0,
  total: 2,
  report: null,
};

function finished(overrides: Partial<ExecutionStatus["report"] & object> = {}): ExecutionStatus {
  return {
    planId: "plan-abc",
    mode: "simulation",
    state: "completed",
    processed: 2,
    total: 2,
    report: {
      planId: "plan-abc",
      scanSessionId: "scan-1",
      mode: "simulation",
      state: "completed",
      startedAt: 1,
      finishedAt: 2,
      items: [
        {
          candidateId: "c1",
          name: "file1.tmp",
          category: "user-temp",
          outcome: "wouldDelete",
          reason: null,
          blocked: null,
          logicalBytes: 1000,
          allocatedBytes: 4096,
        },
        {
          candidateId: "c2",
          name: "file2.tmp",
          category: "user-temp",
          outcome: "skipped",
          reason: "inUse",
          blocked: null,
          logicalBytes: 1000,
          allocatedBytes: 4096,
        },
      ],
      totals: {
        selected: 2,
        wouldDelete: 1,
        deleted: 0,
        skipped: 1,
        failed: 0,
        logicalBytes: 1000,
        allocatedBytes: 4096,
        freeSpaceBefore: null,
        freeSpaceAfter: null,
      },
      failure: null,
      journalComplete: true,
      ...overrides,
    },
  };
}

beforeEach(() => {
  for (const fn of [...Object.values(scanApi), ...Object.values(api)]) fn.mockReset();
  scanApi.fetchScanStatus.mockResolvedValue(
    makeStatus({ sessionId: "scan-1", state: "completed" }),
  );
  scanApi.fetchScanSummary.mockResolvedValue(makeSummary());
  scanApi.fetchScanCandidates.mockResolvedValue({
    items: [makeCandidate(1), makeCandidate(2), blocked(3)],
    total: 3,
    offset: 0,
    limit: 25,
  });
  api.invalidateCleanupPlan.mockResolvedValue(undefined);
  api.fetchCleanupExecution.mockRejectedValue(
    new IpcCommandError("get_cleanup_execution", { code: "noExecution", message: "x" }),
  );
});

describe("useSelection", () => {
  it("starts empty, accepts only authorizable candidates and sums their size", () => {
    const { result } = renderHook(() => useSelection("scan-1"));
    expect(result.current.count).toBe(0);
    act(() => result.current.toggle(blocked(3)));
    expect(result.current.count).toBe(0);
    act(() => result.current.toggle(makeCandidate(1)));
    act(() => result.current.toggle(makeCandidate(2, { allocatedBytes: null })));
    expect(result.current.ids).toEqual(["c1", "c2"]);
    expect(result.current.bytes).toBe(4096);
    expect(result.current.partialBytes).toBe(true);
    act(() => result.current.toggle(makeCandidate(1)));
    expect(result.current.ids).toEqual(["c2"]);
  });

  it("ignores candidates of another session and drops everything on a new session", () => {
    const { result, rerender } = renderHook(({ session }) => useSelection(session), {
      initialProps: { session: "scan-1" },
    });
    act(() => result.current.toggle(makeCandidate(1, { sessionId: "scan-0" })));
    expect(result.current.count).toBe(0);
    act(() => result.current.toggle(makeCandidate(1)));
    expect(result.current.count).toBe(1);
    rerender({ session: "scan-2" });
    expect(result.current.count).toBe(0);
    expect(result.current.isSelected("c1")).toBe(false);
  });
});

describe("CandidateList selection", () => {
  function Harness() {
    const selection = useSelection("scan-1");
    const [, force] = useState(0);
    return (
      <>
        <span data-testid="count">{selection.count}</span>
        <button type="button" onClick={() => force((n) => n + 1)}>
          refresh
        </button>
        <CandidateList sessionId="scan-1" category="user-temp" selection={selection} />
      </>
    );
  }

  it("shows blocked reasons and keeps the selection across pages and searches", async () => {
    const user = userEvent.setup();
    scanApi.fetchScanCandidates.mockImplementation((_session, _category, query, offset) =>
      Promise.resolve({
        items:
          offset === 0 && query.search === ""
            ? [makeCandidate(1), blocked(3)]
            : [makeCandidate(30 + offset)],
        total: 30,
        offset,
        limit: 25,
      }),
    );
    render(<Harness />);
    const box = await screen.findByRole("checkbox", { name: t.selection.select("file1.tmp") });
    expect(box).not.toBeChecked();
    const blockedBox = screen.getByRole("checkbox", { name: t.selection.select("notes3.log") });
    expect(blockedBox).toBeDisabled();
    expect(screen.getByText(t.selection.blocked(t.blocked.typeNotAuthorized))).toBeInTheDocument();

    await user.click(box);
    expect(screen.getByTestId("count")).toHaveTextContent("1");
    const [next] = screen.getAllByRole("button", { name: messages.scan.list.next });
    await user.click(next);
    expect(
      await screen.findByRole("checkbox", { name: t.selection.select("file55.tmp") }),
    ).not.toBeChecked();
    expect(screen.getByTestId("count")).toHaveTextContent("1");
    const [previous] = screen.getAllByRole("button", { name: messages.scan.list.previous });
    await user.click(previous);
    expect(
      await screen.findByRole("checkbox", { name: t.selection.select("file1.tmp") }),
    ).toBeChecked();
  });
});

describe("CleanupPage plan flow", () => {
  const renderPage = () =>
    render(
      <ScanProvider>
        <CleanupProvider>
          <CleanupPage />
        </CleanupProvider>
      </ScanProvider>,
    );

  async function selectAndPrepare(user: ReturnType<typeof userEvent.setup>) {
    await user.click(
      await screen.findByRole("checkbox", { name: t.selection.select("file1.tmp") }),
    );
    await user.click(screen.getByRole("button", { name: t.selection.prepare }));
  }

  it("never preselects, and keeps real deletion disabled everywhere", async () => {
    renderPage();
    await screen.findByRole("checkbox", { name: t.selection.select("file1.tmp") });
    expect(screen.getByText(t.selection.none)).toBeInTheDocument();
    for (const box of screen.getAllByRole("checkbox")) expect(box).not.toBeChecked();
    expect(screen.getByRole("button", { name: t.selection.prepare })).toBeDisabled();
    const header = screen.getByRole("button", { name: t.cleanAction });
    expect(header).toBeDisabled();
    expect(header).toHaveAccessibleDescription(t.cleanUnavailable);
  });

  it("builds a plan from ids only and previews it with reasons and a warning", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    renderPage();
    await selectAndPrepare(user);

    expect(api.createCleanupPlan).toHaveBeenCalledWith("scan-1", ["c1"]);
    const panel = (await screen.findByText(t.plan.title)).closest("section");
    expect(panel).not.toBeNull();
    const view = within(panel as HTMLElement);
    expect(view.getByText(t.plan.reference("plan-abc"))).toBeInTheDocument();
    expect(
      view.getByText(`${t.plan.files(1)} · ${t.plan.recoverable(formatBytes(4096) ?? "")}`),
    ).toBeInTheDocument();
    expect(view.getByText(`gone.tmp: ${t.blocked.unknownCandidate}`)).toBeInTheDocument();
    expect(view.getByText(t.plan.warning)).toBeInTheDocument();
    const deleteButton = view.getByRole("button", { name: t.plan.deleteAction });
    expect(deleteButton).toBeDisabled();
    expect(deleteButton).toHaveAccessibleDescription(t.plan.disabled);
    // The selection waits while a plan is on screen... but stays editable.
    expect(screen.getByRole("button", { name: t.selection.prepare })).toBeEnabled();
  });

  it("simulates with the exact plan id and confirmation, and reports nothing deleted", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    api.simulateCleanup.mockResolvedValue(finished());
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.simulate }));

    expect(api.simulateCleanup).toHaveBeenCalledWith("plan-abc", "c0ffee");
    expect(await screen.findByText(t.run.nothingDeleted)).toBeInTheDocument();
    expect(screen.getByText(t.run.state.completed)).toBeInTheDocument();
    expect(screen.getByText(`${t.run.wouldDelete(1)} · ${t.run.skipped(1)}`)).toBeInTheDocument();
    expect(screen.getByText(t.run.estimate(formatBytes(4096) ?? ""))).toBeInTheDocument();
    expect(screen.getByText(t.run.reason.inUse, { exact: false })).toBeInTheDocument();
    // A consumed plan offers no way to run it again.
    expect(screen.queryByRole("button", { name: t.plan.simulate })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: t.run.back }));
    expect(screen.queryByText(t.run.title)).not.toBeInTheDocument();
  });

  it("polls a running simulation and lets it be cancelled", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    const running: ExecutionStatus = {
      planId: "plan-abc",
      mode: "simulation",
      state: "running",
      processed: 0,
      total: 2,
      report: null,
    };
    api.simulateCleanup.mockResolvedValue(running);
    api.cancelCleanup.mockResolvedValue({ ...running, state: "cancelling" });
    api.fetchCleanupExecution.mockResolvedValue(
      finished({ state: "cancelled", items: [], totals: { ...finished().report!.totals } }),
    );
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.simulate }));
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: t.run.cancel }));
    expect(api.cancelCleanup).toHaveBeenCalledWith("plan-abc");
    await waitFor(() => expect(api.fetchCleanupExecution).toHaveBeenCalledWith("plan-abc"));
    expect(await screen.findByText(t.run.nothingDeleted)).toBeInTheDocument();
  });

  it("an expired plan cannot be simulated and must be replaced", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan({ expiresAt: Date.now() - 1 }));
    renderPage();
    await selectAndPrepare(user);
    expect(await screen.findByText(t.plan.expired)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: t.plan.simulate })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: t.plan.renew })).toBeEnabled();
  });

  it("a changed selection makes the plan outdated", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    renderPage();
    await selectAndPrepare(user);
    await screen.findByText(t.plan.title);
    await user.click(screen.getByRole("checkbox", { name: t.selection.select("file2.tmp") }));
    expect(screen.getByText(t.plan.outdated)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: t.plan.simulate })).not.toBeInTheDocument();
  });

  it("explains backend refusals by code and discards plans", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    api.simulateCleanup.mockRejectedValue(
      new IpcCommandError("simulate_cleanup", { code: "planConsumed", message: "x" }),
    );
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.simulate }));
    expect(
      await screen.findByText(`${t.errors.simulate} ${t.errors.codes.planConsumed}`),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: t.plan.discard }));
    expect(api.invalidateCleanupPlan).toHaveBeenCalledWith("plan-abc");
    expect(screen.queryByText(t.plan.title)).not.toBeInTheDocument();
  });

  it("keeps discard disabled while a simulation request is pending", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    const reply = deferred<ExecutionStatus>();
    api.simulateCleanup.mockReturnValue(reply.promise);
    api.fetchCleanupExecution.mockResolvedValue(RUNNING);
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.simulate }));
    const discard = screen.getByRole("button", { name: t.plan.discard });
    expect(discard).toBeDisabled();
    await user.click(discard);
    expect(api.invalidateCleanupPlan).not.toHaveBeenCalled();
    await act(async () => reply.resolve(RUNNING));
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: t.run.cancel })).toBeEnabled();
  });

  it("shows an execution accepted while the discard was on its way", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    const reply = deferred<void>();
    api.invalidateCleanupPlan.mockReturnValue(reply.promise);
    api.fetchCleanupExecution.mockResolvedValue(RUNNING);
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.discard }));
    // Pending: the plan stays and nothing else can act on it.
    expect(screen.getByText(t.plan.title)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: t.plan.simulate })).toBeDisabled();
    await act(async () =>
      reply.reject(
        new IpcCommandError("invalidate_cleanup_plan", { code: "planConsumed", message: "x" }),
      ),
    );
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    expect(api.fetchCleanupExecution).toHaveBeenCalledWith("plan-abc");
    expect(screen.getByRole("button", { name: t.run.cancel })).toBeEnabled();
  });

  it("drops the plan only once the backend confirms the discard", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    api.invalidateCleanupPlan.mockRejectedValueOnce(
      new IpcCommandError("invalidate_cleanup_plan", { code: "internal", message: "x" }),
    );
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.discard }));
    expect(await screen.findByText(t.errors.discard)).toBeInTheDocument();
    expect(screen.getByText(t.plan.title)).toBeInTheDocument();
    // An already gone plan is fine to drop.
    api.invalidateCleanupPlan.mockRejectedValueOnce(
      new IpcCommandError("invalidate_cleanup_plan", { code: "planExpired", message: "x" }),
    );
    await user.click(screen.getByRole("button", { name: t.plan.discard }));
    await waitFor(() => expect(screen.queryByText(t.plan.title)).not.toBeInTheDocument());
  });

  it("recovers an execution accepted despite a failed simulate reply", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    api.simulateCleanup.mockRejectedValue(
      new IpcCommandError("simulate_cleanup", { code: "internal", message: "lost reply" }),
    );
    api.fetchCleanupExecution.mockResolvedValue(RUNNING);
    renderPage();
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.simulate }));
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    expect(screen.queryByText(t.errors.simulate)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: t.run.cancel })).toBeEnabled();
  });

  it("keeps a running simulation and its cancel control across navigation", async () => {
    const user = userEvent.setup();
    api.createCleanupPlan.mockResolvedValue(makePlan());
    api.simulateCleanup.mockResolvedValue(RUNNING);
    api.fetchCleanupExecution.mockResolvedValue(RUNNING);
    function Sections() {
      const [shown, setShown] = useState(true);
      return (
        <ScanProvider>
          <CleanupProvider>
            <button type="button" onClick={() => setShown((value) => !value)}>
              navigate
            </button>
            {shown ? <CleanupPage /> : null}
          </CleanupProvider>
        </ScanProvider>
      );
    }
    render(<Sections />);
    await selectAndPrepare(user);
    await user.click(await screen.findByRole("button", { name: t.plan.simulate }));
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "navigate" }));
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "navigate" }));
    expect(await screen.findByRole("progressbar")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: t.run.cancel })).toBeEnabled();
  });
});

describe("usePlanFlow late replies", () => {
  function useFlow(session: string) {
    const selection = useSelection(session);
    return { selection, flow: usePlanFlow(session, selection) };
  }

  it("ignores a simulate reply that arrives after the scan session changed", async () => {
    api.createCleanupPlan.mockResolvedValue(makePlan());
    const reply = deferred<ExecutionStatus>();
    api.simulateCleanup.mockReturnValue(reply.promise);
    const { result, rerender } = renderHook(({ session }) => useFlow(session), {
      initialProps: { session: "scan-1" },
    });
    act(() => result.current.selection.toggle(makeCandidate(1)));
    act(() => result.current.flow.create());
    await waitFor(() => expect(result.current.flow.step).toBe("plan"));
    act(() => result.current.flow.simulate());
    rerender({ session: "scan-2" });
    await act(async () => reply.resolve(RUNNING));
    expect(result.current.flow.step).toBe("idle");
    expect(result.current.flow.execution).toBeNull();
    expect(api.fetchCleanupExecution).not.toHaveBeenCalled();
  });

  it("reports the simulate error when the backend holds no execution", async () => {
    api.createCleanupPlan.mockResolvedValue(makePlan());
    api.simulateCleanup.mockRejectedValue(
      new IpcCommandError("simulate_cleanup", { code: "planConsumed", message: "x" }),
    );
    api.fetchCleanupExecution.mockRejectedValue(
      new IpcCommandError("get_cleanup_execution", { code: "noExecution", message: "x" }),
    );
    const { result } = renderHook(() => useFlow("scan-1"));
    act(() => result.current.selection.toggle(makeCandidate(1)));
    act(() => result.current.flow.create());
    await waitFor(() => expect(result.current.flow.step).toBe("plan"));
    act(() => result.current.flow.simulate());
    await waitFor(() => expect(result.current.flow.error?.action).toBe("simulate"));
    expect(result.current.flow.error?.error.code).toBe("planConsumed");
    expect(result.current.flow.step).toBe("plan");
    expect(result.current.flow.busy).toBe(false);
  });
});
