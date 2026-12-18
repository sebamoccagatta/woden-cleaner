import { useId, type ReactNode } from "react";
import { cx } from "./cx";

export interface CardProps {
  title: string;
  /** Element aligned to the right of the title, e.g. a Badge or an action. */
  aside?: ReactNode;
  className?: string;
  /** Extra classes for the body, e.g. to remove padding for edge-to-edge lists. */
  bodyClassName?: string;
  children: ReactNode;
}

/** Titled panel. Depth comes only from the border and one surface step. */
export function Card({ title, aside, className, bodyClassName, children }: CardProps) {
  const titleId = useId();

  return (
    <section
      aria-labelledby={titleId}
      className={cx("flex min-w-0 flex-col rounded-lg border border-ridge bg-slate", className)}
    >
      <div className="flex items-center justify-between gap-3 border-b border-ridge/60 px-6 py-3.5">
        <h2 id={titleId} className="truncate text-base font-semibold text-snow">
          {title}
        </h2>
        {aside}
      </div>
      <div className={cx("flex flex-1 flex-col px-6 py-4", bodyClassName)}>{children}</div>
    </section>
  );
}
