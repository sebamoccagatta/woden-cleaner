import type { ButtonHTMLAttributes } from "react";
import type { LucideIcon } from "lucide-react";
import { cx } from "./cx";

type ButtonVariant = "primary" | "secondary" | "ghost";
type ButtonSize = "md" | "sm" | "lg";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: LucideIcon;
}

const variantClasses: Record<ButtonVariant, string> = {
  primary:
    "bg-ice text-fjord border-ice hover:bg-ice/90 active:bg-ice/80 disabled:border-dashed disabled:border-mist/50 disabled:bg-fjord-deep disabled:text-mist",
  secondary:
    "bg-slate text-snow border-ridge hover:bg-slate-raised hover:border-mist/40 disabled:border-dashed disabled:border-mist/50 disabled:bg-fjord-deep disabled:text-mist",
  ghost:
    "bg-transparent text-frost border-transparent hover:bg-slate hover:text-snow disabled:text-mist",
};

const sizeClasses: Record<ButtonSize, string> = {
  lg: "h-12 px-6 gap-2.5 text-base",
  md: "h-10 px-4 gap-2 text-sm",
  sm: "h-8 px-3 gap-1.5 text-sm",
};

const iconClasses: Record<ButtonSize, string> = {
  lg: "size-5",
  md: "size-4",
  sm: "size-4",
};

export function Button({
  variant = "secondary",
  size = "md",
  icon: Icon,
  type = "button",
  className,
  children,
  ...props
}: ButtonProps) {
  return (
    <button
      type={type}
      className={cx(
        "inline-flex shrink-0 items-center justify-center rounded-md border font-semibold whitespace-nowrap",
        "transition-colors duration-150 ease-(--ease-quiet)",
        "disabled:cursor-not-allowed disabled:shadow-none",
        variantClasses[variant],
        sizeClasses[size],
        className,
      )}
      {...props}
    >
      {Icon ? (
        <Icon aria-hidden="true" className={cx("shrink-0", iconClasses[size])} strokeWidth={1.75} />
      ) : null}
      {children}
    </button>
  );
}
