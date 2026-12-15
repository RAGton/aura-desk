import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../../lib/i18n";
import {
  agentsApi,
  providersApi,
  sessionsApi,
  type ProviderRecord,
} from "../../lib/ipc";
import { AuraChatPanel } from "./AuraChatPanel";
import { AuraModelSelector, buildAvailableModelGroups } from "./AuraModelSelector";

describe("AuraModelSelector", () => {
  beforeEach(async () => {
    window.localStorage.clear();
    await i18n.changeLanguage("pt-BR");
  });

  it("groups only real enabled providers with configured models and highlights active option", () => {
    const providers: ProviderRecord[] = [
      {
        id: "p-minimax",
        name: "MiniMax",
        kind: "minimax",
        baseUrl: null,
        defaultModel: "MiniMax-M3.1-Flash",
        models: ["MiniMax-M3.1-Flash", "MiniMax-M3.1"],
        priority: 10,
        enabled: true,
        supportsTools: true,
        supportsVision: false,
        status: "ok",
        lastError: null,
        createdAt: "2026-12-15T10:00:00Z",
        updatedAt: "2026-12-15T10:00:00Z",
        credentials: [],
      },
      {
        id: "p-disabled",
        name: "DisabledProvider",
        kind: "openai",
        baseUrl: null,
        defaultModel: "gpt-4o",
        models: ["gpt-4o"],
        priority: 20,
        enabled: false,
        supportsTools: true,
        supportsVision: true,
        status: "unknown",
        lastError: null,
        createdAt: "2026-12-15T10:00:00Z",
        updatedAt: "2026-12-15T10:00:00Z",
        credentials: [],
      },
      {
        id: "p-empty",
        name: "EmptyProvider",
        kind: "custom",
        baseUrl: null,
        defaultModel: null,
        models: [],
        priority: 30,
        enabled: true,
        supportsTools: false,
        supportsVision: false,
        status: "unknown",
        lastError: null,
        createdAt: "2026-12-15T10:00:00Z",
        updatedAt: "2026-12-15T10:00:00Z",
        credentials: [],
      },
    ];

    const groups = buildAvailableModelGroups(providers, null, null);
    expect(groups).toHaveLength(1);
    expect(groups[0].providerName).toBe("MiniMax");
    expect(groups[0].options.map((o) => o.model)).toEqual([
      "MiniMax-M3.1-Flash",
      "MiniMax-M3.1",
    ]);

    const onSelect = vi.fn();
    render(
      <I18nextProvider i18n={i18n}>
        <AuraModelSelector
          groups={groups}
          activeProvider="minimax"
          activeModel="MiniMax-M3.1-Flash"
          onSelectModel={onSelect}
        />
      </I18nextProvider>
    );

    const trigger = screen.getByTestId("aura-model-selector-btn");
    expect(trigger).toHaveTextContent("MiniMax-M3.1-Flash");

    fireEvent.click(trigger);
    const activeOpt = screen.getByTestId("aura-model-option-minimax-MiniMax-M3.1-Flash");
    expect(activeOpt).toHaveAttribute("aria-selected", "true");

    const secondOpt = screen.getByTestId("aura-model-option-minimax-MiniMax-M3.1");
    expect(secondOpt).toHaveAttribute("aria-selected", "false");
    fireEvent.click(secondOpt);
    expect(onSelect).toHaveBeenCalledWith(
      expect.objectContaining({
        providerKind: "minimax",
        model: "MiniMax-M3.1",
      })
    );
  });

  it("blocks silent model switching during active execution and supports compact responsive mode", () => {
    const onSelect = vi.fn();
    const groups = buildAvailableModelGroups(
      [
        {
          id: "p-1",
          name: "OpenAI",
          kind: "openai",
          baseUrl: null,
          defaultModel: "gpt-4o",
          models: ["gpt-4o", "gpt-4.1-mini"],
          priority: 10,
          enabled: true,
          supportsTools: true,
          supportsVision: true,
          status: "ok",
          lastError: null,
          createdAt: "2026-12-15T10:00:00Z",
          updatedAt: "2026-12-15T10:00:00Z",
          credentials: [],
        },
      ],
      null,
      null
    );

    render(
      <I18nextProvider i18n={i18n}>
        <AuraModelSelector
          groups={groups}
          activeProvider="openai"
          activeModel="gpt-4o"
          compact={true}
          disabled={true}
          onSelectModel={onSelect}
        />
      </I18nextProvider>
    );

    const trigger = screen.getByTestId("aura-model-selector-btn");
    // Compact mode hides text label inside button while preserving accessible name & title
    expect(trigger).toHaveClass("w-7");
    expect(trigger).toHaveAttribute("aria-label", expect.stringContaining("gpt-4o"));

    fireEvent.click(trigger);
    expect(screen.getByTestId("aura-model-selector-busy-notice")).toBeInTheDocument();

    const targetOpt = screen.getByTestId("aura-model-option-openai-gpt-4.1-mini");
    expect(targetOpt).toBeDisabled();
    fireEvent.click(targetOpt);
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("switches model in AuraChatPanel without leaving conversation, persists on session, and passes model to agents_run_with_model", async () => {
    await providersApi.upsert({
      name: "MiniMax",
      kind: "minimax",
      defaultModel: "MiniMax-M3.1-Flash",
      models: ["MiniMax-M3.1-Flash", "MiniMax-M3.1"],
      enabled: true,
      priority: 10,
    });
    await providersApi.upsert({
      name: "Ollama Local",
      kind: "ollama",
      defaultModel: "qwen3:8b",
      models: ["qwen3:8b"],
      enabled: true,
      priority: 20,
    });

    expect(await providersApi.list()).toHaveLength(2);
    const listSpy = vi.spyOn(providersApi, "list");
    const updateSpy = vi.spyOn(sessionsApi, "update");
    const runSpy = vi.spyOn(agentsApi, "runWithModel");

    render(
      <I18nextProvider i18n={i18n}>
        <AuraChatPanel />
      </I18nextProvider>
    );

    await waitFor(() => {
      expect(listSpy).toHaveBeenCalled();
    });
    const trigger = await screen.findByTestId("aura-model-selector-btn");
    fireEvent.click(trigger);
    await screen.findByTestId("aura-model-selector-popover");

    const ollamaOpt = await screen.findByTestId("aura-model-option-ollama-qwen3:8b");
    fireEvent.click(ollamaOpt);

    await waitFor(() => {
      expect(updateSpy).toHaveBeenCalledWith(
        expect.any(String),
        expect.objectContaining({ provider: "ollama", model: "qwen3:8b" })
      );
      expect(screen.getByTestId("aura-model-selector-btn")).toHaveTextContent("qwen3:8b");
      expect(screen.getByRole("status")).toHaveTextContent(/qwen3:8b/i);
    });

    // Send a prompt in the same conversation and verify agents_run_with_model receives qwen3:8b
    const input = screen.getByPlaceholderText(/criar tarefa/i);
    fireEvent.change(input, { target: { value: "Explique a arquitetura" } });
    fireEvent.click(screen.getByRole("button", { name: /^Enviar$/i }));

    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          goal: "Explique a arquitetura",
          model: "qwen3:8b",
        })
      );
      const lastCall = runSpy.mock.calls[runSpy.mock.calls.length - 1]?.[0];
      expect(lastCall?.reasoningEffort).toBeUndefined();
    });
  });

  it("renders reasoning effort selector for supported models, persists via settingsApi, and forwards to agents_run_with_model", async () => {
    await providersApi.upsert({
      name: "MiniMax",
      kind: "minimax",
      defaultModel: "MiniMax-M3.1",
      models: ["MiniMax-M3.1"],
      enabled: true,
      priority: 10,
    });
    const setSpy = vi.spyOn(
      (await import("../../lib/ipc")).settingsApi,
      "set"
    );
    const runSpy = vi.spyOn(agentsApi, "runWithModel");

    render(
      <I18nextProvider i18n={i18n}>
        <AuraChatPanel />
      </I18nextProvider>
    );

    const trigger = await screen.findByTestId("aura-model-selector-btn");
    fireEvent.click(trigger);
    await screen.findByTestId("aura-model-selector-popover");

    const m31Opt = await screen.findByTestId("aura-model-option-minimax-MiniMax-M3.1");
    fireEvent.click(m31Opt);
    await waitFor(() => {
      expect(screen.getByTestId("aura-model-selector-btn")).toHaveTextContent("MiniMax-M3.1");
    });

    fireEvent.click(screen.getByTestId("aura-model-selector-btn"));
    const extraHighBtn = await screen.findByTestId("aura-reasoning-effort-extra_high");
    fireEvent.click(extraHighBtn);

    await waitFor(() => {
      expect(setSpy).toHaveBeenCalledWith("ai.reasoning_effort", "xhigh");
    });

    const input = screen.getByPlaceholderText(/criar tarefa/i);
    fireEvent.change(input, { target: { value: "Analise com extra high" } });
    fireEvent.click(screen.getByRole("button", { name: /^Enviar$/i }));

    await waitFor(() => {
      expect(runSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          goal: "Analise com extra high",
          model: "MiniMax-M3.1",
          reasoningEffort: "extra_high",
        })
      );
    });
  });

  it("hides reasoning effort controls for unsupported models", () => {
    const onSelectEffort = vi.fn();
    const groups = buildAvailableModelGroups([], null, null);
    render(
      <I18nextProvider i18n={i18n}>
        <AuraModelSelector
          groups={groups}
          activeProvider="ollama"
          activeModel="qwen3:8b"
          reasoningEffort="medium"
          onSelectReasoningEffort={onSelectEffort}
          onSelectModel={vi.fn()}
        />
      </I18nextProvider>
    );
    fireEvent.click(screen.getByTestId("aura-model-selector-btn"));
    expect(screen.queryByTestId("aura-reasoning-effort-high")).not.toBeInTheDocument();
    expect(screen.getByText(/não oferece controle de esforço/i)).toBeInTheDocument();
  });

  it("warns when the currently selected model is no longer in the provider catalog", () => {
    const groups = buildAvailableModelGroups(
      [
        {
          id: "p-1",
          name: "OpenAI",
          kind: "openai",
          baseUrl: null,
          defaultModel: "gpt-4.1-mini",
          models: ["gpt-4.1-mini"],
          priority: 10,
          enabled: true,
          supportsTools: true,
          supportsVision: false,
          status: "ok",
          lastError: null,
          createdAt: "2026-12-15T10:00:00Z",
          updatedAt: "2026-12-15T10:00:00Z",
          credentials: [],
        },
      ],
      null,
      null
    );
    render(
      <I18nextProvider i18n={i18n}>
        <AuraModelSelector
          groups={groups}
          activeProvider="openai"
          activeModel="removed-model-v1"
          onSelectModel={vi.fn()}
        />
      </I18nextProvider>
    );
    fireEvent.click(screen.getByTestId("aura-model-selector-btn"));
    expect(screen.getByTestId("aura-model-selector-missing-notice")).toHaveTextContent(
      /removed-model-v1/i
    );
  });
});
