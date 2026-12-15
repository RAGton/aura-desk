import { describe, expect, it } from "vitest";
import type { HindsightRecallItem } from "../../lib/ipc";
import {
  buildGraphTopology,
  getFallbackMemoryId,
  getMemoryKey,
} from "./galaxyTopology";

describe("galaxyTopology determinism & deduplication", () => {
  it("produces deterministic fallback IDs independent of array order", () => {
    const itemA: HindsightRecallItem = {
      id: "",
      bank: "estudos",
      content: "Zero Trust architecture notes",
      source: "world",
    };
    const itemB: HindsightRecallItem = {
      id: "",
      bank: "engenharia",
      content: "Rust WAL connection pool",
      source: "experience",
    };

    const idA1 = getFallbackMemoryId(itemA);
    const idA2 = getFallbackMemoryId({ ...itemA });
    const idB = getFallbackMemoryId(itemB);

    expect(idA1).toMatch(/^mem-[a-z0-9]+$/);
    expect(idA1).toBe(idA2);
    expect(idA1).not.toBe(idB);

    const topoForward = buildGraphTopology([itemA, itemB], ["estudos", "engenharia"], [], false, false);
    const topoReversed = buildGraphTopology([itemB, itemA], ["estudos", "engenharia"], [], false, false);

    const memIdsForward = new Set(
      topoForward.nodes.filter((n) => n.kind === "memory").map((n) => n.id)
    );
    const memIdsReversed = new Set(
      topoReversed.nodes.filter((n) => n.kind === "memory").map((n) => n.id)
    );

    expect(memIdsForward).toEqual(memIdsReversed);
    expect(memIdsForward.has(idA1)).toBe(true);
    expect(memIdsForward.has(idB)).toBe(true);
  });

  it("uses identical deduplication keys across IDs and content fallbacks", () => {
    const withId: HindsightRecallItem = { id: "uuid-1", bank: "a", content: "hello", source: "world" };
    expect(getMemoryKey(withId)).toBe("id:uuid-1");

    const noId1: HindsightRecallItem = { id: "", bank: "a", content: "same text", source: "world" };
    const noId2: HindsightRecallItem = { id: "", bank: "a", content: "same text", source: "world" };
    const noIdDiffBank: HindsightRecallItem = { id: "", bank: "b", content: "same text", source: "world" };

    expect(getMemoryKey(noId1)).toBe(getMemoryKey(noId2));
    expect(getMemoryKey(noId1)).not.toBe(getMemoryKey(noIdDiffBank));
  });
});
