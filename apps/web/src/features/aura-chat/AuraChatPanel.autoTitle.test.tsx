import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../../lib/i18n";
import { sessionsApi } from "../../lib/ipc";
import { AuraChatPanel } from "./AuraChatPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: () => Promise.resolve(undefined),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe("AuraChatPanel — automatic conversation title", () => {
  beforeEach(async () => {
    localStorage.clear();
    await act(async () => {
      await i18n.changeLanguage("en");
    });
  });

  it("names the conversation from the context of the first exchange", async () => {
    render(<AuraChatPanel />);

    const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "Preciso configurar um servidor Proxmox" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    // The title comes from the conversation, not from the whole message.
    await waitFor(async () => {
      const sessions = await sessionsApi.list();
      const titled = sessions.find((s) => s.title !== "sessions.untitledSession");
      expect(titled?.title).toBe("Servidor Proxmox");
    });
  });

  it("keeps a title the user wrote by hand", async () => {
    render(<AuraChatPanel />);

    const sessions = await sessionsApi.list();
    const current = sessions[0];
    await sessionsApi.rename(current.id, "Meu plano de backup");

    const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "Preciso configurar um servidor Proxmox" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(async () => {
      const after = await sessionsApi.list();
      expect(after.find((s) => s.id === current.id)?.title).toBe("Meu plano de backup");
    });
  });
});
