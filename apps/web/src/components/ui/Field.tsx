import { useId, type ReactNode } from "react";
import { cn } from "../../lib/utils";

export interface FieldRenderProps {
  id: string;
  describedBy: string | undefined;
  invalid: boolean;
}

export interface FieldProps {
  label?: string;
  hint?: string;
  error?: string;
  /** Marks the field as required — the label gets the marker, the control
   *  keeps its own `required` attribute. */
  required?: boolean;
  containerClassName?: string;
  id?: string;
  children: (props: FieldRenderProps) => ReactNode;
}

/**
 * The label / hint / error shell shared by every form control.
 *
 * Input, Select and Textarea used to carry their own copy of this block,
 * which is how the three of them drifted apart on spacing, on the error
 * tone and on the `aria-describedby` wiring. The control now only decides
 * what it looks like; the field decides how it is announced.
 */
export function Field({
  label,
  hint,
  error,
  required = false,
  containerClassName,
  id,
  children,
}: FieldProps) {
  const generatedId = useId();
  const fieldId = id ?? generatedId;
  const hintId = hint ? `${fieldId}-hint` : undefined;
  const errorId = error ? `${fieldId}-error` : undefined;
  const describedBy = [hintId, errorId].filter(Boolean).join(" ") || undefined;

  return (
    <div className={cn("flex flex-col gap-1.5", containerClassName)}>
      {label && (
        <label
          htmlFor={fieldId}
          className={cn(
            "text-xs font-medium text-aura-secondary",
            required && "aura-field-required",
          )}
        >
          {label}
        </label>
      )}
      {children({ id: fieldId, describedBy, invalid: Boolean(error) })}
      {hint && !error && (
        <p id={hintId} className="text-xs text-aura-text-muted">
          {hint}
        </p>
      )}
      {error && (
        <p id={errorId} role="alert" className="text-xs text-aura-danger">
          {error}
        </p>
      )}
    </div>
  );
}
