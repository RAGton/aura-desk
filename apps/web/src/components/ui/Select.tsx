import { forwardRef, type SelectHTMLAttributes } from "react";
import { cn } from "../../lib/utils";
import { Field } from "./Field";

export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  label?: string;
  hint?: string;
  error?: string;
  containerClassName?: string;
}

export const Select = forwardRef<HTMLSelectElement, SelectProps>(
  (
    {
      className,
      containerClassName,
      label,
      hint,
      error,
      id,
      required,
      "aria-describedby": ariaDescribedBy,
      children,
      ...props
    },
    ref,
  ) => {
    return (
      <Field
        label={label}
        hint={hint}
        error={error}
        required={required}
        id={id}
        containerClassName={containerClassName}
      >
        {({ id: fieldId, describedBy, invalid }) => (
          <select
            ref={ref}
            id={fieldId}
            required={required}
            aria-invalid={invalid || undefined}
            aria-describedby={ariaDescribedBy ?? describedBy}
            className={cn(
              "h-9 w-full rounded-aura-md border bg-aura-surface px-3 py-1.5 text-sm text-aura-primary transition-colors touch-manipulation focus-visible:outline-none focus-visible:ring-2 disabled:cursor-not-allowed disabled:opacity-50",
              invalid
                ? "border-aura-danger/70 focus-visible:ring-aura-danger"
                : "border-aura-border/40 focus-visible:border-aura-focus focus-visible:ring-aura-focus",
              className,
            )}
            {...props}
          >
            {children}
          </select>
        )}
      </Field>
    );
  },
);

Select.displayName = "Select";
