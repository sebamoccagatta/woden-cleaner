import { PageHeader, StatusIndicator, type Status } from "../../shared/components";
import { messages } from "../../shared/i18n";
import type { ScanState } from "../../shared/ipc/scan";
import { HistoryNotice } from "../history/HistoryNotice";
import { useScan } from "../scan";
import { OverviewNotice, RefreshControl, useSystemOverview } from "../system-overview";
import { ActivityPanel } from "./ActivityPanel";
import { MetricsStrip } from "./MetricsStrip";
import { SafetyStrip } from "./SafetyStrip";
import { ScanPanel } from "./ScanPanel";
import { StorageOverview } from "./StorageOverview";
import { SystemInfo } from "./SystemInfo";

function engineStatus(state: ScanState | undefined): { status: Status; text: string } {
  const engine = messages.dashboard.engine;
  if (state === "running") return { status: "active", text: engine.running };
  if (state === "cancelling") return { status: "warning", text: engine.cancelling };
  return { status: "idle", text: engine.ready };
}

interface DashboardPageProps {
  /** Opens the Limpieza section. */
  onReview?: () => void;
  /** Opens the Historial section. */
  onOpenHistory?: () => void;
}

export function DashboardPage({ onReview, onOpenHistory }: DashboardPageProps) {
  const home = messages.sections.home;
  const overview = useSystemOverview();
  const scan = useScan();
  const engine = engineStatus(scan.status?.state);

  return (
    <>
      <PageHeader
        title={home.label}
        description={home.description}
        aside={
          <div className="flex flex-wrap items-center justify-end gap-x-6 gap-y-3">
            <RefreshControl state={overview} />
            <StatusIndicator
              status={engine.status}
              label={`${messages.dashboard.engine.label}: ${engine.text}`}
            />
          </div>
        }
      />

      <OverviewNotice state={overview} />

      <div className="flex flex-col gap-6">
        <HistoryNotice onOpen={onOpenHistory} />
        <ScanPanel onReview={onReview} />
        <MetricsStrip summary={scan.isActive ? null : scan.summary} />

        <div className="grid gap-6 @4xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
          <StorageOverview status={overview.status} storage={overview.data?.storage ?? null} />
          <SystemInfo status={overview.status} data={overview.data} />
        </div>

        <ActivityPanel />
        <SafetyStrip />
      </div>
    </>
  );
}
