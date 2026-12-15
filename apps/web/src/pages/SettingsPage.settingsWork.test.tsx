import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";

import i18n from "@/lib/i18n";
import { settingsApi } from "@/lib/ipc";
import { SettingsPage } from "./SettingsPage";

/**
 * The settings are the promise the interface makes to the user: what is
 * written has to be read back, and what is read back has to change the
 * behavior of the application.
 */
describe("SettingsPage — the settings really work", () => {
  beforeEach(async () => {
    localStorage.clear();
    await i18n.changeLanguage("en");
  });

  it("saves a number and reads it back", async () => {
    render(<SettingsPage initialSection="focus" />);

    const field = await screen.findByLabelText("Focus (min)");
    fireEvent.change(field, { target: { value: "37" } });
    fireEvent.submit(field.closest("form")!);

    await waitFor(async () => {
      const value = await settingsApi.get("pomodoro.focus_min");
      expect(value).toBe(37);
    });
  });

  it("saves the interval of the dashboard inside the range the application uses", async () => {
    render(<SettingsPage initialSection="general" />);

    const select = await screen.findByLabelText("Dashboard refresh (sec)");
    fireEvent.change(select, { target: { value: "10" } });

    await waitFor(async () => {
      const value = await settingsApi.get("dashboard.refresh_sec");
      expect(Number(value)).toBe(10);
    });

    // The application polls with at least five seconds — the option of
    // three seconds is not offered, because it would not change anything.
    const offered = Array.from(select.querySelectorAll("option")).map((o) => o.value);
    expect(offered).not.toContain("3");
    expect(offered).toContain("10");
  });

  it("saves the limits of the Hindsight with the keyboard as well", async () => {
    render(<SettingsPage initialSection="hindsight" />);

    const slider = await screen.findByLabelText("Memories per recall");
    fireEvent.change(slider, { target: { value: "17" } });
    fireEvent.keyUp(slider);

    await waitFor(async () => {
      const value = await settingsApi.get("hindsight.recall_top_k");
      expect(Number(value)).toBe(17);
    });
  });

  it("keeps the key of the API masked in the unified provider form", async () => {
    render(<SettingsPage initialSection="ai" />);

    const newBtn = await screen.findByRole("button", { name: /New provider|Novo provider/i });
    fireEvent.click(newBtn);

    const field = await screen.findByPlaceholderText("sk-...");
    expect(field).toHaveAttribute("type", "password");
  });
});
