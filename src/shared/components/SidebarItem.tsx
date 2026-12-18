import type { LucideIcon } from "lucide-react";
import { cx } from "./cx";

export interface SidebarItemProps {
  icon: LucideIcon;
  label: string;
  active: boolean;
  onSelect: () => void;
}

/**
 * Navigation entry. Below the `lg` breakpoint the sidebar collapses to an icon
 * rail: the label stays in the accessibility tree (sr-only) and as a tooltip.
 */
export function SidebarItem({ icon: Icon, label, active, onSelect }: SidebarItemProps) {
  return (
    <button
      type="button"
      onClick={onSelect}
      aria-current={active ? "page" : undefined}
      title={label}
      className={cx(
        "relative flex h-11 w-full items-center justify-center gap-3.5 rounded-md px-3 text-[0.9375rem] lg:justify-start",
        "transition-colors duration-150 ease-(--ease-quiet)",
        active
          ? "bg-slate-raised font-medium text-snow"
          : "text-mist hover:bg-slate hover:text-snow active:text-snow",
      )}
    >
      {/* Active rail: a thin ice stave, echoing the rune mark. */}
      <span
        aria-hidden="true"
        className={cx(
          "absolute inset-y-2 left-0 w-0.5 rounded-full bg-ice transition-opacity duration-150",
          active ? "opacity-100" : "opacity-0",
        )}
      />
      <Icon
        aria-hidden="true"
        className={cx("size-5 shrink-0", active ? "text-ice" : "text-current")}
        strokeWidth={1.75}
      />
      <span className="sr-only truncate lg:not-sr-only">{label}</span>
    </button>
  );
}
