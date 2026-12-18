import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { DashboardPage } from "./DashboardPage";
import type { DriveInfo } from "./types";
import { messages } from "../../shared/i18n";

const GIB = 1024 ** 3;

// Test-only fixture: proves the layout can render real drives once a service provides them.
const drives: readonly DriveInfo[] = [
  { id: "d1", label: "Sistema", mountPoint: "C:", totalBytes: 500 * GIB, usedBytes: 200 * GIB },
  { id: "d2", label: "Datos", mountPoint: "D:", totalBytes: 1000 * GIB, usedBytes: 900 * GIB },
];

describe("DashboardPage", () => {
  it("disables the scan action because no scan engine exists yet", () => {
    render(<DashboardPage />);
    const action = screen.getByRole("button", { name: messages.dashboard.scan.action });
    expect(action).toBeDisabled();
    expect(action).toHaveAccessibleDescription(messages.dashboard.scan.actionUnavailable);
  });

  it("shows the engine status once, in the page header", () => {
    render(<DashboardPage />);
    const { label, unavailable } = messages.dashboard.engine;
    expect(screen.getAllByText(`${label}: ${unavailable}`)).toHaveLength(1);
  });

  it("never shows fabricated figures: metrics and system fields are dashes", () => {
    render(<DashboardPage />);
    const metrics = screen.getByRole("region", { name: messages.dashboard.metrics.label });
    expect(
      within(metrics).getAllByRole("img", { name: messages.common.noValueLabel }),
    ).toHaveLength(3);

    const system = screen.getByRole("region", { name: messages.dashboard.system.title });
    expect(within(system).getAllByRole("img", { name: messages.common.noValueLabel })).toHaveLength(
      4,
    );
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
  });

  it("tells 'not analyzed' apart from 'feature not implemented' and never claims 'no results'", () => {
    render(<DashboardPage />);
    const metrics = screen.getByRole("region", { name: messages.dashboard.metrics.label });
    expect(within(metrics).getAllByText(messages.states.notAnalyzed.label)).toHaveLength(2);
    expect(within(metrics).getAllByText(messages.states.notImplemented.label)).toHaveLength(1);
    // "No results" means an analysis ran and found nothing: impossible while no engine exists.
    expect(screen.queryByText(messages.states.noResults.label)).not.toBeInTheDocument();
  });

  it("marks the scan button as inert with a dashed border", () => {
    render(<DashboardPage />);
    const action = screen.getByRole("button", { name: messages.dashboard.scan.action });
    expect(action).toHaveClass("disabled:border-dashed", "disabled:cursor-not-allowed");
  });

  it("shows a single empty state for storage when there are no drives", () => {
    render(<DashboardPage />);
    expect(screen.getByText(messages.dashboard.storage.emptyTitle)).toBeInTheDocument();
  });

  it("renders one gauge per drive when the service provides them", () => {
    render(<DashboardPage drives={drives} />);
    expect(screen.queryByText(messages.dashboard.storage.emptyTitle)).not.toBeInTheDocument();

    const gauges = screen.getAllByRole("progressbar");
    expect(gauges).toHaveLength(2);
    expect(screen.getByRole("progressbar", { name: "Sistema (C:)" })).toHaveAttribute(
      "aria-valuenow",
      String(200 * GIB),
    );
    expect(screen.getByText("200.0 GB de 500.0 GB")).toBeInTheDocument();
    expect(screen.getByText("300.0 GB libres")).toBeInTheDocument();
  });

  it("keeps the safety pledges, including their full sentence for assistive tech", () => {
    render(<DashboardPage />);
    const safety = screen.getByRole("region", { name: messages.dashboard.safety.label });
    for (const item of messages.dashboard.safety.items) {
      expect(within(safety).getByText(item.title, { exact: false })).toBeInTheDocument();
      expect(within(safety).getByText(item.description, { exact: false })).toBeInTheDocument();
    }
  });
});
