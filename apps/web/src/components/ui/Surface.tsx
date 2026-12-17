import { cva, type VariantProps } from "class-variance-authority";
import { forwardRef, type HTMLAttributes } from "react";
import { cn } from "../../lib/utils";

export const surfaceVariants = cva(
  "rounded-aura-lg border transition-colors duration-150",
  {
    variants: {
      variant: {
        surface:
          "border-aura-border/15 bg-aura-surface text-aura-primary shadow-aura-surface",
        elevated:
          "border-aura-border/25 bg-aura-elevated text-aura-primary",
        overlay:
          "border-aura-border/25 bg-aura-surface/95 text-aura-primary shadow-aura-elevated backdrop-blur-xl",
      },
      padding: {
        none: "p-0",
        sm: "p-3",
        md: "p-4 sm:p-5",
        lg: "p-5 sm:p-6",
      },
      interactive: {
        true: "hover:border-aura-border-strong/50",
        false: "",
      },
    },
    defaultVariants: {
      variant: "surface",
      padding: "md",
      interactive: false,
    },
  },
);

export interface SurfaceProps
  extends HTMLAttributes<HTMLDivElement>,
    VariantProps<typeof surfaceVariants> {}

export const Surface = forwardRef<HTMLDivElement, SurfaceProps>(
  ({ className, variant, padding, interactive, ...props }, ref) => {
    return (
      <div
        ref={ref}
        className={cn(
          surfaceVariants({ variant, padding, interactive }),
          className,
        )}
        {...props}
      />
    );
  },
);

Surface.displayName = "Surface";
