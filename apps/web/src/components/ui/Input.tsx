import { forwardRef, type InputHTMLAttributes } from "react";
import { cn } from "../../lib/utils";
import { Field } from "./Field";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  label?: string;
  hint?: string;
  error?: string;
  containerClassName?: string;
}

export const Input = forwardRef<HTMLInputElement, InputProps>(
  (
    {
      className,
      containerClassName,
      label,
      hint,
      error,
      id,
      type = "text",
      required,
      "aria-describedby": ariaDescribedBy,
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
          <input
            ref={ref}
            id={fieldId}
            type={type}
            required={required}
            aria-invalid={invalid || undefined}
            aria-describedby={ariaDescribedBy ?? describedBy}
            className={cn(
              "h-9 w-full rounded-aura-md border bg-aura-surface/80 px-3 py-1.5 text-sm text-aura-primary placeholder:text-aura-text-muted transition-colors focus-visible:outline-none focus-visible:ring-2 disabled:cursor-not-allowed disabled:opacity-50",
              invalid
                ? "border-aura-danger/70 focus-visible:ring-aura-danger"
                : "border-aura-border/40 focus-visible:border-aura-focus focus-visible:ring-aura-focus",
              className,
            )}
            {...props}
          />
        )}
      </Field>
    );
  },
);

Input.displayName = "Input";
