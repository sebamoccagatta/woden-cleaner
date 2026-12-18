import { useId } from "react";
import { ScanSearch } from "lucide-react";
import { Button, RuneMark } from "../../shared/components";
import { messages } from "../../shared/i18n";

/** Main call to action of the dashboard: the one place the eye lands first. */
export function ScanPanel() {
  const t = messages.dashboard.scan;
  const titleId = useId();
  const helperId = useId();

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

      <div className="relative max-w-3xl">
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

        <div className="mt-5 flex flex-wrap items-center gap-x-5 gap-y-3">
          {/* Disabled until feat/scan-engine lands: no scan runs, automatically or otherwise. */}
          <Button
            variant="primary"
            size="lg"
            icon={ScanSearch}
            disabled
            aria-describedby={helperId}
          >
            {t.action}
          </Button>
          <p id={helperId} className="text-sm text-mist">
            {t.actionUnavailable}
          </p>
        </div>
      </div>
    </section>
  );
}
