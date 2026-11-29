import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../lib/i18n";
import type { ChatSession } from "../lib/ipc";

const { mockSessionsApi, mockContextEngineApi, mockAiApi } = vi.hoisted(() => ({
  mockSessionsApi: {
    list: vi.fn(),
    create: vi.fn(),
    get: vi.fn(),
    rename: vi.fn(),
    setStatus: vi.fn(),
    update: vi.fn(),
    delete: vi.fn(),
  },
  mockContextEngineApi: {
    inspect: vi.fn(),
    compress: vi.fn(),
  },
  mockAiApi: {
    providerStatus: vi.fn(),
    chatHistory: vi.fn(),
    chatClear: vi.fn(),
  },
}));

vi.mock("../lib/ipc", () => ({
  sessionsApi: mockSessionsApi,
  contextEngineApi: mockContextEngineApi,
  aiApi: mockAiApi,
}));

import { SessionsCenterPage } from "./SessionsCenterPage";

function makeSession(overrides: Partial<ChatSession> = {}): ChatSession {
  return {
    id: "default",
    title: "sessions.defaultTitle",
    status: "active",
    semanticSummary: "",
    contextState: "healthy",
    compressionState: "none",
    compressionCount: 0,
    estimatedTokens: 120,
    tokenBudget: 8192,
    model: "gpt-4o-mini",
    provider: "openai",
    associatedMemories: [],
    toolsUsed: [],
    messageCount: 2,
    lastMessagePreview: "Latest reply preview",
    createdAt: "2026-11-20T10:00:00.000Z",
    updatedAt: "2026-11-22T12:00:00.000Z",
    lastActivityAt: "2026-11-22T12:00:00.000Z",
    ...overrides,
  };
}

describe("SessionsCenterPage token budget", () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    await act(async () => {
      await i18n.changeLanguage("en");
    });

    mockSessionsApi.list.mockResolvedValue([makeSession()]);
    mockSessionsApi.update.mockImplementation(
      async (id: string, patch: { tokenBudget?: number | null }) =>
        makeSession({ id, tokenBudget: patch.tokenBudget ?? 8192 }),
    );
    mockAiApi.chatHistory.mockResolvedValue([]);
  });

  it("updates the token budget of the selected session through the session update command", async () => {
    render(
      <I18nextProvider i18n={i18n}>
        <SessionsCenterPage activeSessionId="default" onContinueSession={vi.fn()} />
      </I18nextProvider>,
    );

    fireEvent.click(await screen.findByTestId("sessions-tab-management"));

    const input = await screen.findByTestId("session-token-budget-input");
    expect(input).toHaveValue(8192);

    fireEvent.change(input, { target: { value: "4096" } });
    fireEvent.click(screen.getByTestId("session-token-budget-save"));

    await waitFor(() => {
      expect(mockSessionsApi.update).toHaveBeenCalledWith("default", {
        tokenBudget: 4096,
      });
    });
  });
});
