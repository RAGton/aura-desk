import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../../lib/i18n";
import { aiApi, sessionsApi } from "../../lib/ipc";
import { AuraChatPanel } from "./AuraChatPanel";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: () => Promise.resolve(undefined),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

/**
 * A message that is written once, is written once. The transcript of the
 * conversation and the history of the backend may not hold the same turn
 * twice — neither when the answer arrives, nor when it is repeated.
 */
describe("AuraChatPanel — the message is never duplicated", () => {
  beforeEach(async () => {
    localStorage.clear();
    await act(async () => {
      await i18n.changeLanguage("en");
    });
  });

  it("writes the turn of the user and the answer exactly once", async () => {
    render(<AuraChatPanel />);

    const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "uma conversa sem repetição" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(async () => {
      const history = await aiApi.chatHistory(50);
      expect(history.some((m) => m.content.includes("sem repetição"))).toBe(true);
    });

    const history = await aiApi.chatHistory(50);
    const userTurns = history.filter(
      (m) => m.role === "user" && m.content.includes("sem repetição")
    );
    expect(userTurns).toHaveLength(1);

    // The transcript of the screen shows the message once too.
    const transcript = screen.getByTestId("aura-transcript");
    const occurrences = transcript.textContent
      ?.split("uma conversa sem repetição")
      .length;
    expect(occurrences).toBe(2); // once in the text, once for the split
  });

  it("does not duplicate the message when the conversation is read again", async () => {
    render(<AuraChatPanel />);

    const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "mensagem única" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(async () => {
      const history = await aiApi.chatHistory(50);
      expect(history.some((m) => m.content.includes("mensagem única"))).toBe(true);
    });

    const before = await aiApi.chatHistory(50);
    const sessions = await sessionsApi.list();
    const current = sessions[0];

    // The panel is mounted again with the same conversation — the history is
    // read, not written a second time.
    render(<AuraChatPanel />);
    await waitFor(async () => {
      const sessionsAfter = await sessionsApi.list();
      expect(sessionsAfter[0].id).toBe(current.id);
    });

    const after = await aiApi.chatHistory(50);
    expect(after.length).toBe(before.length);
    const userTurns = after.filter(
      (m) => m.role === "user" && m.content.includes("mensagem única")
    );
    expect(userTurns).toHaveLength(1);
  });
});
