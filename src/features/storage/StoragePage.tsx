import { HardDrive } from "lucide-react";
import { Card, EmptyState, PageHeader, ProgressBar } from "../../shared/components";
import { formatBytes, formatPercent } from "../../shared/format/bytes";
import { messages } from "../../shared/i18n";
import { PlaceholderPanel } from "../../app/SectionPlaceholder";
import {
  DriveList,
  OverviewNotice,
  RefreshControl,
  summarizeStorage,
  useSystemOverview,
  occupancyLevel,
} from "../system-overview";

const toneByLevel = { normal: "info", warning: "warning", critical: "danger" } as const;

function Figure({ label, value }: { label: string; value: string | null }) {
  return (
    <div className="min-w-0">
      <dt className="text-sm text-mist">{label}</dt>
      <dd className="mt-1 font-mono text-2xl text-frost">{value ?? messages.common.noValue}</dd>
    </div>
  );
}

/**
 * Storage section. Shares the volumes read by the dashboard and shows their
 * totals; folder, large-file and duplicate analysis stays pending (no scan runs here).
 */
export function StoragePage() {
  const copy = messages.sections.storage;
  const t = messages.storagePage;
  const drivesCopy = messages.dashboard.storage;
  const overview = useSystemOverview();
  const drives = overview.data?.storage?.drives ?? null;
  const summary = drives ? summarizeStorage(drives) : null;

  return (
    <>
      <PageHeader
        title={copy.label}
        description={copy.description}
        aside={<RefreshControl state={overview} />}
      />

      <OverviewNotice state={overview} />

      <div className="flex flex-col gap-6">
        {summary ? (
          <section aria-label={t.summaryLabel} className="border-y border-ridge/70 py-5">
            <dl className="grid gap-x-8 gap-y-4 @xl:grid-cols-3">
              <Figure label={t.total} value={formatBytes(summary.totalBytes)} />
              <Figure label={t.used} value={formatBytes(summary.usedBytes)} />
              <Figure label={t.free} value={formatBytes(summary.availableBytes)} />
            </dl>
            <ProgressBar
              className="mt-5"
              label={t.volumes(summary.counted)}
              value={summary.usedBytes}
              max={summary.totalBytes}
              valueText={drivesCopy.percentUsed(formatPercent(summary.usedPercent) ?? "")}
              unavailableText={messages.common.noValueLabel}
              tone={toneByLevel[occupancyLevel(summary.usedPercent)]}
            />
            <p className="mt-3 text-sm text-mist">{t.note}</p>
            {summary.excluded > 0 ? (
              <p className="mt-1 text-sm text-amber">{t.excluded(summary.excluded)}</p>
            ) : null}
          </section>
        ) : null}

        <Card title={t.drivesTitle}>
          {overview.status === "loading" ? (
            <p role="status" className="text-sm text-mist">
              {messages.overview.loadingDrives}
            </p>
          ) : drives === null ? (
            <p className="text-sm text-mist">
              <span role="img" aria-label={messages.common.noValueLabel} className="font-mono">
                {messages.common.noValue}
              </span>
            </p>
          ) : drives.length === 0 ? (
            <EmptyState
              kind="noResults"
              icon={HardDrive}
              title={drivesCopy.emptyTitle}
              description={drivesCopy.emptyDescription}
            />
          ) : (
            <DriveList drives={drives} />
          )}
        </Card>

        <PlaceholderPanel id="storage" />
      </div>
    </>
  );
}
