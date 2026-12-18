import type { ReactNode } from "react";
import { cx } from "./cx";

export type Tone = "neutral" | "info" | "success" | "warning" | "danger";

export interface BadgeProps {
  tone?: Tone;
  className?: string;
  children: ReactNode;
}

const toneClasses: Record<Tone, string> = {
  neutral: "border-ridge bg-fjord text-mist",
  info: "border-ice/30 bg-ice/10 text-ice",
  success: "border-aurora/30 bg-aurora/10 text-aurora",
  warning: "border-amber/30 bg-amber/10 text-amber",
  danger: "border-ember/30 bg-ember/10 text-ember",
};

export function Badge({ tone = "neutral", className, children }: BadgeProps) {
  return (
    <span
      className={cx(
        "inline-flex shrink-0 items-center rounded-sm border px-2 py-0.5 font-mono text-xs leading-5 whitespace-nowrap",
        toneClasses[tone],
        className,
      )}
    >
      {children}
    </span>
  );
}
