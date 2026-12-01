import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../lib/i18n";
import type { MemoryDetail } from "../lib/ipc";

const { mockMemoryApi, mockExploreApi } = vi.hoisted(() => ({
  mockMemoryApi: {
    detail: vi.fn(),
    search: vi.fn(),
    neighbors: vi.fn(),
  },
  mockExploreApi: {
    memoryGet: vi.fn(),
  },
}));

vi.mock("../lib/ipc", () => ({
  memoryApi: mockMemoryApi,
  hindsightExploreApi: mockExploreApi,
}));

import { MemoryGlobeInspector, type SelectedGalaxyGlobe } from "./MemoryGlobeInspector";

const GLOBE: SelectedGalaxyGlobe = {
  id: "8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70",
  bankId: "estudos",
  bankName: "Estudos",
  title: "BGP prepending notes",
  content: "BGP peering uses AS-PATH prepending.",
  factType: "world",
  context: "ccnp/bgp",
  entities: ["BGP"],
  tags: ["networking"],
};

function makeDetail(overrides: Partial<MemoryDetail> = {}): MemoryDetail {
  return {
    id: "8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70",
    source: "hindsight",
    bankId: "estudos",
    bankName: "Estudos",
    title: "BGP prepending notes",
    content: "BGP peering uses AS-PATH prepending.",
    category: "world",
    origin: "hindsight",
    createdAt: "2026-11-21T14:00:00Z",
    context: "ccnp/bgp",
    documentId: "doc-est-1",
    entities: ["BGP"],
    tags: ["networking"],
    relations: [
      {
        id: "mem-2",
        source: "hindsight",
        bankId: "estudos",
        title: "Route reflector basics",
        category: "world",
        relationKind: "semantic",
        weight: 0.8,
      },
    ],
    documents: [
      {
        id: "doc-est-1",
        title: "ccnp/bgp",
        preview: "Chapter 4 — BGP in depth",
        origin: "hindsight",
      },
    ],
    databaseRefs: [
      { table: "hindsight.memories", id: "8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70", bank: "estudos" },
    ],
    history: [{ timestamp: "2026-11-21T14:00:00Z", kind: "created", summary: "Retained" }],
    neighbors: [
      {
        id: "mem-3",
        source: "hindsight",
        bankId: "estudos",
        title: "BGP timers tuning",
        relationKind: "entity",
        weight: 0.6,
      },
    ],
    ...overrides,
  };
}

describe("MemoryGlobeInspector", () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    await i18n.changeLanguage("en");
  });

  it("renders the rich detail sections (documents, relations, neighbors, database refs)", async () => {
    mockMemoryApi.detail.mockResolvedValue(makeDetail());

    render(
      <MemoryGlobeInspector
        globe={GLOBE}
        connectedGlobes={[]}
        onSelectGlobe={vi.fn()}
        onBackToGalaxy={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByTestId("memory-inspector-documents")).toBeInTheDocument();
    });

    expect(mockMemoryApi.detail).toHaveBeenCalledWith(
      "hindsight",
      "estudos",
      "8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70",
    );

    const documents = screen.getByTestId("memory-inspector-documents");
    expect(documents).toHaveTextContent("ccnp/bgp");
    expect(documents).toHaveTextContent("Chapter 4 — BGP in depth");

    const relations = screen.getByTestId("memory-inspector-relations");
    expect(relations).toHaveTextContent("Route reflector basics");
    expect(relations).toHaveTextContent("semantic");

    const neighbors = screen.getByTestId("memory-inspector-neighbors");
    expect(neighbors).toHaveTextContent("BGP timers tuning");

    const refs = screen.getByTestId("memory-inspector-database-refs");
    expect(refs).toHaveTextContent("hindsight.memories");
    expect(refs).toHaveTextContent("8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70");

    expect(screen.getByTestId("memory-inspector-history")).toHaveTextContent("Retained");
  });

  it("falls back to the legacy Hindsight detail endpoint when the memory layer is unavailable", async () => {
    mockMemoryApi.detail.mockRejectedValue(new Error("memory_detail offline"));
    mockExploreApi.memoryGet.mockResolvedValue({
      id: "8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70",
      text: "Legacy hydrated text",
      context: "ccnp/bgp",
      date: "2026-11-21T14:00:00Z",
      factType: "world",
      documentId: "doc-est-1",
      entities: ["BGP"],
      tags: ["networking"],
      sourceMemoryIds: [],
      sourceMemories: [],
      history: [
        {
          id: "h1",
          text: "Initial capture",
          changedAt: "2026-11-20T10:00:00Z",
          createdAt: "2026-11-20T10:00:00Z",
          occurredAt: null,
          action: "created",
          raw: {},
        },
      ],
    });

    render(
      <MemoryGlobeInspector
        globe={GLOBE}
        connectedGlobes={[]}
        onSelectGlobe={vi.fn()}
        onBackToGalaxy={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockExploreApi.memoryGet).toHaveBeenCalledWith(
        "estudos",
        "8f14e45f-ea67-4b1a-a0f1-2b3c4d5e6f70",
      );
    });

    expect(await screen.findByText("Legacy hydrated text")).toBeInTheDocument();
    // The unified sections stay absent — nothing is invented when the
    // unified memory layer cannot answer.
    expect(screen.queryByTestId("memory-inspector-documents")).not.toBeInTheDocument();
    expect(screen.queryByTestId("memory-inspector-neighbors")).not.toBeInTheDocument();
  });
});
