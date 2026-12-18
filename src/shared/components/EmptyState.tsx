import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";
import { cx } from "./cx";
import { StateBadge, type StateKind } from "./StateBadge";

export interface EmptyStateProps {
  icon: LucideIcon;
  title: string;
  description?: string;
  /** Why there is nothing to show: feature missing, data not analyzed, or analysis found nothing. */
  kind: StateKind;
  action?: ReactNode;
  /** `compact` fits inside panels; `default` is the main content of a page. */
  size?: "compact" | "default";
  className?: string;
}

export function EmptyState({
  icon: Icon,
  title,
  description,
  kind,
  action,
  size = "compact",
  className,
}: EmptyStateProps) {
  const isDefault = size === "default";

  return (
    <div className={cx("flex min-w-0 items-start gap-4", className)}>
      <span
        className={cx(
          "flex shrink-0 items-center justify-center rounded-md border border-ridge bg-fjord text-mist",
          isDefault ? "size-14 text-ice" : "size-10",
        )}
      >
        <Icon
          aria-hidden="true"
          className={isDefault ? "size-7" : "size-5"}
          strokeWidth={isDefault ? 1.5 : 1.75}
        />
      </span>
      <div className="min-w-0">
        <StateBadge kind={kind} className="mb-2" />
        <p
          className={cx(
            "font-medium text-snow",
            isDefault ? "font-display text-xl tracking-tight" : "text-base",
          )}
        >
          {title}
        </p>
        {description ? (
          <p
            className={cx("mt-1.5 leading-relaxed text-mist", isDefault ? "text-base" : "text-sm")}
          >
            {description}
          </p>
        ) : null}
        {action ? <div className="mt-4">{action}</div> : null}
      </div>
    </div>
  );
}
