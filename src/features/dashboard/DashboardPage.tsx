import { PageHeader, StatusIndicator } from "../../shared/components";
import { messages } from "../../shared/i18n";
import { OverviewNotice, RefreshControl, useSystemOverview } from "../system-overview";
import { ActivityPanel } from "./ActivityPanel";
import { MetricsStrip } from "./MetricsStrip";
import { SafetyStrip } from "./SafetyStrip";
import { ScanPanel } from "./ScanPanel";
import { StorageOverview } from "./StorageOverview";
import { SystemInfo } from "./SystemInfo";

export function DashboardPage() {
  const home = messages.sections.home;
  const engine = messages.dashboard.engine;
  const overview = useSystemOverview();

  return (
    <>
      <PageHeader
        title={home.label}
        description={home.description}
        aside={
          <div className="flex flex-wrap items-center justify-end gap-x-6 gap-y-3">
            <RefreshControl state={overview} />
            <StatusIndicator status="idle" label={`${engine.label}: ${engine.unavailable}`} />
          </div>
        }
      />

      <OverviewNotice state={overview} />

      <div className="flex flex-col gap-6">
        <ScanPanel />
        <MetricsStrip />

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
