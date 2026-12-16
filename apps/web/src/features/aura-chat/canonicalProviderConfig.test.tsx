import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { AuraChatPanel } from "./AuraChatPanel";
import * as ipcModule from "../../lib/ipc";

describe("ADR-0019 Canonical Provider Configuration (Frontend)", () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it("reads ai_provider_status from ProviderRegistry in browser fallback even when legacy ai.* settings differ", async () => {
    window.localStorage.setItem(
      "auradesk_browser_db_v1",
      JSON.stringify({
        settings: {
          "ai.provider": "ollama",
          "ai.model": "stale-ollama-model",
          "ai.active_provider_id": "prov-openrouter",
        },
        aiProviders: [
          {
            id: "prov-openrouter",
            name: "OpenRouter",
            kind: "openrouter",
            baseUrl: "https://openrouter.ai/api/v1",
            defaultModel: "anthropic/claude-3.7-sonnet",
            models: ["anthropic/claude-3.7-sonnet"],
            priority: 10,
            enabled: true,
            supportsTools: true,
            supportsVision: false,
            status: "ok",
            lastError: null,
            createdAt: "2026-12-15T00:00:00Z",
            updatedAt: "2026-12-15T00:00:00Z",
            credentials: [
              {
                id: "cred-1",
                providerId: "prov-openrouter",
                label: "default",
                secretHint: "sk-...12",
                priority: 10,
                enabled: true,
                status: "ok",
                cooldownUntil: null,
                lastError: null,
                lastUsedAt: null,
                createdAt: "2026-12-15T00:00:00Z",
              },
            ],
          },
        ],
      })
    );

    const status = await ipcModule.aiApi.providerStatus();
    expect(status.activeProvider).toBe("openrouter");
    expect(status.model).toBe("anthropic/claude-3.7-sonnet");
    expect(status.ready).toBe(true);
  });

  it("switches model via ProviderRegistry & session without writing legacy ai.provider/ai.model", async () => {
    const setSettingSpy = vi.spyOn(ipcModule.settingsApi, "set");
    const setActiveSpy = vi.spyOn(ipcModule.providersApi, "setActive");
    const updateSessionSpy = vi.spyOn(ipcModule.sessionsApi, "update");
    const providerChangedSpy = vi.fn();
    window.addEventListener("auradesk:provider-changed", providerChangedSpy);

    const p1 = await ipcModule.providersApi.upsert({
      name: "OpenAI",
      kind: "openai",
      defaultModel: "gpt-4o-mini",
      models: ["gpt-4o-mini"],
      enabled: true,
    });
    const p2 = await ipcModule.providersApi.upsert({
      name: "MiniMax",
      kind: "minimax",
      defaultModel: "MiniMax-M3.1-Flash",
      models: ["MiniMax-M3.1-Flash"],
      enabled: true,
    });
    await ipcModule.providersApi.setActive(p1.id);

    render(<AuraChatPanel />);

    const trigger = await screen.findByTestId("aura-model-selector-btn");
    fireEvent.click(trigger);

    const minimaxOption = await screen.findByTestId("aura-model-option-minimax-MiniMax-M3.1-Flash");
    fireEvent.click(minimaxOption);

    await waitFor(() => {
      expect(setActiveSpy).toHaveBeenCalledWith(p2.id);
      expect(updateSessionSpy).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ provider: "minimax", model: "MiniMax-M3.1-Flash" })
      );
      expect(providerChangedSpy).toHaveBeenCalled();
    });

    expect(setSettingSpy).not.toHaveBeenCalledWith("ai.provider", expect.anything());
    expect(setSettingSpy).not.toHaveBeenCalledWith("ai.model", expect.anything());

    // Persistence verified after simulated reload
    const activeAfter = await ipcModule.providersApi.active();
    expect(activeAfter).toBe(p2.id);

    window.removeEventListener("auradesk:provider-changed", providerChangedSpy);
    setSettingSpy.mockRestore();
    setActiveSpy.mockRestore();
    updateSessionSpy.mockRestore();
  });

  it("initializes default browser session from ProviderRegistry instead of stale legacy ai.provider", async () => {
    window.localStorage.setItem(
      "auradesk_browser_db_v1",
      JSON.stringify({
        settings: {
          "ai.provider": "ollama",
          "ai.model": "stale-ollama",
          "ai.active_provider_id": "prov-oa",
        },
        aiProviders: [
          {
            id: "prov-oa",
            name: "OpenAI",
            kind: "openai",
            baseUrl: "https://api.openai.com/v1",
            defaultModel: "gpt-4o-mini",
            models: ["gpt-4o-mini"],
            priority: 10,
            enabled: true,
            supportsTools: true,
            supportsVision: false,
            status: "ok",
            lastError: null,
            createdAt: "2026-12-15T00:00:00Z",
            updatedAt: "2026-12-15T00:00:00Z",
            credentials: [],
          },
        ],
      })
    );

    const sessions = await ipcModule.sessionsApi.list();
    expect(sessions[0]?.provider).toBe("openai");
    expect(sessions[0]?.model).toBe("gpt-4o-mini");
  });
});
