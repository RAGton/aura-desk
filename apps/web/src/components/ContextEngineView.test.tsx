import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../lib/i18n";
import type { ChatSession, ContextInspection, ContextPackage } from "../lib/ipc";

const { mockContextEngineApi } = vi.hoisted(() => ({
  mockContextEngineApi: {
    inspect: vi.fn(),
    compress: vi.fn(),
    build: vi.fn(),
  },
}));

vi.mock("../lib/ipc", () => ({
  contextEngineApi: mockContextEngineApi,
}));

import { ContextEngineView } from "./ContextEngineView";

function makeSession(overrides: Partial<ChatSession> = {}): ChatSession {
  return {
    id: "s-1",
    title: "Network Audit",
    status: "active",
    semanticSummary: "",
    contextState: "healthy",
    compressionState: "none",
    compressionCount: 0,
    estimatedTokens: 900,
    tokenBudget: 4096,
    model: "gpt-4o-mini",
    provider: "openai",
    associatedMemories: [],
    toolsUsed: [],
    messageCount: 3,
    lastMessagePreview: null,
    createdAt: "2026-11-22T10:00:00.000Z",
    updatedAt: "2026-11-22T12:00:00.000Z",
    lastActivityAt: "2026-11-22T12:00:00.000Z",
    ...overrides,
  };
}

function makeInspection(): ContextInspection {
  return {
    session: makeSession(),
    layers: [
      {
        kind: "recent",
        label: "recent",
        tokenCount: 900,
        itemCount: 3,
        preview: "[user] Deploy checklist",
      },
    ],
    totalTokens: 900,
    tokenBudget: 4096,
    usagePct: 22,
    totalHistoryMessages: 3,
    events: [],
  };
}

function makePackage(overrides: Partial<ContextPackage> = {}): ContextPackage {
  return {
    session: makeSession(),
    layers: [
      { kind: "system", label: "system", tokenCount: 120, itemCount: 1, preview: "aura_persona_policy" },
      { kind: "recent", label: "recent", tokenCount: 780, itemCount: 3, preview: "[user] Deploy checklist" },
    ],
    recentMessages: [
      {
        id: "m-1",
        sessionId: "s-1",
        role: "user",
        content: "Deploy checklist",
        createdAt: "2026-11-22T11:00:00.000Z",
      },
    ],
    retrievedMemories: ["mem-bgp-1", "mem-ospf-2"],
    compressedNow: true,
    totalTokens: 780,
    tokenBudget: 4096,
    usagePct: 19,
    ...overrides,
  };
}

describe("ContextEngineView", () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    await i18n.changeLanguage("en");
    mockContextEngineApi.inspect.mockResolvedValue(makeInspection());
    mockContextEngineApi.build.mockResolvedValue(makePackage());
  });

  it("shows the real context package built by the backend", async () => {
    render(<ContextEngineView sessionId="s-1" />);

    await waitFor(() => {
      expect(mockContextEngineApi.build).toHaveBeenCalledWith("s-1");
    });

    const pkg = await screen.findByTestId("context-package");
    expect(pkg).toHaveTextContent("780");
    expect(pkg).toHaveTextContent("4096");
    expect(screen.getByTestId("context-package-usage-pct")).toHaveTextContent("19%");
    expect(screen.getByTestId("context-package-compressed")).toHaveTextContent(
      "Compressed on this build",
    );

    // Per-layer token counts of the package.
    const systemLayer = screen.getByTestId("context-package-layer-system");
    expect(systemLayer).toHaveTextContent("120");
    const recentLayer = screen.getByTestId("context-package-layer-recent");
    expect(recentLayer).toHaveTextContent("780");

    // Retrieved memories.
    const memories = screen.getByTestId("context-package-memories");
    expect(memories).toHaveTextContent("mem-bgp-1");
    expect(memories).toHaveTextContent("mem-ospf-2");
  });

  it("keeps the inspection grid working when the backend has no context package yet", async () => {
    mockContextEngineApi.build.mockRejectedValue(new Error("context_engine_build unavailable"));

    render(<ContextEngineView sessionId="s-1" />);

    await waitFor(() => {
      expect(screen.getByTestId("context-engine-view")).toBeInTheDocument();
    });

    expect(await screen.findByTestId("context-usage-pct")).toHaveTextContent("22%");
    expect(screen.getByTestId("context-layer-recent")).toHaveTextContent("900");
    expect(screen.queryByTestId("context-package")).not.toBeInTheDocument();
    expect(screen.getByTestId("context-package-error")).toHaveTextContent(
      "context_engine_build unavailable",
    );
  });
});
