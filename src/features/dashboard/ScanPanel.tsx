import { useId } from "react";
import { ArrowRight, ScanSearch, Square } from "lucide-react";
import { Button, RuneMark } from "../../shared/components";
import { messages } from "../../shared/i18n";
import { CategoryPicker, ScanOutcome, ScanProgress, useScan } from "../scan";

interface ScanPanelProps {
  /** Opens the Limpieza section to review the results. */
  onReview?: () => void;
}

/**
 * Main call to action of the dashboard. A scan only starts when the user asks
 * for it: nothing runs on startup.
 */
export function ScanPanel({ onReview }: ScanPanelProps) {
  const t = messages.dashboard.scan;
  const scan = useScan();
  const titleId = useId();
  const helperId = useId();
  const { status, summary, error, isActive, isStarting, selection } = scan;
  const cancelling = status?.state === "cancelling";
  const nothingSelected = selection.length === 0;
  const errorText =
    error?.kind === "start"
      ? messages.scan.errors.start
      : error?.kind === "cancel"
        ? messages.scan.errors.cancel
        : error
          ? messages.scan.errors.status
          : null;

  return (
    <section
      aria-labelledby={titleId}
      className="relative overflow-hidden rounded-lg border border-ice/25 bg-slate px-8 py-6 lg:px-10 lg:py-7"
    >
      {/* Engraved rune: decorative, low contrast, sits behind the content. */}
      <RuneMark
        strokeWidth={0.6}
        className="pointer-events-none absolute top-1/2 -right-6 size-[22rem] -translate-y-1/2 text-ice opacity-[0.09]"
      />

      <div className="relative max-w-4xl">
        <p className="font-mono text-sm tracking-wider text-ice uppercase">{t.eyebrow}</p>
        <h2
          id={titleId}
          className="mt-2 font-display text-3xl leading-tight font-semibold tracking-tight text-snow"
        >
          {t.title}
        </h2>
        <p className="mt-2 max-w-2xl text-lg leading-snug text-frost">{t.description}</p>

        <ol aria-label={t.stepsLabel} className="mt-5 flex flex-wrap items-center gap-x-3 gap-y-2">
          {t.steps.map((step, index) => (
            <li key={step} className="flex items-center gap-3 text-base text-mist">
              {index > 0 ? <span aria-hidden="true" className="h-px w-6 bg-ridge sm:w-10" /> : null}
              <span className="font-mono text-ice">{index + 1}</span>
              {step}
            </li>
          ))}
        </ol>

        <div className="mt-5">
          {isActive && status ? (
            <ScanProgress status={status} />
          ) : (
            <CategoryPicker selection={selection} onToggle={scan.toggle} disabled={isStarting} />
          )}
        </div>

        <div className="mt-5 flex flex-wrap items-center gap-x-5 gap-y-3">
          {isActive ? (
            <Button
              variant="secondary"
              size="lg"
              icon={Square}
              disabled={cancelling}
              onClick={scan.cancel}
            >
              {cancelling ? t.cancelling : t.cancel}
            </Button>
          ) : (
            <Button
              variant="primary"
              size="lg"
              icon={ScanSearch}
              disabled={isStarting || nothingSelected || status === null}
              aria-describedby={helperId}
              onClick={scan.start}
            >
              {t.action}
            </Button>
          )}
          {!isActive && summary && onReview ? (
            <Button variant="ghost" size="lg" icon={ArrowRight} onClick={onReview}>
              {t.review}
            </Button>
          ) : null}
          <p id={helperId} className="text-sm text-mist">
            {nothingSelected && !isActive ? t.noCategory : t.helper}
          </p>
        </div>

        {errorText ? (
          <p role="alert" className="mt-3 text-sm text-ember">
            {errorText}
          </p>
        ) : null}

        {!isActive && summary ? (
          <div className="mt-5 border-t border-ridge/60 pt-4">
            <ScanOutcome summary={summary} />
          </div>
        ) : null}
      </div>
    </section>
  );
}
