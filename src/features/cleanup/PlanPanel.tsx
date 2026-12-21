import { useId } from "react";
import { FlaskConical, ShieldAlert, Trash2 } from "lucide-react";
import { Badge, Button, ProgressBar, type Tone } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount, formatTime } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { ExecutionStatus, PlanPreview, RunState } from "../../shared/ipc/cleanup";
import type { PlanFlowState } from "./usePlanFlow";

const runTone: Record<RunState, Tone> = {
  running: "info",
  cancelling: "warning",
  completed: "success",
  cancelled: "warning",
  failed: "danger",
};

function bytes(value: number): string {
  return formatBytes(value) ?? messages.common.noValue;
}

function PlanDetails({ plan }: { plan: PlanPreview }) {
  const t = messages.cleanupPage.plan;
  const categoryLabel = (id: PlanPreview["categories"][number]["category"]) =>
    messages.scan.categories[id].label;
  return (
    <>
      <p className="mt-2 text-base text-frost">
        {t.files(plan.totals.files)} · {t.recoverable(bytes(plan.totals.allocatedBytes))}
      </p>
      <div className="mt-3">
        <h3 className="text-sm font-medium text-snow">{t.categoriesTitle}</h3>
        <ul className="mt-1 text-sm text-frost">
          {plan.categories.map((total) => (
            <li key={total.category}>
              {t.categoryLine(
                categoryLabel(total.category),
                t.files(total.files),
                bytes(total.allocatedBytes),
              )}
            </li>
          ))}
        </ul>
      </div>
      <details className="mt-3">
        <summary className="cursor-pointer text-sm font-medium text-snow">{t.itemsTitle}</summary>
        <ul className="mt-1 max-h-64 overflow-y-auto">
          {plan.items.map((item) => (
            <li key={item.candidateId} className="border-b border-ridge/40 py-1 last:border-b-0">
              <p className="truncate font-mono text-sm text-snow">{item.name}</p>
              <p className="truncate text-xs text-mist" title={item.displayPath}>
                {item.displayPath}
              </p>
              <p className="text-xs text-frost">
                {messages.cleanupPage.rule[item.rule]} · {bytes(item.allocatedBytes)}
              </p>
            </li>
          ))}
        </ul>
      </details>
      {plan.rejected.length > 0 ? (
        <div className="mt-3">
          <h3 className="text-sm font-medium text-amber">{t.rejectedTitle}</h3>
          <ul className="mt-1 text-sm text-frost">
            {plan.rejected.map((rejected) => (
              <li key={rejected.candidateId}>
                {rejected.name ?? t.unknownName}: {messages.cleanupPage.blocked[rejected.reason]}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {plan.duplicates > 0 ? (
        <p className="mt-2 text-xs text-mist">{t.duplicates(plan.duplicates)}</p>
      ) : null}
    </>
  );
}

function SimulationResult({ execution }: { execution: ExecutionStatus }) {
  const t = messages.cleanupPage.run;
  const report = execution.report;
  const active = execution.state === "running" || execution.state === "cancelling";

  if (active) {
    return (
      <ProgressBar
        className="mt-3"
        label={t.progress}
        value={execution.processed}
        max={Math.max(execution.total, 1)}
        valueText={t.progressText(formatCount(execution.processed), formatCount(execution.total))}
        unavailableText={messages.common.noValue}
      />
    );
  }
  if (!report) {
    return <p className="mt-3 text-sm text-ember">{t.failedWithoutReport}</p>;
  }
  const skipped = report.items.filter((item) => item.outcome !== "wouldDelete");
  const verdicts = report.items.flatMap((item) =>
    item.production ? [{ name: item.name, verdict: item.production }] : [],
  );
  const satisfied = verdicts.filter(({ verdict }) => verdict.ruleSatisfied).length;
  const failing = verdicts.filter(({ verdict }) => !verdict.ruleSatisfied && verdict.blocked);
  return (
    <div className="mt-3">
      <p className="text-sm font-medium text-aurora">{t.nothingDeleted}</p>
      <p className="mt-1 text-sm text-mist">{t.limits}</p>
      <p className="mt-2 text-base text-frost">
        {[
          t.wouldDelete(report.totals.wouldDelete),
          t.skipped(report.totals.skipped),
          ...(report.totals.failed > 0 ? [t.failed(report.totals.failed)] : []),
        ].join(" · ")}
      </p>
      <p className="mt-1 text-sm text-mist">{t.estimate(bytes(report.totals.allocatedBytes))}</p>
      {skipped.length > 0 ? (
        <div className="mt-3">
          <h3 className="text-sm font-medium text-amber">{t.skippedTitle}</h3>
          <ul className="mt-1 max-h-64 overflow-y-auto text-sm text-frost">
            {skipped.map((item) => (
              <li key={item.candidateId}>
                <span className="font-mono">{item.name}</span>:{" "}
                {item.reason ? t.reason[item.reason] : messages.common.noValue}
                {item.blocked ? ` (${messages.cleanupPage.blocked[item.blocked]})` : ""}
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {verdicts.length > 0 ? (
        <div className="mt-3">
          <h3 className="text-sm font-medium text-frost">{t.production.title}</h3>
          {satisfied > 0 ? (
            <p className="mt-1 text-sm text-mist">{t.production.satisfied(satisfied)}</p>
          ) : null}
          {failing.length > 0 ? (
            <ul className="mt-1 max-h-48 overflow-y-auto text-sm text-frost">
              {failing.map(({ name, verdict }) =>
                verdict.blocked ? (
                  <li key={name}>
                    {t.production.blockedLine(name, t.production.block[verdict.blocked])}
                  </li>
                ) : null,
              )}
            </ul>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/**
 * Confirmation screen of one plan (identified by its id) and the result of
 * its simulation. The real deletion button exists but is always disabled:
 * no command can delete in this version.
 */
export function PlanPanel({ flow }: { flow: PlanFlowState }) {
  const t = messages.cleanupPage.plan;
  const run = messages.cleanupPage.run;
  const titleId = useId();
  const disabledId = useId();
  const plan = flow.plan;
  if (!plan) return null;
  const execution = flow.execution;
  const simulating = flow.step === "simulating";
  const finished = flow.step === "simulated";
  const blocked = flow.expired || flow.outdated;

  return (
    <section
      aria-labelledby={titleId}
      className="rounded-lg border border-ice/40 bg-slate px-6 py-5"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-3">
        <h2 id={titleId} className="text-base font-semibold text-snow">
          {execution ? run.title : t.title}
        </h2>
        {execution ? (
          <Badge tone={runTone[execution.state]}>{run.state[execution.state]}</Badge>
        ) : (
          <span className="text-sm text-mist">{t.expires(formatTime(plan.expiresAt))}</span>
        )}
      </div>
      <p className="mt-1 font-mono text-xs text-mist">{t.reference(plan.planId)}</p>

      {execution ? <SimulationResult execution={execution} /> : <PlanDetails plan={plan} />}

      {!execution ? (
        <div className="mt-4 flex gap-3 rounded-md border border-amber/30 bg-amber/5 px-4 py-3">
          <ShieldAlert aria-hidden="true" className="mt-0.5 size-4 shrink-0 text-amber" />
          <p className="text-sm text-frost">{t.warning}</p>
        </div>
      ) : null}
      {flow.expired ? (
        <p role="alert" className="mt-3 text-sm text-amber">
          {t.expired}
        </p>
      ) : null}
      {flow.outdated && !flow.expired ? (
        <p role="alert" className="mt-3 text-sm text-amber">
          {t.outdated}
        </p>
      ) : null}

      <div className="mt-4 flex flex-wrap items-center gap-2">
        {flow.step === "plan" ? (
          <>
            {blocked ? (
              <Button size="sm" variant="primary" onClick={flow.create} disabled={flow.busy}>
                {t.renew}
              </Button>
            ) : (
              <Button
                size="sm"
                variant="primary"
                icon={FlaskConical}
                onClick={flow.simulate}
                disabled={flow.busy}
              >
                {t.simulate}
              </Button>
            )}
            <Button size="sm" variant="ghost" onClick={flow.discard} disabled={flow.busy}>
              {t.discard}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              icon={Trash2}
              disabled
              aria-describedby={disabledId}
            >
              {t.deleteAction}
            </Button>
          </>
        ) : null}
        {simulating ? (
          <Button
            size="sm"
            variant="ghost"
            onClick={flow.cancel}
            disabled={execution?.state === "cancelling"}
          >
            {run.cancel}
          </Button>
        ) : null}
        {finished ? (
          <Button size="sm" variant="secondary" onClick={flow.reset}>
            {run.back}
          </Button>
        ) : null}
      </div>
      {flow.step === "plan" ? (
        <p id={disabledId} className="mt-2 text-sm text-mist">
          {t.disabled}
        </p>
      ) : null}
    </section>
  );
}
