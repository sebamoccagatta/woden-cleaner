import { cx } from "./cx";

/**
 * Woden mark: the Ansuz rune (ᚨ), traditionally associated with Odin/Woden.
 * Drawn as strokes so it stays crisp at any Windows display scale.
 *
 * Single swap point for the identity: when the official Woden Cleaner icon
 * exists, replace the paths here (and regenerate the application icons with
 * `pnpm tauri icon <source>`). No other component embeds the logo.
 */
export function RuneMark({
  className,
  strokeWidth = 2,
}: {
  className?: string;
  strokeWidth?: number;
}) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="square"
      aria-hidden="true"
      className={className}
    >
      <path d="M9 3.5v17" />
      <path d="M9 4.5l6.5 4.5" />
      <path d="M9 10l6.5 4.5" />
    </svg>
  );
}

export interface BrandMarkProps {
  name: string;
  product: string;
  /**
   * Show only the rune below the `lg` breakpoint (collapsed sidebar). The name
   * stays available to assistive tech.
   */
  collapsible?: boolean;
  className?: string;
}

/** Rune tile + wordmark lockup. */
export function BrandMark({ name, product, collapsible, className }: BrandMarkProps) {
  return (
    <div className={cx("flex min-w-0 items-center gap-3", className)}>
      <span className="flex size-10 shrink-0 items-center justify-center rounded-md border border-ice/40 bg-ice/5 text-ice">
        <RuneMark className="size-6" />
      </span>
      <div className={cx("min-w-0", collapsible && "sr-only lg:not-sr-only")}>
        <p className="font-display text-lg leading-none font-semibold tracking-[0.18em] text-snow uppercase">
          {name}
        </p>
        <p className="mt-1 font-mono text-xs leading-none tracking-[0.3em] text-ice uppercase">
          {product}
        </p>
      </div>
    </div>
  );
}
