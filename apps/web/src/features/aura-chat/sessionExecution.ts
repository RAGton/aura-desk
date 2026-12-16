import type { AgentExecutionSummary, ChatSession } from "../../lib/auraTypes";

const LEGACY_SHORTCUT_PREFIXES = [
  "create task:",
  "criar tarefa:",
  "propose task:",
  "remind me:",
  "lembrar:",
  "remember:",
  "lembrar ",
  "resumo",
  "summary",
  "today",
  "hoje",
  "agua",
  "água",
  "water",
  "start focus",
  "iniciar foco",
  "pomodoro",
];

/**
 * True when the session has a persistent backend project or specialized agent binding.
 * Bound sessions MUST always run through `agents_run_with_model` (never `hermes_chat_send`).
 */
export function isBoundSession(session: ChatSession | null | undefined): boolean {
  return session?.scopeKind === "project" || session?.scopeKind === "bot";
}

/**
 * Deterministic local shortcuts handled by the legacy Hermes proposal / summary parser
 * on global sessions (preserving existing interactive proposal & voice shortcuts).
 */
export function isLegacyChatShortcut(prompt: string): boolean {
  const lower = prompt.trim().toLowerCase();
  if (!lower) return false;
  return LEGACY_SHORTCUT_PREFIXES.some((prefix) => lower.startsWith(prefix));
}

export interface PendingApprovalInfo {
  runId: string;
  toolCallId: string;
  toolName: string;
  risk: string;
  reason: string;
}

/**
 * Extract actionable pending tool approval details from an `AgentExecutionSummary`.
 */
export function extractPendingApproval(
  summary: AgentExecutionSummary
): PendingApprovalInfo | null {
  if (summary.status !== "awaiting_approval") return null;
  const first = summary.pendingApprovals?.[0];
  if (!first) return null;
  return {
    runId: summary.runId,
    toolCallId: first.toolCallId,
    toolName: first.toolName,
    risk: first.risk,
    reason: first.reason,
  };
}

/**
 * Extract readable assistant text from an `AgentExecutionSummary`.
 *
 * Never surfaces raw internal status strings such as
 * `"Agent execution finished (awaiting_approval)."` as a conversational reply.
 */
export function extractAgentSummaryReply(summary: AgentExecutionSummary): string {
  const res = summary.finalResult;
  if (typeof res === "string" && res.trim()) {
    return res.trim();
  }
  if (res && typeof res === "object") {
    const obj = res as Record<string, unknown>;
    for (const key of ["answer", "content", "summary", "text"]) {
      const val = obj[key];
      if (typeof val === "string" && val.trim()) {
        return val.trim();
      }
    }
  }
  if (summary.error && summary.error.trim()) {
    return summary.error.trim();
  }
  if (summary.status === "awaiting_approval") {
    return "";
  }
  if (summary.status === "cancelled") {
    return "Execução interrompida pelo usuário.";
  }
  return "";
}

/**
 * Format backend session/authorization errors cleanly without obscuring the backend reason.
 */
export function formatSessionExecutionError(err: unknown): string {
  if (err instanceof Error) return err.message;
  return String(err);
}
