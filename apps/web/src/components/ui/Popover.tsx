import { useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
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
  panelTestId?: string;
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
  panelTestId,
  ariaLabel,
}: PopoverProps) {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLDivElement | null>(null);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const panelId = useId();
  const [fixedStyle, setFixedStyle] = useState<CSSProperties | null>(null);

  useLayoutEffect(() => {
    if (!open) {
      setFixedStyle(null);
      return;
    }

    const updatePosition = () => {
      const triggerEl = triggerRef.current;
      const panelEl = panelRef.current;
      if (!triggerEl || !panelEl || typeof window === "undefined") return;

      const tRect = triggerEl.getBoundingClientRect();
      const pRect = panelEl.getBoundingClientRect();
      // JSDOM fallback: keep static CSS classes when layout boxes are 0x0
      if (tRect.width === 0 && tRect.height === 0) {
        setFixedStyle(null);
        return;
      }

      const margin = 8;
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      const panelW = pRect.width || 224;
      const panelH = pRect.height || 180;

      let left = align === "end" ? tRect.right - panelW : tRect.left;
      left = Math.max(margin, Math.min(left, vw - panelW - margin));

      let top =
        side === "bottom"
          ? tRect.bottom + margin
          : tRect.top - panelH - margin;

      // Flip if overflowing viewport vertically
      if (side === "bottom" && top + panelH > vh - margin && tRect.top - panelH - margin >= margin) {
        top = tRect.top - panelH - margin;
      } else if (side === "top" && top < margin && tRect.bottom + panelH + margin <= vh - margin) {
        top = tRect.bottom + margin;
      }
      top = Math.max(margin, Math.min(top, vh - panelH - margin));

      setFixedStyle({
        position: "fixed",
        top: `${Math.round(top)}px`,
        left: `${Math.round(left)}px`,
        right: "auto",
        bottom: "auto",
        marginTop: 0,
        marginBottom: 0,
      });
    };

    updatePosition();
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [open, align, side]);

  useEffect(() => {
    if (!open) return;

    const handlePointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (
        rootRef.current &&
        !rootRef.current.contains(target) &&
        !(panelRef.current && panelRef.current.contains(target))
      ) {
        onOpenChange(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onOpenChange(false);
        const focusTarget = triggerRef.current?.querySelector<HTMLElement>(
          "button, [href], input, select, textarea, [tabindex]:not([tabindex='-1'])"
        );
        focusTarget?.focus();
      }
    };

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [open, onOpenChange]);

  const panelNode = open ? (
    <div
      ref={panelRef}
      id={panelId}
      role="region"
      data-testid={panelTestId}
      aria-label={ariaLabel}
      style={fixedStyle ?? undefined}
      className={cn(
        "z-50 min-w-[200px] max-w-[calc(100vw-1rem)] rounded-aura-lg border border-aura-border/25 bg-aura-surface/95 p-2.5 text-aura-primary shadow-aura-elevated backdrop-blur-xl",
        !fixedStyle && "absolute",
        !fixedStyle && (side === "bottom" ? "top-full mt-2" : "bottom-full mb-2"),
        !fixedStyle && (align === "end" ? "right-0" : "left-0"),
        panelClassName,
      )}
    >
      {children}
    </div>
  ) : null;

  return (
    <div ref={rootRef} className={cn("relative inline-flex", className)}>
      <div
        ref={triggerRef}
        aria-controls={open ? panelId : undefined}
        aria-expanded={open}
        className="inline-flex"
      >
        {trigger}
      </div>

      {fixedStyle && typeof document !== "undefined" && panelNode
        ? createPortal(panelNode, document.body)
        : panelNode}
    </div>
  );
}
