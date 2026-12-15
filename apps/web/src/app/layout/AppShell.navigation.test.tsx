import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { AppShell } from "./AppShell";
import { initialTabFromLocation, tabToPath, type TabKey } from "./navigation";

const tauriListeners = new Map<string, (event: { payload: unknown }) => void>();
let mockIsTauri = false;

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (eventName: string, handler: (event: { payload: unknown }) => void) => {
    tauriListeners.set(eventName, handler);
    return () => {
      tauriListeners.delete(eventName);
    };
  }),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    isTauriRuntime: () => mockIsTauri,
    aiApi: {
      ...actual.aiApi,
      providerStatus: vi.fn(async () => ({
        activeProvider: "openai",
        model: "gpt-4o",
        ready: true,
      })),
    },
  };
});

describe("AppShell UX-02 Navigation, Sidebar & TopContextBar", () => {
  beforeEach(() => {
    localStorage.clear();
    tauriListeners.clear();
    mockIsTauri = false;
    window.history.replaceState(null, "", "/");
  });

  it("maps all 15 AppShell routes/aliases cleanly via initialTabFromLocation and tabToPath", () => {
    const cases: Array<[string, TabKey, string]> = [
      ["/", "hermes", "/"],
      ["/chat", "hermes", "/"],
      ["/aura", "hermes", "/"],
      ["/dashboard", "dashboard", "/dashboard"],
      ["/tasks", "kanban", "/tasks"],
      ["/kanban", "kanban", "/tasks"],
      ["/pomodoro", "pomodoro", "/pomodoro"],
      ["/alerts", "reminders", "/alerts"],
      ["/reminders", "reminders", "/alerts"],
      ["/reports", "reports", "/reports"],
      ["/sessions", "sessions", "/sessions"],
      ["/hindsight", "hindsight", "/hindsight"],
      ["/knowledge", "knowledge", "/knowledge"],
      ["/agents", "agents", "/agents"],
      ["/settings", "settings", "/settings"],
    ];

    for (const [pathname, expectedTab, expectedCanonicalPath] of cases) {
      window.history.replaceState(null, "", pathname);
      const tab = initialTabFromLocation();
      expect(tab).toBe(expectedTab);
      expect(tabToPath(tab)).toBe(expectedCanonicalPath);
    }
  });

  it("toggles sidebar between expanded (w-60 / 240px) and compact (w-16 / 64px) and persists across remount", async () => {
    const { unmount } = render(<AppShell />);

    const sidebar = await screen.findByTestId("app-sidebar");
    expect(sidebar.className).toContain("w-60");

    fireEvent.click(screen.getByTestId("sidebar-collapse-btn"));
    expect(sidebar.className).toContain("w-16");
    expect(localStorage.getItem("auradesk_sidebar_mode_v2")).toBe("compact");

    unmount();
    render(<AppShell />);

    const remountedSidebar = await screen.findByTestId("app-sidebar");
    expect(remountedSidebar.className).toContain("w-16");

    fireEvent.click(screen.getByTestId("sidebar-expand-btn"));
    expect(remountedSidebar.className).toContain("w-60");
    expect(localStorage.getItem("auradesk_sidebar_mode_v2")).toBe("expanded");
  });

  it("collapses and expands domain groups and persists collapsed state", async () => {
    const { unmount } = render(<AppShell />);

    const execToggle = await screen.findByTestId("nav-group-toggle-execution");
    expect(execToggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByTestId("nav-item-kanban")).toBeInTheDocument();

    fireEvent.click(execToggle);
    expect(execToggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByTestId("nav-item-kanban")).not.toBeInTheDocument();

    unmount();
    render(<AppShell />);

    const remountedToggle = await screen.findByTestId("nav-group-toggle-execution");
    expect(remountedToggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByTestId("nav-item-kanban")).not.toBeInTheDocument();
  });

  it("opens and closes the mobile navigation drawer from TopContextBar", async () => {
    render(<AppShell />);

    const mobileBtn = await screen.findByTestId("mobile-menu-btn");
    expect(screen.queryByTestId("app-sidebar-mobile-drawer")).not.toBeInTheDocument();

    fireEvent.click(mobileBtn);
    const drawer = await screen.findByTestId("app-sidebar-mobile-drawer");
    expect(drawer).toBeInTheDocument();

    fireEvent.click(within(drawer).getByTestId("mobile-drawer-close"));
    await waitFor(() => {
      expect(screen.queryByTestId("app-sidebar-mobile-drawer")).not.toBeInTheDocument();
    });
  });

  it("displays active context breadcrumb, provider badge, and opens CommandPalette from TopContextBar", async () => {
    render(<AppShell />);

    const topBar = await screen.findByTestId("top-context-bar");
    expect(within(topBar).getByText(/Workspace/i)).toBeInTheDocument();

    await waitFor(() => {
      expect(within(topBar).getByText(/openai · gpt-4o/i)).toBeInTheDocument();
    });

    fireEvent.click(screen.getByTestId("nav-item-hindsight"));
    await waitFor(() => {
      expect(within(topBar).getByText(/Inteligência/i)).toBeInTheDocument();
    });

    fireEvent.click(screen.getByTestId("top-bar-command-palette"));
    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });

  it("handles Tauri auradesk://navigate events to switch active tabs", async () => {
    mockIsTauri = true;
    render(<AppShell />);

    await waitFor(() => {
      expect(tauriListeners.has("auradesk://navigate")).toBe(true);
    });

    const handler = tauriListeners.get("auradesk://navigate");
    expect(handler).toBeDefined();
    handler?.({ payload: "hindsight" });

    await waitFor(() => {
      expect(screen.getByTestId("nav-item-hindsight")).toHaveAttribute("aria-current", "page");
    });
  });
});
