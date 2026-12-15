import { useEffect, useState, type ReactNode } from "react";
import { Button, type ButtonProps } from "./Button";

export interface ConfirmButtonProps
  extends Omit<ButtonProps, "onClick" | "children"> {
  label: string;
  confirmLabel: string;
  onConfirm: () => void | Promise<void>;
  confirmVariant?: ButtonProps["variant"];
  timeoutMs?: number;
  icon?: ReactNode;
}

export function ConfirmButton({
  label,
  confirmLabel,
  onConfirm,
  variant = "ghost",
  confirmVariant = "danger",
  size = "sm",
  timeoutMs = 4000,
  icon,
  disabled,
  loading,
  ...props
}: ConfirmButtonProps) {
  const [confirming, setConfirming] = useState(false);

  useEffect(() => {
    if (!confirming) return;
    const timer = window.setTimeout(() => setConfirming(false), timeoutMs);
    return () => window.clearTimeout(timer);
  }, [confirming, timeoutMs]);

  return (
    <Button
      type="button"
      size={size}
      variant={confirming ? confirmVariant : variant}
      disabled={disabled}
      loading={loading}
      data-confirming={confirming ? "true" : "false"}
      onClick={() => {
        if (confirming) {
          setConfirming(false);
          void onConfirm();
          return;
        }
        setConfirming(true);
      }}
      {...props}
    >
      {icon}
      <span>{confirming ? confirmLabel : label}</span>
    </Button>
  );
}
