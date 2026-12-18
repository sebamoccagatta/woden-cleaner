import { cx } from "./cx";

export type Status = "idle" | "active" | "success" | "warning" | "danger";

export interface StatusIndicatorProps {
  status: Status;
  /** Always present: status is never conveyed by color alone. */
  label: string;
  /** Visually hide the label (it remains available to assistive tech). */
  hideLabel?: boolean;
  className?: string;
}

const dotClasses: Record<Status, string> = {
  idle: "border border-stone bg-transparent",
  active: "bg-ice",
  success: "bg-aurora",
  warning: "bg-amber",
  danger: "bg-ember",
};

export function StatusIndicator({ status, label, hideLabel, className }: StatusIndicatorProps) {
  return (
    <span
      data-status={status}
      className={cx("inline-flex min-w-0 items-center gap-2.5 text-sm text-mist", className)}
    >
      <span
        aria-hidden="true"
        className={cx("size-2.5 shrink-0 rounded-full", dotClasses[status])}
      />
      <span className={cx("truncate", hideLabel && "sr-only")}>{label}</span>
    </span>
  );
}
