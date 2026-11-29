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

describe("AuraChatPanel — new chat session action", () => {
  beforeEach(async () => {
    localStorage.clear();
    await act(async () => {
      await i18n.changeLanguage("en");
    });
  });

  it("creates a brand new session and starts a clean conversation from the panel header", async () => {
    render(<AuraChatPanel />);

    const before = await sessionsApi.list();
    expect(before.map((s) => s.id)).toEqual(["default"]);

    // Put a turn in the current conversation first.
    const input = screen.getByPlaceholderText(/create task: Review sprint backlog/i);
    fireEvent.change(input, { target: { value: "first conversation" } });
    fireEvent.click(screen.getByRole("button", { name: /^Send$/i }));

    await waitFor(() => {
      expect(screen.getByTestId("aura-transcript")).toHaveTextContent("first conversation");
    });

    fireEvent.click(screen.getByTestId("aura-new-chat-session-btn"));

    await waitFor(async () => {
      const after = await sessionsApi.list();
      expect(after.length).toBe(2);
      expect(after.some((s) => s.id !== "default")).toBe(true);
    });

    const after = await sessionsApi.list();
    const created = after.find((s) => s.id !== "default")!;
    expect(created.status).toBe("active");
    expect(created.messageCount).toBe(0);

    // The transcript of the previous session is not mixed into the new one.
    await waitFor(() => {
      expect(screen.getByTestId("aura-transcript")).not.toHaveTextContent("first conversation");
    });
  });
});
