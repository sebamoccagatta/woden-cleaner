import { Badge, Button, type Tone } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount, formatDate, formatTime } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import type { RunStatus, RunSummary } from "../../shared/ipc/history";

const t = messages.historyPage;
/** Outcome and strict-rule texts, shared with the simulation results. */
const outcomeText = messages.cleanupPage.run;

const statusTone: Record<RunStatus, Tone> = {
  activityUnknown: "warning",
  corrupt: "danger",
  uncertain: "danger",
  interrupted: "warning",
  failed: "danger",
  cancelled: "neutral",
  completed: "success",
};

function bytes(value: number | null): string {
  return (value === null ? null : formatBytes(value)) ?? messages.common.noValue;
}

interface RunEntryProps {
  run: RunSummary;
  acknowledging: boolean;
  acknowledgeFailed: boolean;
  onAcknowledge: (planId: string) => void;
}

/** One recorded execution: status, date, counts, sizes and uncertain operations. */
export function RunEntry({ run, acknowledging, acknowledgeFailed, onAcknowledge }: RunEntryProps) {
  const hint = t.statusHint[run.status];
  const when =
    run.startedAt === null
      ? t.noDate
      : t.startedAt(formatDate(run.startedAt), formatTime(run.startedAt));
  // A terminal state shown next to a status that differs from it (for
  // example a cancelled run with uncertain operations).
  const showTerminal = run.terminal !== null && run.status !== run.terminal;

  return (
    <li className="border-b border-ridge/60 px-6 py-4 last:border-b-0">
      <div className="flex flex-wrap items-start justify-between gap-x-6 gap-y-2">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <Badge tone={statusTone[run.status]}>{t.status[run.status]}</Badge>
            {run.needsAttention && run.acknowledged ? (
              <Badge tone="neutral">{t.acknowledged}</Badge>
            ) : null}
            <span className="text-sm text-frost">{when}</span>
          </div>
          {run.availability !== "readable" ? (
            <p className="mt-1.5 text-sm text-frost">{t.availability[run.availability]}</p>
          ) : null}
          {run.needsAttention && !run.acknowledged && !run.acknowledgeable ? (
            <p className="mt-1 text-sm text-mist">{t.notAcknowledgeable}</p>
          ) : null}
          {hint ? <p className="mt-1.5 text-sm text-frost">{hint}</p> : null}
          {showTerminal && run.terminal ? (
            <p className="mt-1 text-sm text-mist">{t.terminal(t.terminalState[run.terminal])}</p>
          ) : null}
        </div>
        {run.acknowledgeable && !run.acknowledged ? (
          <Button size="sm" disabled={acknowledging} onClick={() => onAcknowledge(run.planId)}>
            {acknowledging ? t.acknowledging : t.acknowledge}
          </Button>
        ) : null}
      </div>

      <div className="mt-3 grid gap-1 text-sm text-frost">
        {run.files !== null ? <p>{t.files(run.files)}</p> : null}
        <p>
          {t.counts(formatCount(run.deleted), formatCount(run.skipped), formatCount(run.failed))}
        </p>
        <p>{t.estimated(bytes(run.estimatedAllocatedBytes))}</p>
        <p>{t.observed(bytes(run.deletedAllocatedBytes))}</p>
        {run.freeSpaceBefore !== null || run.freeSpaceAfter !== null ? (
          <p>{t.freeSpace(bytes(run.freeSpaceBefore), bytes(run.freeSpaceAfter))}</p>
        ) : null}
      </div>

      {run.problem ? (
        <p className="mt-2 text-sm text-amber">
          {t.problem(t.problemText[run.problem] ?? run.problem)}
        </p>
      ) : null}

      {run.uncertain.length > 0 ? (
        <div className="mt-3">
          <h3 className="text-sm font-medium text-ember">{t.uncertainTitle}</h3>
          <ul className="mt-1 max-h-48 overflow-y-auto text-sm text-frost">
            {run.uncertain.map((item) => (
              <li key={item.candidateId}>
                <span className="font-mono">{item.name}</span>: {t.uncertainReason[item.reason]}
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      {run.rejections.length > 0 ? (
        <div className="mt-3">
          <h3 className="text-sm font-medium text-frost">{t.rejectionsTitle}</h3>
          <ul className="mt-1 max-h-48 overflow-y-auto text-sm text-mist">
            {run.rejections.map((item) => (
              <li key={item.candidateId}>
                <span className="font-mono">{item.name}</span>:{" "}
                {item.productionBlocked
                  ? outcomeText.production.block[item.productionBlocked]
                  : outcomeText.reason[item.reason]}
              </li>
            ))}
          </ul>
        </div>
      ) : null}

      {acknowledgeFailed ? (
        <p role="alert" className="mt-2 text-sm text-ember">
          {t.acknowledgeError}
        </p>
      ) : null}

      <p className="mt-2 font-mono text-xs text-mist">{t.reference(run.planId)}</p>
    </li>
  );
}
