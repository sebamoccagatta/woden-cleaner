import { StateBadge, type StateKind } from "../../shared/components";
import { messages } from "../../shared/i18n";

interface MetricProps {
  label: string;
  hint: string;
  /** Why there is no figure: never analyzed, or the feature does not exist yet. */
  kind: StateKind;
}

/** No figure is ever invented: until real data exists the value is a dash. */
function Metric({ label, hint, kind }: MetricProps) {
  return (
    <div className="min-w-0 px-6 py-4 first:pl-0 last:pr-0">
      <dt className="flex items-center justify-between gap-3 text-sm font-medium text-mist">
        {label}
        <StateBadge kind={kind} />
      </dt>
      <dd className="mt-2">
        <span
          role="img"
          aria-label={messages.common.noValueLabel}
          className="block font-mono text-4xl leading-none text-frost"
        >
          {messages.common.noValue}
        </span>
        <span className="mt-2.5 block text-sm text-mist">{hint}</span>
      </dd>
    </div>
  );
}

/** Three headline figures laid on the canvas, separated by rules instead of boxed in cards. */
export function MetricsStrip() {
  const t = messages.dashboard.metrics;

  return (
    <section aria-label={t.label} className="border-y border-ridge/70">
      <dl className="grid divide-y divide-ridge/60 @3xl:grid-cols-3 @3xl:divide-x @3xl:divide-y-0">
        <Metric label={t.reclaimable.label} hint={t.reclaimable.hint} kind="notAnalyzed" />
        <Metric label={t.detected.label} hint={t.detected.hint} kind="notAnalyzed" />
        <Metric label={t.lastCleanup.label} hint={t.lastCleanup.hint} kind="notImplemented" />
      </dl>
    </section>
  );
}
