import { render, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it } from "vitest";

import { sessionsApi } from "../../lib/ipc";
import { AppShell } from "./AppShell";

/**
 * The scenarios of the launch: the application opens on a fresh
 * conversation, the old ones stay in the history and no message is lost.
 */
function renderShell() {
  return render(
    <MemoryRouter>
      <AppShell />
    </MemoryRouter>
  );
}

describe("AppShell — the launch of the application", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("opens on a new conversation and keeps the previous ones in the history", async () => {
    // The first launch.
    const first = renderShell();

    await waitFor(async () => {
      const sessions = await sessionsApi.list();
      expect(sessions.length).toBeGreaterThanOrEqual(1);
    });

    const afterFirstLaunch = await sessionsApi.list();
    const current = afterFirstLaunch[0];
    expect(current.messageCount).toBe(0);

    // The conversation receives a turn.
    await sessionsApi.appendMessage(current.id, "user", "primeira conversa");
    await waitFor(async () => {
      const sessions = await sessionsApi.list();
      expect(sessions[0].messageCount).toBe(1);
    });

    // The application is closed and opened again.
    first.unmount();
    renderShell();

    await waitFor(async () => {
      const sessions = await sessionsApi.list();
      // The new conversation was created — and the old one is still there.
      expect(sessions.length).toBeGreaterThan(afterFirstLaunch.length);
    });

    const afterSecondLaunch = await sessionsApi.list();
    const fresh = afterSecondLaunch[0];
    expect(fresh.id).not.toBe(current.id);
    expect(fresh.messageCount).toBe(0);

    // The old conversation kept its message.
    const old = afterSecondLaunch.find((session) => session.id === current.id);
    expect(old).toBeDefined();
    expect(old?.messageCount).toBe(1);
  });

  it("reuses an empty conversation instead of filling the history with empty ones", async () => {
    const first = renderShell();

    await waitFor(async () => {
      const sessions = await sessionsApi.list();
      expect(sessions.length).toBeGreaterThanOrEqual(1);
    });
    const before = await sessionsApi.list();
    first.unmount();

    // The second launch finds an empty conversation and reuses it.
    renderShell();
    await waitFor(async () => {
      const sessions = await sessionsApi.list();
      expect(sessions.length).toBe(before.length);
    });
  });
});
