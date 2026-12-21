import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { messages } from "../../shared/i18n";
import { GIB, deferred, makeOverview } from "../../tests/overviewFixtures";
import { makeStatus, makeSummary } from "../../tests/scanFixtures";
import { ScanProvider } from "../scan";
import * as scanService from "../scan/service";
import { SystemOverviewProvider } from "../system-overview";
import { fetchSystemOverview } from "../system-overview/service";
import { DashboardPage } from "./DashboardPage";

vi.mock("../system-overview/service", () => ({ fetchSystemOverview: vi.fn() }));
vi.mock("../scan/service", () => ({
  startScan: vi.fn(),
  fetchScanStatus: vi.fn(),
  cancelScan: vi.fn(),
  fetchScanSummary: vi.fn(),
  fetchScanCandidates: vi.fn(),
}));
vi.mock("../history/service", () => ({
  fetchCleanupHistory: vi.fn().mockRejectedValue(new Error("not in tests")),
  acknowledgeCleanupRun: vi.fn(),
}));
const fetchMock = vi.mocked(fetchSystemOverview);
const scan = vi.mocked(scanService);

function renderDashboard() {
  return render(
    <SystemOverviewProvider>
      <ScanProvider>
        <DashboardPage />
      </ScanProvider>
    </SystemOverviewProvider>,
  );
}

const systemCard = () => screen.getByRole("region", { name: messages.dashboard.system.title });
const drivesCard = () => screen.getByRole("region", { name: messages.dashboard.storage.title });
const refreshButton = () => screen.getByRole("button", { name: messages.overview.refreshLabel });

beforeEach(() => {
  fetchMock.mockReset();
  fetchMock.mockResolvedValue(makeOverview());
  scan.fetchScanStatus.mockReset().mockResolvedValue(makeStatus());
  scan.startScan.mockReset();
  scan.cancelScan.mockReset();
  scan.fetchScanSummary.mockReset();
});

describe("DashboardPage: scan area", () => {
  it("enables the scan action once the engine answers, and never scans by itself", async () => {
    renderDashboard();
    const action = screen.getByRole("button", { name: messages.dashboard.scan.action });
    await waitFor(() => expect(action).toBeEnabled());
    expect(action).toHaveAccessibleDescription(messages.dashboard.scan.helper);
    expect(scan.startScan).not.toHaveBeenCalled();
    await waitFor(() => expect(refreshButton()).toBeEnabled());
  });

  it("shows the engine status once, in the page header", async () => {
    renderDashboard();
    const { label, ready } = messages.dashboard.engine;
    expect(screen.getAllByText(`${label}: ${ready}`)).toHaveLength(1);
    await waitFor(() => expect(refreshButton()).toBeEnabled());
  });

  it("starts a scan with the selected known categories only", async () => {
    scan.startScan.mockResolvedValue(
      makeStatus({ sessionId: "scan-1", state: "completed", categories: ["user-temp"] }),
    );
    scan.fetchScanSummary.mockResolvedValue(makeSummary());
    const user = userEvent.setup();
    renderDashboard();
    const action = screen.getByRole("button", { name: messages.dashboard.scan.action });
    await waitFor(() => expect(action).toBeEnabled());
    for (const id of ["windows-temp", "thumbnail-cache", "error-reports"] as const) {
      await user.click(
        screen.getByRole("checkbox", { name: new RegExp(messages.scan.categories[id].label) }),
      );
    }
    await user.click(action);
    expect(scan.startScan).toHaveBeenCalledWith(["user-temp"]);
    const metrics = screen.getByRole("region", { name: messages.dashboard.metrics.label });
    await waitFor(() => expect(within(metrics).getByText("3")).toBeInTheDocument());
    expect(within(metrics).getByText("8,0 KiB")).toBeInTheDocument();
    expect(screen.getByText(messages.scan.outcome.completed)).toBeInTheDocument();
  });

  it("blocks starting without categories", async () => {
    const user = userEvent.setup();
    renderDashboard();
    const action = screen.getByRole("button", { name: messages.dashboard.scan.action });
    await waitFor(() => expect(action).toBeEnabled());
    for (const checkbox of screen.getAllByRole("checkbox")) await user.click(checkbox);
    expect(action).toBeDisabled();
    expect(screen.getByText(messages.dashboard.scan.noCategory)).toBeInTheDocument();
  });

  it("shows a start failure without touching anything else", async () => {
    scan.startScan.mockRejectedValue({
      code: "scanAlreadyRunning",
      message: "Ya hay un análisis en curso.",
    });
    const user = userEvent.setup();
    renderDashboard();
    const action = screen.getByRole("button", { name: messages.dashboard.scan.action });
    await waitFor(() => expect(action).toBeEnabled());
    await user.click(action);
    expect(await screen.findByRole("alert")).toHaveTextContent(messages.scan.errors.start);
  });

  it("keeps the analysis metrics as dashes: reading the machine is not a scan", async () => {
    renderDashboard();
    const metrics = screen.getByRole("region", { name: messages.dashboard.metrics.label });
    expect(
      within(metrics).getAllByRole("img", { name: messages.common.noValueLabel }),
    ).toHaveLength(3);
    expect(within(metrics).getAllByText(messages.states.notAnalyzed.label)).toHaveLength(2);
    expect(within(metrics).getAllByText(messages.states.notImplemented.label)).toHaveLength(1);
    await waitFor(() => expect(refreshButton()).toBeEnabled());
  });

  it("keeps the safety pledges, including their full sentence for assistive tech", async () => {
    renderDashboard();
    const safety = screen.getByRole("region", { name: messages.dashboard.safety.label });
    for (const item of messages.dashboard.safety.items) {
      expect(within(safety).getByText(item.title, { exact: false })).toBeInTheDocument();
      expect(within(safety).getByText(item.description, { exact: false })).toBeInTheDocument();
    }
    await waitFor(() => expect(refreshButton()).toBeEnabled());
  });
});

describe("DashboardPage: loading", () => {
  it("shows loading placeholders instead of figures while the first read runs", () => {
    fetchMock.mockReturnValue(deferred<ReturnType<typeof makeOverview>>().promise);
    renderDashboard();

    expect(within(systemCard()).getAllByText(messages.dashboard.system.loadingValue)).toHaveLength(
      4,
    );
    expect(within(drivesCard()).getByText(messages.overview.loadingDrives)).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(refreshButton()).toBeDisabled();
    expect(refreshButton()).toHaveTextContent(messages.overview.refreshing);
  });
});

describe("DashboardPage: loaded data", () => {
  it("shows the real system information", async () => {
    renderDashboard();
    const system = systemCard();

    expect(await within(system).findByText("Windows 11 Pro")).toBeInTheDocument();
    expect(
      within(system).getByText("Versión 24H2 · compilación 26100 · 64 bits (x64)"),
    ).toBeInTheDocument();
    expect(within(system).getByText("Test CPU @ 3.0GHz")).toBeInTheDocument();
    expect(
      within(system).getByText("6 núcleos físicos · 12 procesadores lógicos"),
    ).toBeInTheDocument();
    expect(within(system).getByText("12,0 GiB en uso de 16,0 GiB utilizables")).toBeInTheDocument();
    expect(
      within(system).getByText("75 % de uso · 4,0 GiB disponibles · 16,0 GiB instalados"),
    ).toBeInTheDocument();
    expect(within(system).getByText("TEST-PC")).toBeInTheDocument();
    expect(within(system).queryByRole("img", { name: messages.common.noValueLabel })).toBeNull();
  });

  it("renders one gauge per volume with used, total and free space", async () => {
    renderDashboard();
    const drives = drivesCard();

    expect(
      await within(drives).findByRole("progressbar", { name: "Windows (C:)" }),
    ).toHaveAttribute("aria-valuenow", String(200 * GIB));
    expect(within(drives).getAllByRole("progressbar")).toHaveLength(2);
    expect(within(drives).getByText("200,0 GiB de 500,0 GiB")).toBeInTheDocument();
    expect(
      within(drives).getByText("300,0 GiB libres · 40 % ocupado · NTFS · SSD"),
    ).toBeInTheDocument();
    expect(within(drives).getByText(messages.dashboard.storage.systemBadge)).toBeInTheDocument();
    expect(
      within(drives).getByText("100,0 GiB libres · 90 % ocupado · NTFS · HDD"),
    ).toBeInTheDocument();
  });

  it("shows when the information was last updated", async () => {
    renderDashboard();
    expect(await screen.findByText(/^Actualizado a las \d{2}:\d{2}:\d{2}$/)).toBeInTheDocument();
  });

  it("flags a volume above the warning threshold with text, not only color", async () => {
    renderDashboard();
    const drives = drivesCard();
    await within(drives).findByRole("progressbar", { name: "Datos (D:)" });
    expect(within(drives).getAllByText(messages.dashboard.storage.levelWarning)).toHaveLength(1);
    expect(within(drives).queryByText(messages.dashboard.storage.levelCritical)).toBeNull();
  });

  it("says so when no local volume was detected, as a result and not as a missing feature", async () => {
    fetchMock.mockResolvedValue(makeOverview({ storage: { drives: [] } }));
    renderDashboard();
    expect(
      await within(drivesCard()).findByText(messages.dashboard.storage.emptyTitle),
    ).toBeInTheDocument();
    expect(within(drivesCard()).getByText(messages.states.noResults.label)).toBeInTheDocument();
  });
});

describe("DashboardPage: partial information", () => {
  it("shows what is available, dashes for what is not, and explains the gap", async () => {
    fetchMock.mockResolvedValue(makeOverview({ cpu: null, unavailable: ["cpu"] }));
    renderDashboard();

    expect(await screen.findByText(messages.overview.notice.partialTitle)).toBeInTheDocument();
    expect(
      screen.getByText(messages.overview.notice.partialDescription("procesador")),
    ).toBeInTheDocument();

    const system = systemCard();
    expect(within(system).getByText("Windows 11 Pro")).toBeInTheDocument();
    expect(within(system).getByText("TEST-PC")).toBeInTheDocument();
    expect(within(system).getAllByRole("img", { name: messages.common.noValueLabel })).toHaveLength(
      1,
    );
  });

  it("keeps a volume whose capacity could not be read, without inventing figures", async () => {
    const overview = makeOverview();
    const [first] = overview.storage?.drives ?? [];
    overview.storage = { drives: first ? [{ ...first, capacity: null }] : [] };
    fetchMock.mockResolvedValue(overview);
    renderDashboard();

    const drives = drivesCard();
    expect(
      await within(drives).findByText(messages.dashboard.storage.capacityUnavailable),
    ).toBeInTheDocument();
    expect(within(drives).queryByRole("progressbar")).toBeNull();
    expect(within(drives).getByText("Windows (C:)")).toBeInTheDocument();
  });
});

describe("DashboardPage: errors", () => {
  it("shows a recoverable error when the first read fails and lets the user retry", async () => {
    const user = userEvent.setup();
    fetchMock.mockRejectedValueOnce(new Error("boom")).mockResolvedValueOnce(makeOverview());
    renderDashboard();

    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(messages.overview.notice.errorTitle)).toBeInTheDocument();
    expect(
      within(systemCard()).getAllByRole("img", { name: messages.common.noValueLabel }),
    ).toHaveLength(4);
    expect(screen.queryByText("boom")).not.toBeInTheDocument();

    await user.click(within(alert).getByRole("button", { name: messages.overview.retry }));
    expect(await within(systemCard()).findByText("TEST-PC")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps the last data visible when a refresh fails", async () => {
    const user = userEvent.setup();
    fetchMock.mockResolvedValueOnce(makeOverview()).mockRejectedValueOnce(new Error("boom"));
    renderDashboard();
    await within(systemCard()).findByText("TEST-PC");

    await user.click(refreshButton());
    expect(await screen.findByText(messages.overview.notice.staleTitle)).toBeInTheDocument();
    expect(within(systemCard()).getByText("TEST-PC")).toBeInTheDocument();
    expect(
      screen.getByText(/^Se muestran los datos leídos a las \d{2}:\d{2}:\d{2}\.$/),
    ).toBeInTheDocument();
  });
});

describe("DashboardPage: manual refresh", () => {
  it("reads again on demand and only then", async () => {
    const user = userEvent.setup();
    renderDashboard();
    await within(systemCard()).findByText("TEST-PC");
    expect(fetchMock).toHaveBeenCalledTimes(1);

    fetchMock.mockResolvedValue(makeOverview({ deviceName: "OTHER-PC" }));
    await user.click(refreshButton());
    expect(await within(systemCard()).findByText("OTHER-PC")).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it("prevents duplicate requests: the control is disabled while a read is in flight", async () => {
    const user = userEvent.setup();
    renderDashboard();
    await within(systemCard()).findByText("TEST-PC");

    const pending = deferred<ReturnType<typeof makeOverview>>();
    fetchMock.mockReturnValue(pending.promise);
    await user.click(refreshButton());
    await user.click(refreshButton());
    await user.click(refreshButton());

    expect(refreshButton()).toBeDisabled();
    expect(refreshButton()).toHaveAttribute("aria-busy", "true");
    expect(fetchMock).toHaveBeenCalledTimes(2);

    pending.resolve(makeOverview());
    await waitFor(() => expect(refreshButton()).toBeEnabled());
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });
});
