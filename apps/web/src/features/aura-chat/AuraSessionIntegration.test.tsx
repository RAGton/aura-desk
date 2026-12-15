import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../lib/i18n";
import {
  agentsApi,
  hermesApi,
  projectsApi,
  sessionsApi,
} from "../../lib/ipc";
import { AuraChatPanel } from "./AuraChatPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: () => Promise.resolve(undefined),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe("AuraSessionIntegration (4E-E)", () => {
  beforeEach(async () => {
    localStorage.clear();
    await act(async () => {
      await i18n.changeLanguage("en");
    });
  });

  function renderPanel(sessionId?: string) {
    return render(
      <I18nextProvider i18n={i18n}>
        <AuraChatPanel sessionId={sessionId} />
      </I18nextProvider>
    );
  }

  it("1. creates and runs a global session via agents_run_with_model using sessionId", async () => {
    const createSpy = vi.spyOn(sessionsApi, "create");
    const runSpy = vi.spyOn(agentsApi, "runWithModel");

    try {
      renderPanel();

      fireEvent.click(screen.getByTestId("aura-new-chat-session-btn"));
      await waitFor(() => {
        expect(createSpy).toHaveBeenCalledTimes(1);
      });
      const created = await createSpy.mock.results[0].value;
      expect(created.scopeKind).toBe("global");

      const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
      fireEvent.change(input, { target: { value: "Explain Rust ownership" } });
      fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

      await waitFor(() => {
        expect(runSpy).toHaveBeenCalledWith({
          goal: "Explain Rust ownership",
          sessionId: created.id,
          projectId: null,
          botRef: null,
        });
      });
    } finally {
      createSpy.mockRestore();
      runSpy.mockRestore();
    }
  });

  it("2. creates a project-bound session, shows immutable badge, hides reassignment, and runs with projectId", async () => {
    const proj = await projectsApi.create({ name: "Aura Engine" });
    const runSpy = vi.spyOn(agentsApi, "runWithModel");

    try {
      renderPanel();
      if (!screen.queryByTestId("aura-chat-sidebar")) {
        fireEvent.click(screen.getByTestId("aura-sessions-sidebar-btn"));
      }

      const projBtn = await screen.findByTestId(`aura-new-project-session-${proj.id}`);
      await act(async () => {
        fireEvent.click(projBtn);
      });

      const badge = await screen.findByTestId("aura-session-binding-badge");
      expect(badge).toHaveTextContent("Project: Aura Engine");

      const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
      fireEvent.change(input, { target: { value: "Review workspace architecture" } });
      fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

      await waitFor(() => {
        expect(runSpy).toHaveBeenCalledWith(
          expect.objectContaining({
            goal: "Review workspace architecture",
            projectId: proj.id,
            botRef: null,
          })
        );
      });
    } finally {
      runSpy.mockRestore();
    }
  });

  it("3. creates a bot-bound session with canonical botId and routes execution to agents_run_with_model", async () => {
    const runSpy = vi.spyOn(agentsApi, "runWithModel");

    try {
      renderPanel();
      if (!screen.queryByTestId("aura-chat-sidebar")) {
        fireEvent.click(screen.getByTestId("aura-sessions-sidebar-btn"));
      }

      const botBtn = await screen.findByTestId("aura-new-bot-session-aura-professora");
      await act(async () => {
        fireEvent.click(botBtn);
      });

      const badge = await screen.findByTestId("aura-session-binding-badge");
      expect(badge).toHaveTextContent("Agent:");

      const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
      fireEvent.change(input, { target: { value: "Prepare Fortinet flashcards" } });
      fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

      await waitFor(() => {
        expect(runSpy).toHaveBeenCalledWith(
          expect.objectContaining({
            goal: "Prepare Fortinet flashcards",
            botRef: "bot-aura-professora",
          })
        );
      });
    } finally {
      runSpy.mockRestore();
    }
  });

  it("4. recovers an existing bound session via chat_sessions_get", async () => {
    const proj = await projectsApi.create({ name: "Persisted Recovery" });
    const created = await sessionsApi.create({ projectId: proj.id, title: "Recovery Thread" });
    const getSpy = vi.spyOn(sessionsApi, "get");

    try {
      renderPanel(created.id);

      await waitFor(() => {
        expect(getSpy).toHaveBeenCalledWith(created.id);
      });
      const badge = await screen.findByTestId("aura-session-binding-badge");
      expect(badge).toHaveTextContent("Project: Persisted Recovery");
    } finally {
      getSpy.mockRestore();
    }
  });

  it("5-7. rejects incompatible context, nonexistent session, disabled bot, and legacy bypass on bound sessions", async () => {
    const projA = await projectsApi.create({ name: "Project A" });
    const projB = await projectsApi.create({ name: "Project B" });
    const sessA = await sessionsApi.create({ projectId: projA.id, title: "Bound A" });

    // Incompatible context on existing session rejected
    await expect(
      agentsApi.runWithModel({
        goal: "Switch to B",
        sessionId: sessA.id,
        projectId: projB.id,
        botRef: null,
      })
    ).rejects.toThrow(/does not match persisted session binding/i);

    // Nonexistent session rejected in IPC and surfaced in UI
    await expect(
      agentsApi.runWithModel({
        goal: "Missing session",
        sessionId: "sess-nonexistent-999",
        projectId: null,
        botRef: null,
      })
    ).rejects.toThrow(/not_found chat_session/i);

    // Disabled agent authorization failure
    const disabledBot = await agentsApi.upsertBot({
      name: "Disabled Auditor",
      hindsightBank: "bot:disabled-auditor",
      enabled: false,
    });
    await expect(
      sessionsApi.create({ botRef: disabledBot.id })
    ).rejects.toThrow(/disabled/i);

    // Legacy hermes_chat_send MUST NOT bypass bound session authorization
    await expect(
      hermesApi.sendMessage("summary", false, sessA.id)
    ).rejects.toThrow(/bound to project context/i);

    // UI displays nonexistent session error cleanly when runWithModel fails
    renderPanel("sess-nonexistent-ui");
    const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "Check missing session" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(() => {
      expect(screen.getByText(/not_found chat_session/i)).toBeInTheDocument();
    });
  });

  it("8-9. preserves legacy sessions without scopeKind as global and keeps legacy shortcuts working", async () => {
    localStorage.setItem(
      "auradesk_browser_db_v1",
      JSON.stringify({
        tasks: [],
        projects: [],
        pomodoros: [],
        reminders: [],
        alerts: [],
        dailyPlans: [],
        settings: {},
        chatSessions: [
          {
            id: "legacy-sess-1",
            title: "Old Global Conversation",
            status: "active",
            semanticSummary: "",
            contextState: "healthy",
            compressionState: "none",
            compressionCount: 0,
            estimatedTokens: 0,
            tokenBudget: 8192,
            model: "offline",
            provider: "offline",
            associatedMemories: [],
            toolsUsed: [],
            messageCount: 0,
            lastMessagePreview: null,
            createdAt: "2026-11-01T00:00:00Z",
            updatedAt: "2026-11-01T00:00:00Z",
            lastActivityAt: "2026-11-01T00:00:00Z",
          },
        ],
      })
    );

    const recovered = await sessionsApi.get("legacy-sess-1");
    expect(recovered?.scopeKind).toBe("global");
    expect(recovered?.projectId).toBeNull();
    expect(recovered?.botId).toBeNull();

    // Legacy shortcut still runs via legacy chat path on legacy global session without error
    const legacyReply = await hermesApi.sendMessage("summary", false, "legacy-sess-1");
    expect(legacyReply.replyText).toContain("Today:");
  });
});
