import { formatBytes } from "../../shared/format/bytes";
import { formatCount, formatDuration } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { ScanStatus } from "../../shared/ipc/scan";

/**
 * Live counters of a running scan. The total amount of work is unknown until
 * the end, so the bar is indeterminate: no invented percentage.
 */
export function ScanProgress({ status }: { status: ScanStatus }) {
  const t = messages.scan.progress;
  const current = status.currentCategory
    ? messages.scan.categories[status.currentCategory].label
    : messages.common.noValue;
  const fields: [string, string][] = [
    [t.current, current],
    [t.files, formatCount(status.filesExamined)],
    [t.candidates, formatCount(status.candidatesFound)],
    [t.reclaimable, formatBytes(status.reclaimableBytes) ?? messages.common.noValue],
    [t.duration, formatDuration(status.elapsedMs)],
  ];

  return (
    <section aria-label={t.label} className="min-w-0">
      <div
        role="progressbar"
        aria-label={t.label}
        aria-valuetext={t.indeterminate}
        className="relative h-2.5 overflow-hidden rounded-sm bg-fjord-deep"
      >
        <div className="h-full w-1/3 rounded-sm bg-ice/80 motion-safe:animate-pulse" />
        <div aria-hidden="true" className="ruler absolute inset-0" />
      </div>
      <p className="mt-2 text-sm text-mist">{t.indeterminate}</p>
      <dl className="mt-3 grid gap-x-6 gap-y-2 @xl:grid-cols-3 @4xl:grid-cols-5">
        {fields.map(([label, value]) => (
          <div key={label} className="min-w-0">
            <dt className="text-sm text-mist">{label}</dt>
            <dd className="truncate font-mono text-base text-snow tabular-nums">{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
