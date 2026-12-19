import { useId } from "react";
import { ClipboardList } from "lucide-react";
import { Button } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import { MAX_PLAN_ITEMS } from "../../shared/ipc/cleanup";
import type { CandidateSelection } from "./useSelection";

interface SelectionSummaryProps {
  selection: CandidateSelection;
  busy: boolean;
  /** A plan or a simulation is on screen: the selection waits. */
  locked: boolean;
  onPrepare: () => void;
}

/** Count and estimated size of the selection, with the action that builds a plan. */
export function SelectionSummary({ selection, busy, locked, onPrepare }: SelectionSummaryProps) {
  const t = messages.cleanupPage.selection;
  const titleId = useId();
  const size = formatBytes(selection.bytes) ?? messages.common.noValue;

  return (
    <section
      aria-labelledby={titleId}
      className="flex flex-wrap items-center justify-between gap-4 rounded-lg border border-ridge bg-slate px-6 py-4"
    >
      <div className="min-w-0">
        <h2 id={titleId} className="text-base font-semibold text-snow">
          {t.title}
        </h2>
        {selection.count === 0 ? (
          <p className="mt-1 text-sm text-mist">{t.none}</p>
        ) : (
          <p className="mt-1 text-sm text-frost" aria-live="polite">
            {t.count(selection.count)} · {t.estimate(size)}
            {selection.partialBytes ? ` (${t.partial})` : ""}
          </p>
        )}
        <p className="mt-1 text-xs text-mist">{t.hint}</p>
        {selection.full ? (
          <p className="mt-1 text-xs text-amber">{t.full(formatCount(MAX_PLAN_ITEMS))}</p>
        ) : null}
      </div>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          variant="ghost"
          disabled={selection.count === 0 || busy || locked}
          onClick={selection.clear}
        >
          {t.clear}
        </Button>
        <Button
          size="sm"
          variant="primary"
          icon={ClipboardList}
          disabled={selection.count === 0 || busy || locked}
          onClick={onPrepare}
        >
          {t.prepare}
        </Button>
      </div>
    </section>
  );
}
