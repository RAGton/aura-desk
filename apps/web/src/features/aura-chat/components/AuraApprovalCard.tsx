import React from "react";
import { Button } from "../../../components/ui";

export interface PendingApprovalInfo {
  runId: string;
  sessionId?: string;
  toolCallId: string;
  toolName: string;
  risk: string;
  reason: string;
}

export type ApprovalCardStatus = "pending" | "processing" | "completed" | "error";

export interface AuraApprovalCardProps {
  approval: PendingApprovalInfo;
  busy?: boolean;
  status?: ApprovalCardStatus;
  errorMessage?: string | null;
  onApprove: () => void;
  onReject: () => void;
}

export const AuraApprovalCard: React.FC<AuraApprovalCardProps> = ({
  approval,
  busy = false,
  status = "pending",
  errorMessage = null,
  onApprove,
  onReject,
}) => {
  const isDisabled = busy || status === "processing" || status === "completed";

  return (
    <div
      role="region"
      data-testid="aura-pending-approval-card"
      data-execution-id={approval.runId}
      data-session-id={approval.sessionId ?? ""}
      data-approval-id={approval.toolCallId}
      className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-amber-400/40 bg-slate-950/90 px-3 py-2 text-[11px] text-amber-200"
    >
      <div className="min-w-0 flex-1 space-y-0.5">
        <div className="font-semibold text-amber-300">
          Aprovação necessária: {approval.toolName} ({approval.risk})
        </div>
        <div className="text-slate-300 break-words">{approval.reason}</div>
        {status === "error" && errorMessage && (
          <div className="text-rose-300 text-[10px]">{errorMessage}</div>
        )}
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        <Button
          type="button"
          size="sm"
          data-testid="aura-approval-approve-btn"
          disabled={isDisabled}
          onClick={onApprove}
        >
          {status === "processing" ? "Processando..." : "Aprovar"}
        </Button>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          data-testid="aura-approval-reject-btn"
          disabled={isDisabled}
          onClick={onReject}
        >
          Rejeitar
        </Button>
      </div>
    </div>
  );
};
