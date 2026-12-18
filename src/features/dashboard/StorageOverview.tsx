import { HardDrive } from "lucide-react";
import { Card, EmptyState } from "../../shared/components";
import { messages } from "../../shared/i18n";
import type { StorageInfo } from "../../shared/ipc/system";
import { DriveList } from "../system-overview";
import type { OverviewStatus } from "../system-overview/useSystemOverviewSource";

/** Local volumes read from the machine, with loading, unavailable and empty states. */
export function StorageOverview({
  status,
  storage,
}: {
  status: OverviewStatus;
  storage: StorageInfo | null;
}) {
  const t = messages.dashboard.storage;

  return (
    <Card title={t.title}>
      {status === "loading" ? (
        <p role="status" className="text-sm text-mist">
          {messages.overview.loadingDrives}
        </p>
      ) : storage === null ? (
        <p className="text-sm text-mist">
          <span role="img" aria-label={messages.common.noValueLabel} className="font-mono">
            {messages.common.noValue}
          </span>
        </p>
      ) : storage.drives.length === 0 ? (
        <EmptyState
          kind="noResults"
          icon={HardDrive}
          title={t.emptyTitle}
          description={t.emptyDescription}
          className="my-auto"
        />
      ) : (
        <DriveList drives={storage.drives} />
      )}
    </Card>
  );
}
