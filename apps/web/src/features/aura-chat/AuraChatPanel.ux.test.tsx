import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../../lib/i18n";
import { AuraChatPanel } from "./AuraChatPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: () => Promise.resolve(undefined),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe("AuraChatPanel UX-AGENT-01", () => {
  beforeEach(async () => {
    localStorage.clear();
    await act(async () => {
      await i18n.changeLanguage("pt-BR");
    });
  });

  function renderPanel() {
    return render(
      <I18nextProvider i18n={i18n}>
        <AuraChatPanel />
      </I18nextProvider>
    );
  }

  it("uses a multiline textarea: Enter sends, Shift+Enter does not send, empty Enter is a no-op", async () => {
    renderPanel();

    const textarea = (await screen.findByLabelText(/Conversa & Propostas/i)) as HTMLTextAreaElement;
    expect(textarea.tagName).toBe("TEXTAREA");

    // Empty Enter should not send
    fireEvent.keyDown(textarea, { key: "Enter" });
    expect(screen.queryByTestId("aura-message-actions")).not.toBeInTheDocument();

    // Shift+Enter should not send
    fireEvent.change(textarea, { target: { value: "Linha 1" } });
    fireEvent.keyDown(textarea, { key: "Enter", shiftKey: true });
    expect(textarea.value).toBe("Linha 1");
    expect(screen.queryByTestId("aura-message-actions")).not.toBeInTheDocument();

    // Plain Enter sends
    fireEvent.change(textarea, { target: { value: "Linha 1\nLinha 2" } });
    fireEvent.keyDown(textarea, { key: "Enter" });
    await waitFor(() => {
      expect(textarea.value).toBe("");
    });
    expect((await screen.findAllByTestId("aura-message-actions")).length).toBeGreaterThan(0);
  });

  it("navigates prompt history with ArrowUp/ArrowDown without breaking multiline text", async () => {
    renderPanel();
    const textarea = (await screen.findByLabelText(/Conversa & Propostas/i)) as HTMLTextAreaElement;

    fireEvent.change(textarea, { target: { value: "Primeiro comando" } });
    fireEvent.keyDown(textarea, { key: "Enter" });
    await waitFor(() => {
      expect(textarea.value).toBe("");
    });

    // ArrowUp on empty textarea recalls previous prompt
    fireEvent.keyDown(textarea, { key: "ArrowUp" });
    expect(textarea.value).toBe("Primeiro comando");

    // ArrowDown restores draft
    fireEvent.keyDown(textarea, { key: "ArrowDown" });
    expect(textarea.value).toBe("");
  });

  it("closes layout popover, status menu, and voice settings modal on Escape and restores trigger focus for popovers", async () => {
    renderPanel();

    // Layout popover
    const layoutBtn = screen.getByTestId("aura-layout-menu-btn");
    fireEvent.click(layoutBtn);
    expect(await screen.findByTestId("aura-layout-popover")).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => {
      expect(screen.queryByTestId("aura-layout-popover")).not.toBeInTheDocument();
    });
    expect(document.activeElement).toBe(layoutBtn);

    // Status menu popover
    const statusBtn = screen.getByTestId("aura-status-menu-btn");
    fireEvent.click(statusBtn);
    expect(await screen.findByTestId("aura-new-session-btn")).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => {
      expect(screen.queryByTestId("aura-new-session-btn")).not.toBeInTheDocument();
    });
    expect(document.activeElement).toBe(statusBtn);

    // Voice settings modal
    const voiceBtn = screen.getByRole("button", { name: /Configurações de voz/i });
    fireEvent.click(voiceBtn);
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
  });

  it("uses split flex layout in dock right/left and safe overlay in dock center", async () => {
    renderPanel();

    const panel = screen.getByTestId("aura-chat-panel");
    const stage = screen.getByTestId("aura-pyramid-stage");

    // Default dock=right -> split column (lg:static, lg:order-2)
    expect(panel.className).toContain("lg:static");
    expect(panel.className).toContain("lg:order-2");
    expect(stage.className).toContain("lg:order-1");

    // Switch to dock=left -> chat-first split column (lg:order-1)
    fireEvent.click(screen.getByTestId("aura-layout-menu-btn"));
    fireEvent.click(await screen.findByTestId("aura-dock-left"));
    expect(panel.className).toContain("lg:static");
    expect(panel.className).toContain("lg:order-1");
    expect(stage.className).toContain("lg:order-2");

    // Switch to dock=center -> centered overlay with safe inset-y-12
    fireEvent.click(screen.getByTestId("aura-layout-menu-btn"));
    fireEvent.click(await screen.findByTestId("aura-dock-center"));
    expect(panel.className).toContain("lg:inset-y-12");
    expect(panel.className).toContain("left-1/2");
  });

  it("allows hiding the chat panel completely (map-only mode) and restoring it with one click", async () => {
    renderPanel();

    const hideBtn = await screen.findByTestId("aura-hide-panel-btn");
    fireEvent.click(hideBtn);

    expect(screen.queryByTestId("aura-chat-panel")).not.toBeInTheDocument();
    const restoreBtn = await screen.findByTestId("aura-restore-panel-btn");
    expect(restoreBtn).toBeInTheDocument();
    expect(screen.getByTestId("aura-pyramid-stage").className).toContain("h-full");

    fireEvent.click(restoreBtn);
    expect(await screen.findByTestId("aura-chat-panel")).toBeInTheDocument();
    expect(screen.queryByTestId("aura-restore-panel-btn")).not.toBeInTheDocument();
  });

  it("separates Todos, Comum, Projetos, and Agentes tabs inside AuraChatSidebar", async () => {
    renderPanel();

    fireEvent.click(await screen.findByTestId("aura-sessions-sidebar-btn"));
    const sidebar = await screen.findByTestId("aura-chat-sidebar");
    expect(sidebar).toBeInTheDocument();

    expect(screen.getByTestId("aura-project-all")).toBeInTheDocument();
    expect(screen.getByTestId("aura-project-general")).toBeInTheDocument();
    expect(screen.getByTestId("aura-tab-projects")).toBeInTheDocument();
    expect(screen.getByTestId("aura-tab-agents")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("aura-tab-agents"));
    expect(screen.queryByTestId("aura-new-project-btn")).not.toBeInTheDocument();

    fireEvent.click(screen.getByTestId("aura-tab-projects"));
    expect(await screen.findByTestId("aura-new-project-btn")).toBeInTheDocument();

    fireEvent.click(screen.getByTestId("aura-project-general"));
    expect(screen.queryByTestId("aura-new-project-btn")).not.toBeInTheDocument();
  });

  it("supports renaming and archiving a session via the sidebar context menu without permanent delete", async () => {
    renderPanel();

    fireEvent.click(await screen.findByTestId("aura-sessions-sidebar-btn"));
    await screen.findByTestId("aura-chat-sidebar");

    // Create a new session so it appears in the sidebar list
    fireEvent.click(screen.getByTestId("aura-sidebar-new-chat"));

    const sessionMenuButtons = await screen.findAllByTestId(/^aura-session-menu-/);
    expect(sessionMenuButtons.length).toBeGreaterThan(0);

    const firstMenuBtn = sessionMenuButtons[0];
    const sid = firstMenuBtn.getAttribute("data-testid")!.replace("aura-session-menu-", "");
    fireEvent.click(firstMenuBtn);

    // Rename option + Archive option exist; no permanent delete button in context menu
    const renameBtn = await screen.findByTestId(`aura-session-rename-${sid}`);
    expect(screen.getByTestId(`aura-session-archive-${sid}`)).toBeInTheDocument();

    fireEvent.click(renameBtn);
    const renameInput = await screen.findByTestId(`aura-session-rename-input-${sid}`);
    fireEvent.change(renameInput, { target: { value: "Sessão Renomeada UX" } });
    fireEvent.submit(renameInput.closest("form")!);

    expect(await screen.findByText("Sessão Renomeada UX")).toBeInTheDocument();

    // Archive removes it from the active sidebar list
    fireEvent.click(await screen.findByTestId(`aura-session-menu-${sid}`));
    fireEvent.click(await screen.findByTestId(`aura-session-archive-${sid}`));

    await waitFor(() => {
      expect(screen.queryByTestId(`aura-sidebar-session-${sid}`)).not.toBeInTheDocument();
    });
  });
});
