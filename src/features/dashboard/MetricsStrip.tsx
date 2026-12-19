import { Badge, StateBadge, type StateKind } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { ScanSummary } from "../../shared/ipc/scan";
import { outcomeOf } from "../scan";

interface MetricProps {
  label: string;
  hint: string;
  /** Real figure, or `null` while there is none. */
  value: string | null;
  /** Why there is no figure: never analyzed, or the feature does not exist yet. */
  kind: StateKind;
  /** Shown instead of the state badge when there is a figure. */
  note?: string | null;
}

/** No figure is ever invented: until real data exists the value is a dash. */
function Metric({ label, hint, value, kind, note }: MetricProps) {
  return (
    <div className="min-w-0 px-6 py-4 first:pl-0 last:pr-0">
      <dt className="flex items-center justify-between gap-3 text-sm font-medium text-mist">
        {label}
        {value === null ? (
          <StateBadge kind={kind} />
        ) : note ? (
          <Badge tone="warning">{note}</Badge>
        ) : null}
      </dt>
      <dd className="mt-2">
        {value === null ? (
          <span
            role="img"
            aria-label={messages.common.noValueLabel}
            className="block font-mono text-4xl leading-none text-frost"
          >
            {messages.common.noValue}
          </span>
        ) : (
          <span className="block font-mono text-4xl leading-none text-snow tabular-nums">
            {value}
          </span>
        )}
        <span className="mt-2.5 block text-sm text-mist">{hint}</span>
      </dd>
    </div>
  );
}

/** Three headline figures laid on the canvas, separated by rules instead of boxed in cards. */
export function MetricsStrip({ summary }: { summary: ScanSummary | null }) {
  const t = messages.dashboard.metrics;
  const partial = summary !== null && outcomeOf(summary) !== "completed" ? t.partial : null;
  const reclaimable = summary ? formatBytes(summary.totals.reclaimableBytes) : null;

  return (
    <section aria-label={t.label} className="border-y border-ridge/70">
      <dl className="grid divide-y divide-ridge/60 @3xl:grid-cols-3 @3xl:divide-x @3xl:divide-y-0">
        <Metric
          label={t.reclaimable.label}
          hint={summary ? t.reclaimable.value : t.reclaimable.hint}
          value={reclaimable}
          kind="notAnalyzed"
          note={partial}
        />
        <Metric
          label={t.detected.label}
          hint={summary ? t.detected.value(summary.totals.needsReview) : t.detected.hint}
          value={summary ? formatCount(summary.totals.candidates) : null}
          kind="notAnalyzed"
          note={partial}
        />
        <Metric
          label={t.lastCleanup.label}
          hint={t.lastCleanup.hint}
          value={null}
          kind="notImplemented"
        />
      </dl>
    </section>
  );
}
