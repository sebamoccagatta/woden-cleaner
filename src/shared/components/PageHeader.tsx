import type { ReactNode } from "react";

export const PAGE_TITLE_ID = "page-title";

export interface PageHeaderProps {
  title: string;
  description?: string;
  /** Right-aligned slot, e.g. a single status indicator. */
  aside?: ReactNode;
}

export function PageHeader({ title, description, aside }: PageHeaderProps) {
  return (
    <header className="mb-6 flex flex-wrap items-end justify-between gap-x-8 gap-y-3 lg:mb-7">
      <div className="min-w-0">
        {/* Focus target after navigation so screen readers announce the new page. */}
        <h1
          id={PAGE_TITLE_ID}
          tabIndex={-1}
          className="font-display text-[2rem] leading-tight font-semibold tracking-tight text-snow focus:outline-none lg:text-4xl"
        >
          {title}
        </h1>
        {description ? (
          <p className="mt-1.5 max-w-3xl text-base text-mist lg:text-lg">{description}</p>
        ) : null}
      </div>
      {aside}
    </header>
  );
}
