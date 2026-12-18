import { HardDrive } from "lucide-react";
import { Card, EmptyState, ProgressBar } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { messages } from "../../shared/i18n";
import type { DriveInfo } from "./types";

function DriveRow({ drive }: { drive: DriveInfo }) {
  const t = messages.dashboard.storage;
  const name = `${drive.label} (${drive.mountPoint})`;
  const used = formatBytes(drive.usedBytes);
  const total = formatBytes(drive.totalBytes);
  const free = formatBytes(Math.max(drive.totalBytes - drive.usedBytes, 0));
  const hasUsage = used !== null && total !== null && drive.totalBytes > 0;

  return (
    <li className="py-4 first:pt-0 last:pb-0">
      <ProgressBar
        label={name}
        value={hasUsage ? drive.usedBytes : null}
        max={drive.totalBytes}
        valueText={hasUsage ? t.usage(used, total) : undefined}
        unavailableText={messages.common.noValueLabel}
      />
      {hasUsage && free !== null ? (
        <p className="mt-1.5 text-sm text-mist">{t.free(free)}</p>
      ) : null}
    </li>
  );
}

/**
 * One row per drive. Takes the list as data so the system-information service
 * can feed it later without touching this layout; today the list is empty.
 */
export function StorageOverview({ drives }: { drives: readonly DriveInfo[] }) {
  const t = messages.dashboard.storage;

  return (
    <Card title={t.title}>
      {drives.length === 0 ? (
        <EmptyState
          kind="notImplemented"
          icon={HardDrive}
          title={t.emptyTitle}
          description={t.emptyDescription}
          className="my-auto"
        />
      ) : (
        <ul className="divide-y divide-ridge/60">
          {drives.map((drive) => (
            <DriveRow key={drive.id} drive={drive} />
          ))}
        </ul>
      )}
    </Card>
  );
}
