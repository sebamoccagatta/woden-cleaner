import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { messages } from "../../shared/i18n";
import { deferred, makeDrive, makeOverview } from "../../tests/overviewFixtures";
import { SystemOverviewProvider } from "../system-overview";
import { fetchSystemOverview } from "../system-overview/service";
import { StoragePage } from "./StoragePage";

vi.mock("../system-overview/service", () => ({ fetchSystemOverview: vi.fn() }));
const fetchMock = vi.mocked(fetchSystemOverview);

function renderStorage() {
  return render(
    <SystemOverviewProvider>
      <StoragePage />
    </SystemOverviewProvider>,
  );
}

const t = messages.storagePage;

beforeEach(() => {
  fetchMock.mockReset();
  fetchMock.mockResolvedValue(makeOverview());
});

describe("StoragePage", () => {
  it("summarizes the volumes it shares with the dashboard", async () => {
    renderStorage();
    const summary = await screen.findByRole("region", { name: t.summaryLabel });

    expect(within(summary).getByText("1,5 TiB")).toBeInTheDocument();
    expect(within(summary).getByText("1,1 TiB")).toBeInTheDocument();
    expect(within(summary).getByText("400,0 GiB")).toBeInTheDocument();
    expect(within(summary).getByRole("progressbar", { name: t.volumes(2) })).toBeInTheDocument();
    expect(within(summary).getByText(t.note)).toBeInTheDocument();
  });

  it("lists every volume and keeps the folder analysis marked as pending", async () => {
    renderStorage();
    expect(await screen.findByRole("progressbar", { name: "Datos (D:)" })).toBeInTheDocument();
    expect(screen.getByText(messages.sections.storage.emptyTitle)).toBeInTheDocument();
    expect(screen.getAllByText(messages.states.notImplemented.label)).toHaveLength(1);
    for (const capability of messages.sections.storage.capabilities) {
      expect(screen.getByText(capability)).toBeInTheDocument();
    }
  });

  it("does not count volumes without readable capacity and says so", async () => {
    fetchMock.mockResolvedValue(
      makeOverview({
        storage: {
          drives: [makeDrive(), makeDrive({ id: "vol-x", letter: "X:", capacity: null })],
        },
      }),
    );
    renderStorage();
    const summary = await screen.findByRole("region", { name: t.summaryLabel });
    expect(within(summary).getByText(t.excluded(1))).toBeInTheDocument();
    expect(within(summary).getByText("500,0 GiB")).toBeInTheDocument();
  });

  it("shows no totals while there is nothing to total", async () => {
    fetchMock.mockResolvedValue(makeOverview({ storage: { drives: [] } }));
    renderStorage();
    expect(await screen.findByText(messages.dashboard.storage.emptyTitle)).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: t.summaryLabel })).toBeNull();
  });

  it("shows the loading state, then a recoverable error with retry", async () => {
    const user = userEvent.setup();
    const pending = deferred<ReturnType<typeof makeOverview>>();
    fetchMock.mockReturnValueOnce(pending.promise).mockResolvedValue(makeOverview());
    renderStorage();
    expect(screen.getByText(messages.overview.loadingDrives)).toBeInTheDocument();

    pending.reject(new Error("boom"));
    const alert = await screen.findByRole("alert");
    await user.click(within(alert).getByRole("button", { name: messages.overview.retry }));
    expect(await screen.findByRole("progressbar", { name: "Windows (C:)" })).toBeInTheDocument();
  });
});
