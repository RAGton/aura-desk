import { forwardRef, type TextareaHTMLAttributes } from "react";
import { cn } from "../../lib/utils";
import { Field } from "./Field";

export interface TextareaProps
  extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  label?: string;
  hint?: string;
  error?: string;
  containerClassName?: string;
}

export const Textarea = forwardRef<HTMLTextAreaElement, TextareaProps>(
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
          <textarea
            ref={ref}
            id={fieldId}
            required={required}
            aria-invalid={invalid || undefined}
            aria-describedby={ariaDescribedBy ?? describedBy}
            className={cn(
              "w-full rounded-aura-md border bg-aura-surface/80 px-3 py-2 text-sm text-aura-primary placeholder:text-aura-text-muted transition-colors focus-visible:outline-none focus-visible:ring-2 disabled:cursor-not-allowed disabled:opacity-50",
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

Textarea.displayName = "Textarea";
