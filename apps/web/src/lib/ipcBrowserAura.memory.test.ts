import { describe, expect, it, vi } from "vitest";
import type {
  ChatSession,
  MemoryDetail,
  MemorySearchResult,
} from "./auraTypes";
import type { HermesChatReply } from "./ipc";
import {
  handleAuraBrowserIpc,
  type BrowserAuraDeps,
  type BrowserAuraStateSlice,
} from "./ipcBrowserAura";

interface TestDb extends BrowserAuraStateSlice {}

function makeDb(overrides: Partial<TestDb> = {}): TestDb {
  return {
    tasks: [
      {
        status: "todo",
        title: "Review firewall rules",
        id: "task-1",
        description: "Check the Fortigate rules",
        tags: ["security"],
        created_at: "2026-11-22T09:00:00.000Z",
      },
    ],
    reminders: [{ status: "pending", title: "Standup" }],
    alerts: [{ resolution: null, title: "Pending alert" }],
    proposals: [],
    settings: {
      "ai.provider": "openai",
      "ai.model": "gpt-4o-mini",
      "hindsight.default_bank": "aura-main",
    },
    chatSessions: [],
    chatMessages: [
      {
        id: "msg-1",
        sessionId: "default",
        role: "user",
        content: "Remember the Fortigate tunnel settings",
        createdAt: "2026-11-22T10:00:00.000Z",
      },
    ],
    contextEvents: [],
    agentToolPolicies: {},
    agentRuns: [],
    agentEvents: [],
    ...overrides,
  };
}

function makeHarness(initialDb?: Partial<TestDb>) {
  const db = makeDb(initialDb);
  let seq = 0;
  const saveBrowserDb = vi.fn();
  const runBrowserHermesPrompt = vi.fn(
    (_targetDb: TestDb, _prompt: string, _nowIso: string): HermesChatReply => ({
      requestId: `req-${++seq}`,
      mode: "local",
      replyText: "ok",
      proposal: null,
      streaming: false,
    }),
  );

  const call = async (
    cmd: string,
    args: Record<string, unknown> = {},
    nowIso = "2026-11-22T12:00:00.000Z",
  ) => {
    const deps: BrowserAuraDeps<TestDb> = {
      db,
      args,
      nowIso,
      genId: () => `id-${++seq}`,
      saveBrowserDb,
      runBrowserHermesPrompt,
    };
    return handleAuraBrowserIpc(cmd, deps);
  };

  return { db, saveBrowserDb, call };
}

describe("ipcBrowserAura — unified memory, context package and agent control", () => {
  describe("memory_search", () => {
    it("searches the local store and reports the offline backends honestly", async () => {
      const { call } = makeHarness();

      const res = (await call("memory_search", {
        request: {
          query: "Fortigate",
          scopes: ["local"],
          modes: ["text"],
          limit: 10,
        },
      })) as { handled: true; result: MemorySearchResult };

      expect(res.handled).toBe(true);
      expect(res.result.hits.length).toBeGreaterThan(0);
      expect(res.result.hits.every((hit) => hit.source === "local")).toBe(true);
      expect(res.result.modesApplied).toEqual(["text"]);
      expect(res.result.bySource.local).toBe(res.result.hits.length);
      // Only the requested scope was consulted.
      expect(res.result.offlineSources).toEqual([]);
    });

    it("reports the unreachable backends as offline instead of faking their rows", async () => {
      const { call } = makeHarness();

      const res = (await call("memory_search", {
        request: { query: "Fortigate", limit: 10 },
      })) as { handled: true; result: MemorySearchResult };

      expect(res.result.offlineSources).toEqual(["hindsight", "lightrag"]);
      expect(res.result.hits.every((hit) => hit.source === "local")).toBe(true);
      expect(res.result.diagnostic).toContain("lightrag_offline");
    });

    it("matches the local store by entity and by category, not only by text", async () => {
      const { call } = makeHarness();

      const byCategory = (await call("memory_search", {
        request: { query: "task", scopes: ["local"], modes: ["category"], limit: 10 },
      })) as { handled: true; result: MemorySearchResult };

      expect(byCategory.result.hits.length).toBeGreaterThan(0);
      expect(byCategory.result.hits[0].matchKind).toBe("category");
      expect(byCategory.result.hits[0].id).toBe("task-1");

      const byId = (await call("memory_search", {
        request: { query: "msg-1", scopes: ["local"], modes: ["id"], limit: 10 },
      })) as { handled: true; result: MemorySearchResult };

      expect(byId.result.hits).toHaveLength(1);
      expect(byId.result.hits[0].id).toBe("msg-1");
      expect(byId.result.hits[0].matchKind).toBe("id");
    });
  });

  describe("memory_detail & memory_neighbors", () => {
    it("details a local memory with its database reference and session neighbours", async () => {
      const { call } = makeHarness({
        chatMessages: [
          {
            id: "msg-1",
            sessionId: "default",
            role: "user",
            content: "First turn",
            createdAt: "2026-11-22T10:00:00.000Z",
          },
          {
            id: "msg-2",
            sessionId: "default",
            role: "assistant",
            content: "Second turn",
            createdAt: "2026-11-22T10:01:00.000Z",
          },
        ],
      });

      const res = (await call("memory_detail", {
        source: "local",
        bank: "local",
        memoryId: "msg-1",
      })) as { handled: true; result: MemoryDetail };

      expect(res.handled).toBe(true);
      expect(res.result.source).toBe("local");
      expect(res.result.content).toBe("First turn");
      expect(res.result.databaseRefs).toEqual([
        { table: "chat_messages", id: "msg-1", bank: "local" },
      ]);
      expect(res.result.neighbors.map((n) => n.id)).toEqual(["msg-2"]);

      const neighbors = (await call("memory_neighbors", {
        source: "local",
        bank: "local",
        memoryId: "msg-1",
      })) as { handled: true; result: Array<{ id: string }> };

      expect(neighbors.result.map((n) => n.id)).toEqual(["msg-2"]);
    });

    it("fails loudly for a memory that does not exist", async () => {
      const { call } = makeHarness();
      await expect(
        call("memory_detail", { source: "local", bank: "local", memoryId: "nope" }),
      ).rejects.toThrow(/memory_not_found/);
    });
  });

  describe("context_engine_build", () => {
    it("assembles the context package with layers, tokens and retrieved memories", async () => {
      const { call } = makeHarness();

      const res = (await call("context_engine_build", { sessionId: "default" })) as {
        handled: true;
        result: {
          layers: Array<{ kind: string; tokenCount: number }>;
          totalTokens: number;
          tokenBudget: number;
          usagePct: number;
          compressedNow: boolean;
          retrievedMemories: string[];
          recentMessages: Array<{ id: string }>;
        };
      };

      expect(res.handled).toBe(true);
      expect(res.result.layers.map((l) => l.kind)).toEqual([
        "system",
        "user",
        "session",
        "recent",
        "retrieved",
        "working",
        "tool",
      ]);
      expect(res.result.totalTokens).toBeGreaterThan(0);
      expect(res.result.tokenBudget).toBe(8192);
      expect(res.result.usagePct).toBeGreaterThanOrEqual(0);
      expect(res.result.compressedNow).toBe(false);
      expect(res.result.recentMessages.map((m) => m.id)).toEqual(["msg-1"]);
      expect(res.result.retrievedMemories).toEqual([]);
    });
  });

  describe("chat session update & chat append", () => {
    it("updates the session fields and appends a persisted turn", async () => {
      const { db, call } = makeHarness();

      const updated = (await call("chat_sessions_update", {
        sessionId: "default",
        title: "Renamed Session",
        tokenBudget: 4096,
        model: "gpt-4.1",
      })) as { handled: true; result: ChatSession };

      expect(updated.result.title).toBe("Renamed Session");
      expect(updated.result.tokenBudget).toBe(4096);
      expect(updated.result.model).toBe("gpt-4.1");

      const appended = (await call("chat_append", {
        sessionId: "default",
        role: "assistant",
        content: "Answered the question",
      })) as { handled: true; result: { id: string; content: string; role: string } };

      expect(appended.result.content).toBe("Answered the question");
      expect(appended.result.role).toBe("assistant");
      expect(db.chatMessages!.some((m) => m.id === appended.result.id)).toBe(true);
      expect(db.chatSessions!.find((s) => s.id === "default")!.messageCount).toBe(2);
    });
  });

  describe("agent run control", () => {
    it("cancels a run, approves a gated step and lists the persisted events", async () => {
      const { db, call } = makeHarness({
        agentRuns: [
          {
            id: "run-1",
            sessionId: "default",
            agentRole: "orchestrator",
            goal: "Summarise the runbook",
            status: "awaiting_approval",
            plan: [
              {
                step: 1,
                agentRole: "memory_agent",
                toolName: "memory.hindsight_recall",
                action: "agentsHub.plan.recall_memories",
                requiresApproval: true,
              },
            ],
            resultSummary: "planned_steps:1:approval_required",
            createdAt: "2026-11-22T10:00:00.000Z",
          },
        ],
      });

      const approved = (await call("agents_step_approve", {
        runId: "run-1",
        stepId: "1",
        approve: true,
      })) as { handled: true; result: { status: string; completedSteps: number } };

      expect(approved.result.status).toBe("approved");
      expect(approved.result.completedSteps).toBe(1);
      expect(db.agentRuns![0].plan[0].requiresApproval).toBe(false);

      const cancelled = (await call("agents_run_cancel", { runId: "run-1" })) as {
        handled: true;
        result: { status: string };
      };
      expect(cancelled.result.status).toBe("cancelled");
      expect(db.agentRuns![0].status).toBe("cancelled");

      const events = (await call("agents_events_list", { runId: "run-1" })) as {
        handled: true;
        result: Array<{ eventType: string }>;
      };
      expect(events.result.map((e) => e.eventType)).toEqual([
        "run_cancelled",
        "step_approved",
      ]);
    });

    it("refuses to touch an unknown run", async () => {
      const { call } = makeHarness();
      await expect(call("agents_run_cancel", { runId: "missing" })).rejects.toThrow(
        /agent_run not found/,
      );
    });
  });
});
