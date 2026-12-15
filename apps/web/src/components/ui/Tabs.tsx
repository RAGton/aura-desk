import { useId, useRef, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "../../lib/utils";

export interface TabItem<T extends string = string> {
  id: T;
  label: string;
  icon?: ReactNode;
  badge?: ReactNode;
  disabled?: boolean;
  testId?: string;
}

export interface TabsProps<T extends string = string> {
  items: ReadonlyArray<TabItem<T>>;
  value: T;
  onChange: (value: T) => void;
  ariaLabel: string;
  variant?: "segmented" | "underline";
  className?: string;
}

export function Tabs<T extends string = string>({
  items,
  value,
  onChange,
  ariaLabel,
  variant = "segmented",
  className,
}: TabsProps<T>) {
  const baseId = useId();
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleKeyDown = (e: KeyboardEvent<HTMLButtonElement>, idx: number) => {
    const enabledIndices = items
      .map((item, i) => (item.disabled ? -1 : i))
      .filter((i) => i !== -1);
    if (enabledIndices.length === 0) return;

    const currentPos = enabledIndices.indexOf(idx);
    let nextIndex: number | null = null;

    if (e.key === "ArrowRight") {
      nextIndex = enabledIndices[(currentPos + 1) % enabledIndices.length];
    } else if (e.key === "ArrowLeft") {
      nextIndex =
        enabledIndices[
          (currentPos - 1 + enabledIndices.length) % enabledIndices.length
        ];
    } else if (e.key === "Home") {
      nextIndex = enabledIndices[0];
    } else if (e.key === "End") {
      nextIndex = enabledIndices[enabledIndices.length - 1];
    }

    if (nextIndex !== null) {
      e.preventDefault();
      const target = items[nextIndex];
      if (target) {
        onChange(target.id);
        tabRefs.current[nextIndex]?.focus();
      }
    }
  };

  return (
    <div
      role="tablist"
      aria-label={ariaLabel}
      className={cn(
        variant === "segmented"
          ? "inline-flex max-w-full flex-wrap items-center gap-1 rounded-aura-lg border border-aura-border/20 bg-aura-surface p-1"
          : "flex w-full flex-wrap items-center gap-1 border-b border-aura-border/20",
        className,
      )}
    >
      {items.map((item, idx) => {
        const selected = item.id === value;
        return (
          <button
            key={item.id}
            ref={(el) => {
              tabRefs.current[idx] = el;
            }}
            id={`${baseId}-tab-${item.id}`}
            data-testid={item.testId}
            type="button"
            role="tab"
            aria-selected={selected}
            disabled={item.disabled}
            tabIndex={selected ? 0 : -1}
            onClick={() => onChange(item.id)}
            onKeyDown={(e) => handleKeyDown(e, idx)}
            className={cn(
              "inline-flex items-center gap-2 whitespace-nowrap text-xs font-medium transition-colors duration-150 select-none touch-manipulation cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus disabled:pointer-events-none disabled:opacity-50",
              variant === "segmented"
                ? cn(
                    "min-h-8 rounded-aura-md px-3 py-1.5",
                    selected
                      ? "bg-aura-accent text-aura-inverse shadow-sm font-semibold"
                      : "text-aura-secondary hover:bg-aura-muted/50 hover:text-aura-primary",
                  )
                : cn(
                    "min-h-9 border-b-2 px-3.5 py-2 -mb-px",
                    selected
                      ? "border-aura-accent text-aura-accent font-semibold"
                      : "border-transparent text-aura-secondary hover:border-aura-border-strong/40 hover:text-aura-primary",
                  ),
            )}
          >
            {item.icon && (
              <span className="shrink-0" aria-hidden="true">
                {item.icon}
              </span>
            )}
            <span>{item.label}</span>
            {item.badge !== undefined && item.badge !== null && (
              <span className="shrink-0">{item.badge}</span>
            )}
          </button>
        );
      })}
    </div>
  );
}
