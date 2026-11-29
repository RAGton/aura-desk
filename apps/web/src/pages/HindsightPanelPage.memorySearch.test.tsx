import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../lib/i18n";
import { HindsightPanelPage } from "./HindsightPanelPage";
import type { MemorySearchResult } from "../lib/auraTypes";

vi.mock("../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/ipc")>();
  return {
    ...actual,
    hindsightExploreApi: {
      ...actual.hindsightExploreApi,
      banksList: vi.fn(),
      bankStats: vi.fn(),
      memoriesList: vi.fn(),
      documentsList: vi.fn(),
      entitiesList: vi.fn(),
      graph: vi.fn(),
      mentalModels: vi.fn(),
      globalSearch: vi.fn(),
      galaxySnapshot: vi.fn(),
      tagsList: vi.fn(),
      directivesList: vi.fn(),
      operationsList: vi.fn(),
    },
    memoryApi: {
      search: vi.fn(),
      detail: vi.fn(),
      neighbors: vi.fn(),
    },
  };
});

import { hindsightExploreApi, memoryApi } from "../lib/ipc";

const mockExplore = vi.mocked(hindsightExploreApi);
const mockMemory = vi.mocked(memoryApi);

const SEARCH_RESULT: MemorySearchResult = {
  hits: [
    {
      id: "mem-77",
      source: "hindsight",
      bankId: "estudos",
      bankName: "Estudos",
      title: "BGP route reflector",
      content: "Route reflector design notes for IBGP.",
      category: "world",
      origin: "hindsight",
      entities: ["BGP"],
      tags: ["routing"],
      createdAt: "2026-11-22T10:00:00Z",
      matchKind: "entity",
      score: 0.95,
    },
  ],
  total: 1,
  bySource: { hindsight: 1 },
  modesApplied: ["entity"],
  offlineSources: ["lightrag"],
  diagnostic: "lightrag_offline",
};

describe("HindsightPanelPage multi-dimensional search", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en");
  });

  beforeEach(() => {
    vi.clearAllMocks();
    mockExplore.banksList.mockResolvedValue([
      { id: "estudos", name: "Estudos", totalNodes: 2, totalLinks: 1, totalDocuments: 1 },
    ]);
    mockExplore.bankStats.mockResolvedValue({
      bankId: "estudos",
      totalNodes: 2,
      totalLinks: 1,
      totalDocuments: 1,
      nodesByFactType: {},
      linksByLinkType: {},
      pendingOperations: 0,
      failedOperations: 0,
      pendingConsolidation: 0,
      failedConsolidation: 0,
    });
    mockExplore.memoriesList.mockResolvedValue({ items: [], total: 0, limit: 50, offset: 0 });
    mockExplore.documentsList.mockResolvedValue({ items: [], total: 0, limit: 50, offset: 0 });
    mockExplore.entitiesList.mockResolvedValue({ items: [], total: 0, limit: 50, offset: 0 });
    mockExplore.graph.mockResolvedValue({ nodes: [], edges: [], totalUnits: 0 });
    mockExplore.mentalModels.mockResolvedValue({ items: [], total: 0, limit: 25, offset: 0 });
    mockExplore.tagsList.mockResolvedValue([]);
    mockExplore.directivesList.mockResolvedValue([]);
    mockExplore.operationsList.mockResolvedValue([]);
    mockExplore.globalSearch.mockResolvedValue([]);
    mockMemory.search.mockResolvedValue(SEARCH_RESULT);
  });

  it("keeps the classic text search on the Hindsight banks by default", async () => {
    render(<HindsightPanelPage />);

    const searchInput = await screen.findByLabelText(
      "Global search across all banks (e.g., Fortinet, DNS, Rust)...",
    );
    fireEvent.change(searchInput, { target: { value: "Fortinet" } });
    fireEvent.click(screen.getByRole("button", { name: "Search All Banks" }));

    await waitFor(() => {
      expect(mockExplore.globalSearch).toHaveBeenCalledWith("Fortinet", null, null, 30);
    });
    expect(mockMemory.search).not.toHaveBeenCalled();
  });

  it("passes the selected mode and scopes to the unified memory search", async () => {
    render(<HindsightPanelPage />);

    const searchInput = await screen.findByLabelText(
      "Global search across all banks (e.g., Fortinet, DNS, Rust)...",
    );
    fireEvent.change(searchInput, { target: { value: "BGP" } });

    fireEvent.change(screen.getByTestId("hindsight-search-mode"), {
      target: { value: "entity" },
    });
    fireEvent.click(screen.getByTestId("hindsight-search-scope-lightrag"));
    fireEvent.click(screen.getByTestId("hindsight-search-scope-local"));

    fireEvent.click(screen.getByRole("button", { name: "Search All Banks" }));

    await waitFor(() => {
      expect(mockMemory.search).toHaveBeenCalledWith({
        query: "BGP",
        bank: undefined,
        scopes: ["hindsight", "lightrag", "local"],
        modes: ["entity"],
        limit: 30,
      });
    });
    // The classic path is bypassed as soon as another dimension is picked.
    expect(mockExplore.globalSearch).not.toHaveBeenCalled();

    // The result of the unified search is rendered in the Global Hits tab.
    expect(await screen.findByText("Route reflector design notes for IBGP.")).toBeInTheDocument();
    expect(screen.getByTestId("hindsight-global-search-summary")).toHaveTextContent("entity");
    expect(screen.getByTestId("hindsight-global-search-summary")).toHaveTextContent("lightrag");
  });
});
