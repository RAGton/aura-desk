import type { ReactNode } from "react";
import { cn } from "../../lib/utils";
import { Skeleton } from "./Skeleton";

export type StatTileAccent =
  | "accent"
  | "secondary"
  | "success"
  | "warning"
  | "danger"
  | "neutral";

export interface StatTileProps {
  label: string;
  value: string | number;
  icon?: ReactNode;
  accent?: StatTileAccent;
  badge?: ReactNode;
  hint?: string;
  loading?: boolean;
  onClick?: () => void;
  className?: string;
}

const ACCENT_TOP_BORDER: Record<StatTileAccent, string> = {
  accent: "border-t-aura-accent/70",
  secondary: "border-t-aura-accent-secondary/70",
  success: "border-t-aura-success/70",
  warning: "border-t-aura-warning/70",
  danger: "border-t-aura-danger/70",
  neutral: "border-t-aura-border/40",
};

const ACCENT_ICON_STYLE: Record<StatTileAccent, string> = {
  accent: "bg-aura-accent/15 text-aura-accent",
  secondary: "bg-aura-accent-secondary/15 text-aura-accent-secondary",
  success: "bg-aura-success/15 text-aura-success",
  warning: "bg-aura-warning/15 text-aura-warning",
  danger: "bg-aura-danger/15 text-aura-danger",
  neutral: "bg-aura-muted/50 text-aura-secondary",
};

const ACCENT_VALUE_STYLE: Record<StatTileAccent, string> = {
  accent: "text-aura-accent",
  secondary: "text-aura-accent-secondary",
  success: "text-aura-success",
  warning: "text-aura-warning",
  danger: "text-aura-danger",
  neutral: "text-aura-primary",
};

export function StatTile({
  label,
  value,
  icon,
  accent = "accent",
  badge,
  hint,
  loading = false,
  onClick,
  className,
}: StatTileProps) {
  const baseClass = cn(
    "rounded-aura-lg border border-aura-border/15 border-t-2 bg-aura-surface p-4 text-left shadow-aura-surface transition-colors duration-150 space-y-2",
    ACCENT_TOP_BORDER[accent],
    onClick &&
      "w-full cursor-pointer hover:border-aura-border-strong/50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus focus-visible:ring-offset-2 focus-visible:ring-offset-aura-canvas",
    className,
  );

  const content = loading ? (
    <Skeleton lines={2} />
  ) : (
    <>
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-medium text-aura-secondary truncate">
          {label}
        </span>
        {icon && (
          <span
            aria-hidden="true"
            className={cn(
              "inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-aura-md",
              ACCENT_ICON_STYLE[accent],
            )}
          >
            {icon}
          </span>
        )}
      </div>
      <div className="flex items-baseline justify-between gap-2">
        <span
          className={cn(
            "text-2xl font-bold tracking-tight tabular-nums",
            ACCENT_VALUE_STYLE[accent],
          )}
        >
          {value}
        </span>
        {badge}
      </div>
      {hint && <p className="text-[11px] text-aura-text-muted truncate">{hint}</p>}
    </>
  );

  if (onClick) {
    return (
      <button type="button" onClick={onClick} className={baseClass}>
        {content}
      </button>
    );
  }

  return <div className={baseClass}>{content}</div>;
}
