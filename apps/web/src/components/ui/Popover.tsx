import { useEffect, useId, useRef, type ReactNode } from "react";
import { cn } from "../../lib/utils";

export interface PopoverProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  trigger: ReactNode;
  children: ReactNode;
  align?: "start" | "end";
  side?: "bottom" | "top";
  className?: string;
  panelClassName?: string;
  ariaLabel?: string;
}

export function Popover({
  open,
  onOpenChange,
  trigger,
  children,
  align = "end",
  side = "bottom",
  className,
  panelClassName,
  ariaLabel,
}: PopoverProps) {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const panelId = useId();

  useEffect(() => {
    if (!open) return;

    const handlePointerDown = (event: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) {
        onOpenChange(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onOpenChange(false);
      }
    };

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open, onOpenChange]);

  return (
    <div ref={rootRef} className={cn("relative inline-flex", className)}>
      <div
        aria-controls={open ? panelId : undefined}
        aria-expanded={open}
        className="inline-flex"
      >
        {trigger}
      </div>

      {open && (
        <div
          id={panelId}
          role="region"
          aria-label={ariaLabel}
          className={cn(
            "absolute z-50 min-w-[200px] rounded-aura-lg border border-aura-border/25 bg-aura-surface/95 p-2.5 text-aura-primary shadow-aura-elevated backdrop-blur-xl",
            side === "bottom" ? "top-full mt-2" : "bottom-full mb-2",
            align === "end" ? "right-0" : "left-0",
            panelClassName,
          )}
        >
          {children}
        </div>
      )}
    </div>
  );
}
