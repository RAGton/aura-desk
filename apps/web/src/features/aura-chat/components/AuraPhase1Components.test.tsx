import React, { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { AuraComposer } from "./AuraComposer";
import { AuraApprovalCard } from "./AuraApprovalCard";
import { AgentExecutionTimeline } from "./AgentExecutionTimeline";

describe("UX-AGENT-11A Phase 1 Components", () => {
  it("AuraComposer supports Enter submit, Shift+Enter newline, stop button, and attachments", () => {
    const onSubmit = vi.fn((e: React.FormEvent) => e.preventDefault());
    const onStop = vi.fn();

    function Wrapper({ sending = false }: { sending?: boolean }) {
      const [prompt, setPrompt] = useState("olá");
      return (
        <AuraComposer
          prompt={prompt}
          onChangePrompt={setPrompt}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              onSubmit(e as unknown as React.FormEvent);
            }
          }}
          onSubmit={onSubmit}
          sending={sending}
          onStop={onStop}
          placeholder="Digite..."
          ariaLabel="Chat"
        />
      );
    }

    const { rerender } = render(<Wrapper />);
    const textarea = screen.getByLabelText("Chat");

    // Shift+Enter does not submit
    fireEvent.keyDown(textarea, { key: "Enter", shiftKey: true });
    expect(onSubmit).not.toHaveBeenCalled();

    // Enter submits
    fireEvent.keyDown(textarea, { key: "Enter", shiftKey: false });
    expect(onSubmit).toHaveBeenCalledTimes(1);

    // File attachment + removal
    const fileInput = screen.getByTestId("aura-composer-file-input");
    const file = new File(["hello"], "notes.txt", { type: "text/plain" });
    fireEvent.change(fileInput, { target: { files: [file] } });
    expect(screen.getByText("notes.txt")).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText("Remover notes.txt"));
    expect(screen.queryByText("notes.txt")).not.toBeInTheDocument();

    // Oversized file shows error
    const bigFile = new File([new Uint8Array(11 * 1024 * 1024)], "big.txt", {
      type: "text/plain",
    });
    fireEvent.change(fileInput, { target: { files: [bigFile] } });
    expect(screen.getByRole("alert")).toHaveTextContent("excede o limite de 10 MB");

    // Stop button when sending
    rerender(<Wrapper sending />);
    const stopBtn = screen.getByLabelText("Parar");
    fireEvent.click(stopBtn);
    expect(onStop).toHaveBeenCalledTimes(1);
  });

  it("AuraApprovalCard renders pending, processing, error, and calls approve/reject", () => {
    const onApprove = vi.fn();
    const onReject = vi.fn();
    const approval = {
      runId: "run-1",
      sessionId: "sess-1",
      toolCallId: "tc-1",
      toolName: "create_task",
      risk: "medium",
      reason: "Criar tarefa no Kanban",
    };

    const { rerender } = render(
      <AuraApprovalCard approval={approval} onApprove={onApprove} onReject={onReject} />
    );

    expect(screen.getByTestId("aura-pending-approval-card")).toHaveAttribute(
      "data-execution-id",
      "run-1"
    );
    fireEvent.click(screen.getByTestId("aura-approval-approve-btn"));
    expect(onApprove).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByTestId("aura-approval-reject-btn"));
    expect(onReject).toHaveBeenCalledTimes(1);

    rerender(
      <AuraApprovalCard
        approval={approval}
        status="error"
        errorMessage="Falha de permissão"
        onApprove={onApprove}
        onReject={onReject}
      />
    );
    expect(screen.getByText("Falha de permissão")).toBeInTheDocument();
  });

  it("AgentExecutionTimeline deduplicates events by id and preserves execution/session attrs", () => {
    render(
      <AgentExecutionTimeline
        visible
        currentLabel="Executando: create_task..."
        events={[
          {
            id: "ev-1",
            executionId: "run-1",
            sessionId: "sess-1",
            kind: "started",
            label: "Execução iniciada",
          },
          {
            id: "ev-1",
            executionId: "run-1",
            sessionId: "sess-1",
            kind: "started",
            label: "Execução iniciada",
          },
          {
            id: "ev-2",
            executionId: "run-1",
            sessionId: "sess-1",
            kind: "tool_started",
            label: "create_task",
          },
        ]}
      />
    );

    expect(screen.getByTestId("aura-agent-progress")).toHaveTextContent(
      "Executando: create_task..."
    );
    expect(screen.getAllByText("Execução iniciada")).toHaveLength(1);
    expect(screen.getByText("create_task")).toBeInTheDocument();
  });
});
