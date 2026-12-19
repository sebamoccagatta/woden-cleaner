import { Badge } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount, formatDuration } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { IncompleteReason, ScanSummary } from "../../shared/ipc/scan";
import { outcomeOf, outcomeTone, tallyNotes } from "./describe";

function reasonText(reason: IncompleteReason, summary: ScanSummary): string {
  const t = messages.scan.incomplete;
  switch (reason) {
    case "entryLimit":
      return t.entryLimit(formatCount(summary.limits.maxEntries));
    case "candidateLimit":
      return t.candidateLimit(formatCount(summary.limits.maxCandidates));
    default:
      return t[reason];
  }
}

/** Headline of a finished session: complete or partial, totals, and why it is incomplete. */
export function ScanOutcome({ summary }: { summary: ScanSummary }) {
  const t = messages.scan;
  const outcome = outcomeOf(summary);
  const { totals } = summary;

  return (
    <div className="min-w-0">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <Badge tone={outcomeTone[outcome]}>{t.outcome[outcome]}</Badge>
        <span className="font-mono text-sm text-mist tabular-nums">
          {formatDuration(summary.durationMs)}
        </span>
      </div>
      {outcome === "failed" ? (
        <p className="mt-2 text-sm text-mist">{t.outcome.failedDescription}</p>
      ) : (
        <p className="mt-2 text-base text-frost">
          {totals.candidates + totals.protected + totals.notVerifiable === 0
            ? t.outcome.nothingFound
            : [
                t.stats.candidates(totals.candidates),
                t.stats.reclaimable(
                  formatBytes(totals.reclaimableBytes) ?? messages.common.noValue,
                ),
                t.stats.examined(totals.filesExamined),
              ].join(" · ")}
        </p>
      )}
      {outcome !== "failed"
        ? tallyNotes(totals).map((note) => (
            <p key={note} className="mt-1 text-sm text-mist">
              {note}
            </p>
          ))
        : null}
      {summary.incompleteReasons.length > 0 ? (
        <div className="mt-3 rounded-md border border-amber/30 bg-amber/5 px-4 py-3">
          <p className="text-sm font-medium text-amber">{t.incomplete.title}</p>
          <ul className="mt-1 list-disc pl-5 text-sm text-frost">
            {summary.incompleteReasons.map((reason) => (
              <li key={reason}>{reasonText(reason, summary)}</li>
            ))}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
