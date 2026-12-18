import { PageHeader, StatusIndicator } from "../../shared/components";
import { messages } from "../../shared/i18n";
import { ActivityPanel } from "./ActivityPanel";
import { MetricsStrip } from "./MetricsStrip";
import { SafetyStrip } from "./SafetyStrip";
import { ScanPanel } from "./ScanPanel";
import { StorageOverview } from "./StorageOverview";
import { SystemInfo } from "./SystemInfo";
import type { DriveInfo } from "./types";

const NO_DRIVES: readonly DriveInfo[] = [];

export interface DashboardPageProps {
  /** Filled by the system-information service once it exists. */
  drives?: readonly DriveInfo[];
}

export function DashboardPage({ drives = NO_DRIVES }: DashboardPageProps) {
  const home = messages.sections.home;
  const engine = messages.dashboard.engine;

  return (
    <>
      <PageHeader
        title={home.label}
        description={home.description}
        aside={<StatusIndicator status="idle" label={`${engine.label}: ${engine.unavailable}`} />}
      />

      <div className="flex flex-col gap-6">
        <ScanPanel />
        <MetricsStrip />

        <div className="grid gap-6 @4xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
          <StorageOverview drives={drives} />
          <SystemInfo />
        </div>

        <ActivityPanel />
        <SafetyStrip />
      </div>
    </>
  );
}
