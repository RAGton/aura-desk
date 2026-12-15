import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "../lib/i18n";
import { hindsightExploreApi, type HindsightGalaxySnapshot } from "../lib/ipc";
import { AuraPyramidStation } from "./AuraPyramidStation";

function createMock2dContext() {
  const gradient = { addColorStop: vi.fn() };
  return {
    setTransform: vi.fn(),
    clearRect: vi.fn(),
    save: vi.fn(),
    restore: vi.fn(),
    translate: vi.fn(),
    rotate: vi.fn(),
    beginPath: vi.fn(),
    closePath: vi.fn(),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    quadraticCurveTo: vi.fn(),
    arc: vi.fn(),
    ellipse: vi.fn(),
    rect: vi.fn(),
    clip: vi.fn(),
    fill: vi.fn(),
    stroke: vi.fn(),
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
    fillText: vi.fn(),
    createLinearGradient: vi.fn(() => gradient),
    createRadialGradient: vi.fn(() => gradient),
    setLineDash: vi.fn(),
    measureText: vi.fn(() => ({ width: 20 })),
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    globalAlpha: 1,
    font: "",
    textAlign: "left",
    textBaseline: "middle",
    shadowColor: "",
    shadowBlur: 0,
  };
}

describe("AuraPyramidStation & MemoryGlobeInspector", () => {
  const originalGetContext = HTMLCanvasElement.prototype.getContext;
  const originalRaf = window.requestAnimationFrame;
  const originalCaf = window.cancelAnimationFrame;

  const sampleSnapshot: HindsightGalaxySnapshot = {
    online: true,
    totalRealNodes: 42,
    banks: [
      { id: "estudos", name: "estudos", totalNodes: 25, totalLinks: 100, totalDocuments: 5 },
      { id: "engenharia", name: "engenharia", totalNodes: 17, totalLinks: 50, totalDocuments: 3 },
    ],
    globes: [
      {
        id: "uuid-globe-1",
        bankId: "estudos",
        bankName: "estudos",
        title: "Fortinet ZTNA Architecture",
        content: "Detailed notes about Zero Trust Network Access with FortiGate",
        factType: "world",
        date: "2026-11-21T18:00:00Z",
        context: "nse1-ztna",
        documentId: "doc-1",
        entities: ["Fortinet", "ZTNA"],
        tags: ["security"],
      },
      {
        id: "uuid-globe-2",
        bankId: "engenharia",
        bankName: "engenharia",
        title: "Rust SQLite WAL Layer",
        content: "Clean hexagonal architecture for SQLite WAL connection pooling",
        factType: "experience",
        date: "2026-11-22T09:00:00Z",
        context: "auradesk-rust",
        documentId: "doc-2",
        entities: ["Rust", "SQLite"],
        tags: ["architecture"],
      },
    ],
    links: [
      {
        source: "uuid-globe-1",
        target: "uuid-globe-2",
        bankId: "estudos",
        linkType: "semantic",
        weight: 0.9,
        entityName: "SecurityDesign",
      },
    ],
  };

  beforeEach(async () => {
    await act(async () => {
      await i18n.changeLanguage("en");
    });
    const ctx2d = createMock2dContext();
    HTMLCanvasElement.prototype.getContext = vi.fn(function (contextId: string) {
      if (contextId === "2d") {
        return ctx2d as unknown as RenderingContext;
      }
      return null;
    }) as unknown as typeof HTMLCanvasElement.prototype.getContext;

    let rafCount = 0;
    window.requestAnimationFrame = vi.fn((cb: FrameRequestCallback) => {
      rafCount += 1;
      if (rafCount <= 1) cb(16);
      return rafCount;
    });
    window.cancelAnimationFrame = vi.fn();
  });

  afterEach(() => {
    HTMLCanvasElement.prototype.getContext = originalGetContext;
    window.requestAnimationFrame = originalRaf;
    window.cancelAnimationFrame = originalCaf;
    vi.restoreAllMocks();
  });

  it("loads real galaxySnapshot globes, searches and flies to a globe, traverses connected globes, and returns to galaxy", async () => {
    const memGetSpy = vi.spyOn(hindsightExploreApi, "memoryGet").mockResolvedValue({
      id: "uuid-globe-1",
      text: "Full hydrated text about FortiGate ZTNA policies.",
      context: "nse1-ztna",
      date: "2026-11-21T18:00:00Z",
      factType: "world",
      documentId: "doc-1",
      entities: ["Fortinet", "ZTNA"],
      tags: ["security"],
      sourceMemoryIds: [],
      sourceMemories: [],
      history: [{ id: "h1", text: "Initial capture", action: "retain", raw: {} }],
    });

    const onOpenBank = vi.fn();

    render(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={{
            configuredProvider: "ollama",
            activeProvider: "ollama",
            model: "qwen3:8b",
            hasApiKey: false,
            hermesCliAvailable: false,
            codexCliAvailable: false,
            ready: true,
          }}
          hindsightStatus={{
            enabled: true,
            baseUrl: "http://127.0.0.1:8919",
            defaultBank: "estudos",
            autoCreateBanks: true,
            dailyMaintenance: true,
            lastMaintenanceDate: "2026-11-22",
            online: true,
            banks: ["estudos", "engenharia"],
            localCount: 0,
          }}
          raglightStatus={null}
          galaxySnapshot={sampleSnapshot}
          onOpenHindsightBank={onOpenBank}
        />
      </I18nextProvider>
    );

    const searchInput = screen.getByTestId("galaxy-search-input");
    fireEvent.change(searchInput, { target: { value: "Fortinet" } });

    const matchBtn = await screen.findByText(/Fortinet ZTNA Architecture/i);
    fireEvent.click(matchBtn);

    await waitFor(() => {
      expect(screen.getByTestId("memory-globe-inspector")).toBeInTheDocument();
      expect(memGetSpy).toHaveBeenCalledWith("estudos", "uuid-globe-1");
    });

    expect(
      screen.getByText(/Full hydrated text about FortiGate ZTNA policies/i)
    ).toBeInTheDocument();

    // Traverse to connected globe #2 directly inside inspector
    const connectedBtn = screen.getByRole("button", { name: /Rust SQLite WAL Layer/i });
    fireEvent.click(connectedBtn);

    await waitFor(() => {
      expect(memGetSpy).toHaveBeenCalledWith("engenharia", "uuid-globe-2");
    });

    fireEvent.click(screen.getByRole("button", { name: /Open in Hindsight Panel/i }));
    expect(onOpenBank).toHaveBeenCalledWith("engenharia");

    fireEvent.click(screen.getByTestId("back-to-galaxy-btn"));
    await waitFor(() => {
      expect(screen.queryByTestId("memory-globe-inspector")).not.toBeInTheDocument();
    });
  });

  it("handles focusedMemoryId fly-to and station zoom/expand/reset controls cleanly", async () => {
    const onFocusedHandled = vi.fn();
    render(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          galaxySnapshot={sampleSnapshot}
          focusedMemoryId="uuid-globe-2"
          onFocusedMemoryHandled={onFocusedHandled}
        />
      </I18nextProvider>
    );

    await waitFor(() => {
      expect(onFocusedHandled).toHaveBeenCalled();
      expect(screen.getByTestId("memory-globe-inspector")).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /Zoom in/i }));
    fireEvent.click(screen.getByRole("button", { name: /Zoom out/i }));
    fireEvent.click(screen.getByRole("button", { name: /4D layer/i }));
    fireEvent.click(screen.getByRole("button", { name: /Reset view/i }));
  });

  it("distinguishes thinking and speaking choreography states on the 3D station", () => {
    const { rerender } = render(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          thinking={false}
          speaking={false}
        />
      </I18nextProvider>
    );

    const station = screen.getByTestId("aura-pyramid-station");
    expect(station).toHaveAttribute("data-aura-motion-state", "idle");
    expect(screen.getByText(/Stable orbit/i)).toBeInTheDocument();

    rerender(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          thinking={true}
          speaking={false}
        />
      </I18nextProvider>
    );
    expect(station).toHaveAttribute("data-aura-motion-state", "thinking");
    expect(screen.getByText(/Aura thinking/i)).toBeInTheDocument();

    rerender(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          thinking={false}
          speaking={true}
        />
      </I18nextProvider>
    );
    expect(station).toHaveAttribute("data-aura-motion-state", "speaking");
    expect(screen.getByText(/Aura speaking/i)).toBeInTheDocument();
  });

  it("supports processing, tool-execution, error, and real activeModels without fabricating nodes", () => {
    const { rerender } = render(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          processing={true}
          activeModels={[]}
        />
      </I18nextProvider>
    );

    const station = screen.getByTestId("aura-pyramid-station");
    expect(station).toHaveAttribute("data-aura-motion-state", "processing");

    rerender(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          toolActive={true}
          activeModels={[{ provider: "openai", model: "gpt-4o" }]}
        />
      </I18nextProvider>
    );
    expect(station).toHaveAttribute("data-aura-motion-state", "tool-execution");

    rerender(
      <I18nextProvider i18n={i18n}>
        <AuraPyramidStation
          aiStatus={null}
          hindsightStatus={null}
          raglightStatus={null}
          hasError={true}
        />
      </I18nextProvider>
    );
    expect(station).toHaveAttribute("data-aura-motion-state", "error");
  });

  it("supports keyboard orbit, zoom, Escape, multi-touch pointer safety, and prefers-reduced-motion", async () => {
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query === "(prefers-reduced-motion: reduce)",
      media: query,
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })) as unknown as typeof window.matchMedia;

    const orbitEvents: string[] = [];
    const legacyEvents: string[] = [];
    const onOrbit = () => orbitEvents.push("orbit");
    const onLegacy = () => legacyEvents.push("legacy");
    window.addEventListener("auradesk://camera-orbit", onOrbit);
    window.addEventListener("aura:station-camera", onLegacy);

    try {
      render(
        <I18nextProvider i18n={i18n}>
          <AuraPyramidStation
            aiStatus={null}
            hindsightStatus={null}
            raglightStatus={null}
            galaxySnapshot={sampleSnapshot}
          />
        </I18nextProvider>
      );

      const canvas = screen.getByRole("img", { name: /Aura/i });
      expect(canvas).toHaveAttribute("tabindex", "0");

      // In reduced-motion mode, RAF loop is not scheduled continuously
      const rafCallsInitial = (window.requestAnimationFrame as unknown as ReturnType<typeof vi.fn>)
        .mock.calls.length;
      expect(rafCallsInitial).toBe(0);

      fireEvent.keyDown(canvas, { key: "ArrowRight" });
      fireEvent.keyDown(canvas, { key: "ArrowUp" });
      fireEvent.keyDown(canvas, { key: "+" });
      fireEvent.keyDown(canvas, { key: "-" });

      expect(orbitEvents.length).toBeGreaterThanOrEqual(2);
      expect(legacyEvents).toHaveLength(0);

      // Multi-touch pointer safety: pointerId 1 starts drag, pointerId 2 must not interfere
      fireEvent.pointerDown(canvas, { button: 0, pointerId: 1, clientX: 100, clientY: 100 });
      fireEvent.pointerMove(canvas, { pointerId: 2, clientX: 250, clientY: 250 });
      fireEvent.pointerUp(canvas, { pointerId: 1, clientX: 100, clientY: 100 });

      // Escape closes BankExplorerDrawer
      const hindsightPill = screen.getByRole("button", { name: /Hindsight/i });
      fireEvent.click(hindsightPill);
      await waitFor(() => {
        expect(screen.getByTestId("aura-bank-explorer")).toBeInTheDocument();
      });

      fireEvent.keyDown(canvas, { key: "Escape" });
      await waitFor(() => {
        expect(screen.queryByTestId("aura-bank-explorer")).not.toBeInTheDocument();
      });
    } finally {
      window.removeEventListener("auradesk://camera-orbit", onOrbit);
      window.removeEventListener("aura:station-camera", onLegacy);
      window.matchMedia = originalMatchMedia;
    }
  });
});
