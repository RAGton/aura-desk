import { fireEvent, render, screen, within } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../../lib/i18n";
import type { ChatSession } from "../../lib/auraTypes";
import { AuraChatSidebar } from "./AuraChatSidebar";

describe("AuraChatSidebar collapsible multi-chat project tree", () => {
  beforeEach(async () => {
    window.localStorage.clear();
    await i18n.changeLanguage("pt-BR");
  });

  const makeSession = (
    id: string,
    title: string,
    overrides: Partial<ChatSession> = {}
  ): ChatSession => ({
    id,
    title,
    status: "active",
    semanticSummary: "",
    contextState: "healthy",
    compressionState: "idle",
    compressionCount: 0,
    estimatedTokens: 0,
    tokenBudget: 8000,
    associatedMemories: [],
    toolsUsed: [],
    createdAt: "2026-12-15T10:00:00Z",
    updatedAt: "2026-12-15T10:00:00Z",
    lastActivityAt: "2026-12-15T10:00:00Z",
    messageCount: 1,
    scopeKind: "global",
    allowGlobalRead: false,
    ...overrides,
  });

  it("nests 3 independent chats under the same project, switches cleanly without duplicate testids, and persists collapse state", () => {
    const onSelectSession = vi.fn();
    const onNewBoundSession = vi.fn();

    const sessions: ChatSession[] = [
      makeSession("sess-p1-1", "Arquitetura", {
        scopeKind: "project",
        projectId: "proj-a",
        lastActivityAt: "2026-12-15T10:03:00Z",
      }),
      makeSession("sess-p1-2", "Frontend", {
        scopeKind: "project",
        projectId: "proj-a",
        lastActivityAt: "2026-12-15T10:02:00Z",
      }),
      makeSession("sess-p1-3", "Rust Engine", {
        scopeKind: "project",
        projectId: "proj-a",
        lastActivityAt: "2026-12-15T10:01:00Z",
      }),
      makeSession("sess-p2-1", "Infra B", {
        scopeKind: "project",
        projectId: "proj-b",
        lastActivityAt: "2026-12-15T09:50:00Z",
      }),
      makeSession("sess-common-1", "Conversa avulsa", {
        scopeKind: "global",
        lastActivityAt: "2026-12-15T09:40:00Z",
      }),
    ];

    render(
      <I18nextProvider i18n={i18n}>
        <AuraChatSidebar
          sessions={sessions}
          activeSessionId="sess-p1-1"
          projectsState={{ projects: [], sessionProjectMap: {} }}
          selectedProjectFilter={null}
          onSelectProjectFilter={vi.fn()}
          availableBanks={["aura-main"]}
          backendProjects={[
            {
              id: "proj-a",
              name: "Projeto AuraDesk",
              status: "active",
              created_at: "2026-12-15T09:00:00Z",
              updated_at: "2026-12-15T09:00:00Z",
            },
            {
              id: "proj-b",
              name: "Projeto Secundário",
              status: "active",
              created_at: "2026-12-15T09:00:00Z",
              updated_at: "2026-12-15T09:00:00Z",
            },
          ]}
          backendBots={[]}
          onSelectSession={onSelectSession}
          onNewChat={vi.fn()}
          onNewBoundSession={onNewBoundSession}
          onCreateProject={vi.fn()}
          onDeleteProject={vi.fn()}
          onAssignSessionProject={vi.fn()}
        />
      </I18nextProvider>
    );

    const nodeA = screen.getByTestId("aura-backend-project-node-proj-a");
    // Auto-expanded because sess-p1-1 is active; all 3 chats appear inside nodeA
    expect(within(nodeA).getByText("Arquitetura")).toBeInTheDocument();
    expect(within(nodeA).getByText("Frontend")).toBeInTheDocument();
    expect(within(nodeA).getByText("Rust Engine")).toBeInTheDocument();
    // Isolation: proj-b chat does NOT appear under proj-a
    expect(within(nodeA).queryByText("Infra B")).not.toBeInTheDocument();

    // Zero duplicate data-testid elements in DOM
    expect(screen.getAllByTestId("aura-sidebar-session-sess-p1-1")).toHaveLength(1);
    expect(screen.getAllByTestId("aura-sidebar-session-sess-p1-2")).toHaveLength(1);
    expect(screen.getAllByTestId("aura-sidebar-session-sess-p1-3")).toHaveLength(1);

    // Switch to another chat in the same project
    fireEvent.click(screen.getByTestId("aura-sidebar-session-sess-p1-2"));
    expect(onSelectSession).toHaveBeenCalledWith("sess-p1-2");

    // Creating a new chat inside Projeto AuraDesk calls onNewBoundSession with projectId
    fireEvent.click(screen.getByTestId("aura-project-inline-new-chat-proj-a"));
    expect(onNewBoundSession).toHaveBeenCalledWith({
      projectId: "proj-a",
      title: "Projeto AuraDesk",
    });

    // Collapse proj-a and verify persistence in localStorage
    const toggleA = screen.getByTestId("aura-project-toggle-proj-a");
    expect(toggleA).toHaveAttribute("aria-expanded", "true");
    fireEvent.click(toggleA);
    expect(toggleA).toHaveAttribute("aria-expanded", "false");
    expect(window.localStorage.getItem("auradesk_expanded_projects_v1")).toContain(
      '"backend:proj-a":false'
    );

    // Switching to "Comum" tab strictly isolates common chats
    fireEvent.click(screen.getByTestId("aura-project-general"));
    expect(screen.getByTestId("aura-sidebar-session-sess-common-1")).toBeInTheDocument();
    expect(screen.queryByTestId("aura-backend-project-node-proj-a")).not.toBeInTheDocument();
    expect(screen.queryByTestId("aura-sidebar-session-sess-p1-1")).not.toBeInTheDocument();
  });
});
