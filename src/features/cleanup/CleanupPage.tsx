import { useId, useState } from "react";
import { BrushCleaning, Check, Trash2 } from "lucide-react";
import { Button, EmptyState, PageHeader } from "../../shared/components";
import { formatTime } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { ScanCategoryId, ScanSummary } from "../../shared/ipc/scan";
import { CandidateList, CategoryReports, ScanOutcome, ScanProgress, useScan } from "../scan";
import { useCleanup } from "./CleanupProvider";
import { flowErrorText } from "./describe";
import { PlanPanel } from "./PlanPanel";
import { SelectionSummary } from "./SelectionSummary";

/** First category with something to review, so the list opens on real results. */
function defaultCategory(summary: ScanSummary): ScanCategoryId | null {
  const withCandidates = summary.categories.find(
    (report) => report.candidates + report.protected + report.notVerifiable > 0,
  );
  return (withCandidates ?? summary.categories[0])?.category ?? null;
}

function NoResults() {
  const copy = messages.sections.cleanup;
  return (
    <div className="grid gap-x-12 gap-y-8 rounded-lg border border-dashed border-ridge px-8 py-10 @3xl:grid-cols-[minmax(0,3fr)_minmax(0,2fr)] @3xl:items-center">
      <EmptyState
        size="default"
        kind="notAnalyzed"
        icon={BrushCleaning}
        title={copy.emptyTitle}
        description={copy.emptyDescription}
      />
      <ul className="flex flex-col gap-3 border-t border-ridge/60 pt-6 @3xl:border-t-0 @3xl:border-l @3xl:pt-0 @3xl:pl-10">
        {copy.capabilities.map((capability) => (
          <li key={capability} className="flex items-start gap-3 text-base text-frost">
            <Check aria-hidden="true" className="mt-1 size-4 shrink-0 text-ice" strokeWidth={2} />
            {capability}
          </li>
        ))}
      </ul>
    </div>
  );
}

function Results({ summary }: { summary: ScanSummary }) {
  const t = messages.cleanupPage;
  const titleId = useId();
  const [chosen, setChosen] = useState<ScanCategoryId | null>(null);
  const available = summary.categories.map((report) => report.category);
  const selected = chosen && available.includes(chosen) ? chosen : defaultCategory(summary);
  // Both are keyed by the session (a new scan drops the selection and the
  // plan) and kept above the section, so navigating away hides nothing.
  const { selection, flow } = useCleanup();
  const locked = flow.step === "simulating" || flow.step === "simulated";

  return (
    <div className="flex flex-col gap-6">
      <section
        aria-labelledby={titleId}
        className="rounded-lg border border-ridge bg-slate px-6 py-5"
      >
        <div className="flex flex-wrap items-baseline justify-between gap-3">
          <h2 id={titleId} className="text-base font-semibold text-snow">
            {t.resultsTitle}
          </h2>
          <span className="text-sm text-mist">{t.startedAt(formatTime(summary.startedAt))}</span>
        </div>
        <div className="mt-3">
          <ScanOutcome summary={summary} />
        </div>
      </section>

      <SelectionSummary
        selection={selection}
        busy={flow.busy}
        locked={locked}
        onPrepare={flow.create}
      />
      {flow.error ? (
        <p role="alert" className="text-sm text-ember">
          {flowErrorText(flow.error.action, flow.error.error)}
        </p>
      ) : null}
      <PlanPanel flow={flow} />

      <CategoryReports reports={summary.categories} selected={selected} onSelect={setChosen} />

      {selected ? (
        <CandidateList
          key={`${summary.sessionId}:${selected}`}
          sessionId={summary.sessionId}
          category={selected}
          report={summary.categories.find((report) => report.category === selected)}
          selection={locked ? { ...selection, full: true } : selection}
        />
      ) : null}

      <p className="text-sm text-mist">{messages.scan.disclaimer}</p>
    </div>
  );
}

/**
 * Limpieza: review of the latest scan, selection by candidate id, plan preview
 * and simulation. Real deletion is disabled: the header button never enables.
 */
export function CleanupPage() {
  const copy = messages.sections.cleanup;
  const t = messages.cleanupPage;
  const { status, summary, isActive } = useScan();
  const helperId = useId();

  return (
    <>
      <PageHeader
        title={copy.label}
        description={copy.description}
        aside={
          <div className="flex max-w-md flex-col items-end gap-2">
            <Button variant="primary" icon={Trash2} disabled aria-describedby={helperId}>
              {t.cleanAction}
            </Button>
            <p id={helperId} className="text-right text-sm text-mist">
              {t.cleanUnavailable}
            </p>
          </div>
        }
      />

      {isActive && status ? (
        <div className="rounded-lg border border-ridge bg-slate px-6 py-5">
          <ScanProgress status={status} />
        </div>
      ) : summary ? (
        <Results summary={summary} />
      ) : (
        <NoResults />
      )}
    </>
  );
}
