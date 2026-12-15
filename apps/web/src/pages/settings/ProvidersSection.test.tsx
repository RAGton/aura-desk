import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../../lib/i18n";
import { providersApi } from "../../lib/ipc";
import { ProvidersSection } from "./ProvidersSection";

describe("ProvidersSection", () => {
  beforeEach(async () => {
    window.localStorage.clear();
    await i18n.changeLanguage("pt-BR");
  });

  it("creates a provider with models and initial API key, activates it, and tests connection", async () => {
    const upsertSpy = vi.spyOn(providersApi, "upsert");
    const addCredSpy = vi.spyOn(providersApi, "addCredential").mockResolvedValue({
      id: "cred-1",
      providerId: "prov-1",
      label: "default",
      priority: 100,
      enabled: true,
      status: "ok",
      unavailableUntil: null,
      lastError: null,
      lastUsedAt: null,
      secretHint: "sk-...123",
      createdAt: "2026-12-15T10:00:00Z",
      updatedAt: "2026-12-15T10:00:00Z",
    });
    const setActiveSpy = vi.spyOn(providersApi, "setActive");
    const testSpy = vi.spyOn(providersApi, "test").mockResolvedValue({
      ok: true,
      kind: "openai",
      model: "gpt-4.1-mini",
      message: "Conectado",
    });

    render(
      <I18nextProvider i18n={i18n}>
        <ProvidersSection />
      </I18nextProvider>
    );

    const newBtn = await screen.findByRole("button", { name: /Novo provider/i });
    fireEvent.click(newBtn);

    fireEvent.change(screen.getByPlaceholderText(/OpenAI principal/i), {
      target: { value: "OpenAI Prod" },
    });
    fireEvent.change(screen.getByPlaceholderText("gpt-4.1-mini"), {
      target: { value: "gpt-4.1-mini" },
    });
    fireEvent.change(screen.getByPlaceholderText("gpt-4.1-mini, gpt-4o"), {
      target: { value: "gpt-4.1-mini, gpt-4o" },
    });
    fireEvent.change(screen.getByPlaceholderText("sk-..."), {
      target: { value: "sk-secret-123" },
    });

    fireEvent.click(screen.getByRole("button", { name: /^Salvar$/i }));

    await waitFor(() => {
      expect(upsertSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          name: "OpenAI Prod",
          kind: "openai",
          defaultModel: "gpt-4.1-mini",
          models: ["gpt-4.1-mini", "gpt-4o"],
        })
      );
      expect(addCredSpy).toHaveBeenCalledWith(
        expect.any(String),
        "default",
        "sk-secret-123"
      );
    });

    expect(await screen.findByText("OpenAI Prod")).toBeInTheDocument();

    const activateBtn = screen.getByRole("button", { name: /Usar este provider/i });
    fireEvent.click(activateBtn);
    await waitFor(() => {
      expect(setActiveSpy).toHaveBeenCalled();
    });

    const testBtn = screen.getByRole("button", { name: /Testar/i });
    fireEvent.click(testBtn);
    await waitFor(() => {
      expect(testSpy).toHaveBeenCalled();
    });

    const listModelsSpy = vi.spyOn(providersApi, "listModels").mockResolvedValue({
      providerId: "prov-1",
      providerKind: "openai",
      fetchedAt: "2026-12-15T18:00:00Z",
      manualOnly: false,
      note: null,
      models: [
        {
          providerId: "prov-1",
          modelId: "o3-mini",
          displayName: "o3-mini",
          supportsTools: true,
          supportsReasoning: true,
          supportsVision: null,
          supportsStreaming: true,
          contextWindow: 128000,
          capabilitiesSource: "provider_api",
          capabilitiesConfidence: "high",
        },
      ],
    });
    const discoverBtn = screen.getByRole("button", { name: /Atualizar modelos/i });
    fireEvent.click(discoverBtn);
    await waitFor(() => {
      expect(listModelsSpy).toHaveBeenCalled();
      expect(screen.getByText("o3-mini")).toBeInTheDocument();
      expect(screen.getByText("Reasoning")).toBeInTheDocument();
    });
  });
});
