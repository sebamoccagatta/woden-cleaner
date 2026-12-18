import { cx } from "./cx";
import type { Tone } from "./Badge";

export interface ProgressBarProps {
  /** Accessible name; also rendered as the visible label. */
  label: string;
  /** Current value, or `null` when the data is not available (no fake numbers). */
  value: number | null;
  max?: number;
  /** Human readable value, e.g. "212 GB de 476 GB". Defaults to a percentage. */
  valueText?: string;
  /** Text shown when `value` is `null`. */
  unavailableText: string;
  tone?: Exclude<Tone, "neutral">;
  className?: string;
}

const fillClasses: Record<Exclude<Tone, "neutral">, string> = {
  info: "bg-ice",
  success: "bg-aurora",
  warning: "bg-amber",
  danger: "bg-ember",
};

/** Track with a measuring-ruler scale: ten divisions, so it reads as a gauge. */
export function ProgressBar({
  label,
  value,
  max = 100,
  valueText,
  unavailableText,
  tone = "info",
  className,
}: ProgressBarProps) {
  const available = value !== null && Number.isFinite(value) && max > 0;
  const clamped = available ? Math.min(Math.max(value, 0), max) : 0;
  const percent = available ? Math.round((clamped / max) * 100) : 0;
  const text = available ? (valueText ?? `${percent} %`) : unavailableText;

  return (
    <div className={cx("min-w-0", className)}>
      <div className="mb-2 flex items-baseline justify-between gap-3 text-sm">
        <span className="truncate text-frost">{label}</span>
        <span
          className={cx("shrink-0 font-mono tabular-nums", available ? "text-snow" : "text-mist")}
        >
          {text}
        </span>
      </div>
      {available ? (
        <div
          role="progressbar"
          aria-label={label}
          aria-valuemin={0}
          aria-valuemax={max}
          aria-valuenow={clamped}
          aria-valuetext={text}
          className="relative h-2.5 overflow-hidden rounded-sm bg-fjord-deep"
        >
          <div
            className={cx(
              "h-full rounded-sm transition-[width] duration-300 ease-(--ease-quiet)",
              fillClasses[tone],
            )}
            style={{ width: `${percent}%` }}
          />
          <div aria-hidden="true" className="ruler absolute inset-0" />
        </div>
      ) : (
        <div
          data-state="unavailable"
          aria-hidden="true"
          className="ruler h-2.5 rounded-sm border border-dashed border-ridge bg-fjord-deep"
        />
      )}
    </div>
  );
}
