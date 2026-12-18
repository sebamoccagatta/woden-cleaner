import { Badge, ProgressBar } from "../../shared/components";
import { formatBytes, formatPercent } from "../../shared/format/bytes";
import { messages } from "../../shared/i18n";
import type { DriveInfo } from "../../shared/ipc/system";
import { occupancyLevel, type OccupancyLevel } from "./occupancy";

const t = messages.dashboard.storage;

const toneByLevel = { normal: "info", warning: "warning", critical: "danger" } as const;

function levelBadge(level: OccupancyLevel) {
  if (level === "normal") return null;
  return (
    <Badge tone={toneByLevel[level]}>
      {level === "critical" ? t.levelCritical : t.levelWarning}
    </Badge>
  );
}

function DriveRow({ drive }: { drive: DriveInfo }) {
  const name = t.driveName(drive.label ?? t.unnamed, drive.letter);
  const capacity = drive.capacity;
  const used = capacity ? formatBytes(capacity.usedBytes) : null;
  const total = capacity ? formatBytes(capacity.totalBytes) : null;
  const free = capacity ? formatBytes(capacity.availableBytes) : null;
  const percent = capacity ? formatPercent(capacity.usedPercent) : null;
  const readable = capacity !== null && used !== null && total !== null;
  const level = capacity ? occupancyLevel(capacity.usedPercent) : "normal";
  const kind = drive.storageKind === "unknown" ? null : t.kind[drive.storageKind];
  // Only shown when the whole volume has more free space than the user can use (quota).
  const quotaFree =
    capacity &&
    capacity.volumeFreeBytes !== null &&
    capacity.volumeFreeBytes > capacity.availableBytes
      ? formatBytes(capacity.volumeFreeBytes)
      : null;

  const details = [
    readable && free !== null ? t.free(free) : null,
    readable && percent !== null ? t.percentUsed(percent) : null,
    drive.fileSystem,
    kind,
  ].filter((part): part is string => part !== null);

  return (
    <li className="py-4 first:pt-0 last:pb-0" data-level={level}>
      <div className="mb-2 flex flex-wrap items-center gap-2">
        {drive.isSystem ? <Badge tone="info">{t.systemBadge}</Badge> : null}
        {drive.isRemovable ? <Badge>{t.removableBadge}</Badge> : null}
        {levelBadge(level)}
      </div>
      <ProgressBar
        label={name}
        value={readable ? capacity.usedBytes : null}
        max={capacity?.totalBytes}
        valueText={readable ? t.usage(used, total) : undefined}
        unavailableText={messages.common.noValueLabel}
        tone={toneByLevel[level]}
      />
      {details.length > 0 ? (
        <p className="mt-1.5 text-sm text-mist">{details.join(" · ")}</p>
      ) : null}
      {!readable ? <p className="mt-1.5 text-sm text-amber">{t.capacityUnavailable}</p> : null}
      {readable && quotaFree !== null ? (
        <p className="mt-1.5 text-sm text-mist">{t.volumeFree(quotaFree)}</p>
      ) : null}
    </li>
  );
}

/** One row per local volume, with a gauge, free space and occupancy level. */
export function DriveList({ drives }: { drives: readonly DriveInfo[] }) {
  return (
    <ul className="divide-y divide-ridge/60">
      {drives.map((drive) => (
        <DriveRow key={drive.id} drive={drive} />
      ))}
    </ul>
  );
}
