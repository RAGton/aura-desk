import { forwardRef, type HTMLAttributes } from "react";
import { cn } from "../../lib/utils";

export type CardVariant = "surface" | "elevated" | "outline" | "ghost";
export type CardRadius = "sm" | "md" | "lg" | "xl";
export type CardPadding = "none" | "sm" | "md" | "lg";

export interface CardProps extends HTMLAttributes<HTMLDivElement> {
  /**
   * The depth of the surface. The app has four levels and each one means
   * something: `surface` is the page panel, `elevated` floats above it (a
   * popover, a focused card), `outline` is a quiet container that does not
   * compete with the content, and `ghost` is a transparent slot.
   */
  variant?: CardVariant;
  radius?: CardRadius;
  padded?: CardPadding;
  /** Adds the lift-on-hover treatment for cards that are actionable. */
  interactive?: boolean;
}

const VARIANT_CLASSES: Record<CardVariant, string> = {
  surface: "aura-glass",
  elevated: "aura-glass-elevated",
  outline: "border border-aura-border/45 bg-aura-surface/45",
  ghost: "border border-transparent bg-transparent",
};

const RADIUS_CLASSES: Record<CardRadius, string> = {
  sm: "rounded-aura-sm",
  md: "rounded-aura-md",
  lg: "rounded-aura-lg",
  xl: "rounded-aura-xl",
};

const PADDING_CLASSES: Record<CardPadding, string> = {
  none: "",
  sm: "p-3",
  md: "p-4",
  lg: "p-5",
};

/**
 * The surface primitive.
 *
 * Before this existed, every panel in the app spelled its own recipe —
 * `rounded-2xl aura-glass`, `rounded-xl aura-glass-pill`, `rounded-xl
 * aura-glass-elevated` — so the same surface came in four different shapes.
 * A card now has one radius ladder and one depth ladder.
 */
export const Card = forwardRef<HTMLDivElement, CardProps>(function Card(
  {
    variant = "surface",
    radius = "lg",
    padded = "md",
    interactive = false,
    className,
    children,
    ...props
  },
  ref,
) {
  return (
    <div
      ref={ref}
      className={cn(
        VARIANT_CLASSES[variant],
        RADIUS_CLASSES[radius],
        PADDING_CLASSES[padded],
        interactive && "aura-card-interactive cursor-pointer",
        className,
      )}
      {...props}
    >
      {children}
    </div>
  );
});

export interface CardHeaderProps extends HTMLAttributes<HTMLDivElement> {
  title: string;
  description?: string;
  actions?: React.ReactNode;
}

export function CardHeader({
  title,
  description,
  actions,
  className,
  ...props
}: CardHeaderProps) {
  return (
    <div
      className={cn(
        "flex items-start justify-between gap-3 border-b border-aura-border/25 pb-3",
        className,
      )}
      {...props}
    >
      <div className="min-w-0">
        <h3 className="truncate text-sm font-semibold text-aura-primary">{title}</h3>
        {description && (
          <p className="mt-0.5 text-xs leading-relaxed text-aura-text-muted">
            {description}
          </p>
        )}
      </div>
      {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
    </div>
  );
}
