import React from "react";

export type AgentTimelineEventKind =
  | "started"
  | "preparing"
  | "tool_started"
  | "tool_completed"
  | "awaiting_approval"
  | "completed"
  | "failed"
  | "cancelled";

export interface AgentTimelineEvent {
  id: string;
  executionId: string;
  sessionId: string;
  kind: AgentTimelineEventKind;
  label: string;
  timestamp?: number;
}

export interface AgentExecutionTimelineProps {
  visible: boolean;
  currentLabel: string | null;
  events?: AgentTimelineEvent[];
}

export const AgentExecutionTimeline: React.FC<AgentExecutionTimelineProps> = ({
  visible,
  currentLabel,
  events = [],
}) => {
  if (!visible || !currentLabel) {
    return null;
  }

  // Deduplicate real events by id while preserving chronological order.
  const uniqueEvents = events.filter(
    (ev, idx, arr) => arr.findIndex((other) => other.id === ev.id) === idx
  );

  return (
    <div
      role="status"
      data-testid="aura-agent-progress"
      className="rounded-xl border border-indigo-400/35 bg-slate-950/75 px-3 py-1.5 text-[11px] text-indigo-200 space-y-1"
    >
      <div className="text-center font-medium">{currentLabel}</div>
      {uniqueEvents.length > 0 && (
        <ul className="space-y-0.5 border-t border-indigo-400/20 pt-1 text-[10px] text-slate-300">
          {uniqueEvents.slice(-4).map((ev) => (
            <li
              key={ev.id}
              data-execution-id={ev.executionId}
              data-session-id={ev.sessionId}
              className="flex items-center justify-between gap-2 truncate"
            >
              <span className="truncate">{ev.label}</span>
              <span className="shrink-0 uppercase tracking-wider text-[9px] text-indigo-300/80">
                {ev.kind}
              </span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
};
