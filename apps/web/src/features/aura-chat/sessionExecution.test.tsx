import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { extractAgentSummaryReply, extractPendingApproval } from "./sessionExecution";
import { AuraChatPanel } from "./AuraChatPanel";
import * as ipcModule from "../../lib/ipc";
import type { AgentExecutionSummary } from "../../lib/auraTypes";

describe("UX-AGENT-09 sessionExecution & approval UX", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("never exposes 'Agent execution finished (awaiting_approval).' as assistant reply", () => {
    const summary: AgentExecutionSummary = {
      runId: "run-1",
      status: "awaiting_approval",
      goal: "write a file",
      completedSteps: 0,
      totalSteps: 0,
      eventsCount: 2,
      pendingApprovals: [
        {
          toolCallId: "call_w1",
          toolName: "write_file",
          args: { path: "notes.md" },
          argsHash: "abc",
          risk: "high",
          reason: "Execution of 'write_file' requires explicit operator approval (risk=High)",
          approved: false,
        },
      ],
    };

    expect(extractAgentSummaryReply(summary)).toBe("");
    expect(extractPendingApproval(summary)).toEqual({
      runId: "run-1",
      toolCallId: "call_w1",
      toolName: "write_file",
      risk: "high",
      reason: "Execution of 'write_file' requires explicit operator approval (risk=High)",
    });
  });

  it("returns real model answer on simple completed conversation and handles cancelled cleanly", () => {
    expect(
      extractAgentSummaryReply({
        runId: "run-2",
        status: "completed",
        goal: "oi",
        completedSteps: 0,
        totalSteps: 0,
        finalResult: "Olá! Como posso ajudar?",
        eventsCount: 2,
      })
    ).toBe("Olá! Como posso ajudar?");

    expect(
      extractAgentSummaryReply({
        runId: "run-3",
        status: "cancelled",
        goal: "tarefa",
        completedSteps: 0,
        totalSteps: 0,
        eventsCount: 2,
      })
    ).toContain("interrompida");
  });

  it("renders actionable approval card in AuraChatPanel and invokes approveStep without showing raw status text", async () => {
    const runSpy = vi.spyOn(ipcModule.agentsApi, "runWithModel").mockResolvedValue({
      runId: "run-approval-1",
      status: "awaiting_approval",
      goal: "criar arquivo",
      completedSteps: 0,
      totalSteps: 0,
      eventsCount: 2,
      pendingApprovals: [
        {
          toolCallId: "call_write_1",
          toolName: "write_file",
          args: { path: "demo.txt" },
          argsHash: "hash1",
          risk: "high",
          reason: "Requer aprovação explícita",
          approved: false,
        },
      ],
    });
    const approveSpy = vi
      .spyOn(ipcModule.agentsApi, "approveStep")
      .mockResolvedValue({
        runId: "run-approval-1",
        status: "completed",
        goal: "criar arquivo",
        completedSteps: 1,
        totalSteps: 1,
        eventsCount: 3,
      });

    render(<AuraChatPanel />);

    const input = await screen.findByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "criar arquivo demo.txt" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    const card = await screen.findByTestId("aura-pending-approval-card");
    expect(card).toHaveTextContent(/write_file/i);
    expect(screen.queryByText(/Agent execution finished \(awaiting_approval\)/i)).not.toBeInTheDocument();

    fireEvent.click(screen.getByTestId("aura-approval-approve-btn"));
    await waitFor(() => {
      expect(approveSpy).toHaveBeenCalledWith("run-approval-1", "call_write_1", true);
    });

    runSpy.mockRestore();
    approveSpy.mockRestore();
  });

  it("keeps execution bound to targetSessionId when user switches sessions while model is running", async () => {
    let resolveRun: ((v: AgentExecutionSummary) => void) | null = null;
    const runSpy = vi.spyOn(ipcModule.agentsApi, "runWithModel").mockImplementation(
      () =>
        new Promise<AgentExecutionSummary>((resolve) => {
          resolveRun = resolve;
        })
    );
    await ipcModule.sessionsApi.create("Segunda conversa");

    render(<AuraChatPanel />);

    const input = await screen.findByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "tarefa em background" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledWith(
        expect.objectContaining({ sessionId: "default", goal: "tarefa em background" })
      );
    });

    // Switch to a new session while the first run is still pending
    const newChatBtn = await screen.findByTitle(/Nova conversa|New chat|Novo chat/i);
    fireEvent.click(newChatBtn);

    // Complete the first session's run
    (resolveRun as ((v: AgentExecutionSummary) => void) | null)?.({
      runId: "run-bg-1",
      status: "completed",
      goal: "tarefa em background",
      completedSteps: 0,
      totalSteps: 0,
      finalResult: "Resposta da sessão default",
      eventsCount: 2,
    });

    await waitFor(() => {
      // Must NOT inject default session's reply into Segunda conversa
      expect(screen.queryByText("Resposta da sessão default")).not.toBeInTheDocument();
    });

    runSpy.mockRestore();
  });

  it("uses startBackgroundRun and getRun in Tauri runtime without blocking on IPC", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const bgSpy = vi.spyOn(ipcModule.agentsApi, "startBackgroundRun").mockResolvedValue({
      runId: "run-tauri-bg-1",
      status: "running",
      goal: "bg tauri",
      completedSteps: 0,
      totalSteps: 0,
      eventsCount: 1,
    });
    const getSpy = vi.spyOn(ipcModule.agentsApi, "getRun").mockResolvedValue({
      runId: "run-tauri-bg-1",
      status: "completed",
      goal: "bg tauri",
      completedSteps: 1,
      totalSteps: 1,
      finalResult: "Resposta em background",
      eventsCount: 2,
    });

    render(<AuraChatPanel />);
    const input = await screen.findByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "bg tauri" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(() => {
      expect(bgSpy).toHaveBeenCalled();
      expect(screen.getByText("Resposta em background")).toBeInTheDocument();
    });

    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    bgSpy.mockRestore();
    getSpy.mockRestore();
  });
});
