import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";

import i18n from "../lib/i18n";
import { AgentsHubPage } from "./AgentsHubPage";

vi.mock("../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/ipc")>();
  return {
    ...actual,
    agentsApi: {
      overview: vi.fn(),
      setToolPolicy: vi.fn(),
      planPreview: vi.fn(),
      executeRun: vi.fn(),
      resumeRun: vi.fn(),
      cancelRun: vi.fn(),
      approveStep: vi.fn(),
      listEvents: vi.fn(),
      listCapabilities: vi.fn(),
      selectCapabilities: vi.fn(),
      listBots: vi.fn(),
      upsertBot: vi.fn(),
      deleteBot: vi.fn(),
      listSkills: vi.fn(),
      installSkill: vi.fn(),
      importLocalSkills: vi.fn(),
      toggleSkill: vi.fn(),
      deleteSkill: vi.fn(),
      listMcpPlugins: vi.fn(),
      upsertMcpPlugin: vi.fn(),
      testMcpPlugin: vi.fn(),
      deleteMcpPlugin: vi.fn(),
    },
  };
});

import { agentsApi, type AgentEventRecord, type AgentRunRecord } from "../lib/ipc";

const mockAgentsApi = vi.mocked(agentsApi);

const RUN: AgentRunRecord = {
  id: "run-1",
  sessionId: "s-1",
  agentRole: "orchestrator",
  goal: "Recall the BGP runbook and summarise it",
  status: "awaiting_approval",
  plan: [
    {
      step: 1,
      agentRole: "memory_agent",
      toolName: "memory.hindsight_recall",
      action: "agentsHub.plan.recall_memories",
      requiresApproval: true,
    },
    {
      step: 2,
      agentRole: "context_manager",
      toolName: "context.compress_session",
      action: "agentsHub.plan.assemble_context",
      requiresApproval: false,
    },
  ],
  resultSummary: "planned_steps:2:approval_required",
  createdAt: "2026-11-22T10:00:00.000Z",
};

const EVENTS: AgentEventRecord[] = [
  {
    id: "ev-1",
    runId: "run-1",
    sessionId: "s-1",
    agentRole: "orchestrator",
    eventType: "run_planned",
    detail: "planned_steps:2",
    createdAt: "2026-11-22T10:00:00.000Z",
  },
];

describe("AgentsHubPage run control", () => {
  beforeAll(async () => {
    await i18n.changeLanguage("en");
  });

  beforeEach(() => {
    vi.clearAllMocks();
    mockAgentsApi.overview.mockResolvedValue({
      agents: [],
      tools: [],
      runs: [RUN],
      pendingProposals: 0,
    });
    mockAgentsApi.listEvents.mockResolvedValue(EVENTS);
    mockAgentsApi.cancelRun.mockResolvedValue({
      runId: "run-1",
      status: "cancelled",
      goal: RUN.goal,
      completedSteps: 0,
      totalSteps: 2,
      finalResult: null,
      error: null,
      eventsCount: 1,
    });
    mockAgentsApi.approveStep.mockResolvedValue({
      runId: "run-1",
      status: "approved",
      goal: RUN.goal,
      completedSteps: 1,
      totalSteps: 2,
      finalResult: { approvedStep: 1, approved: true },
      error: null,
      eventsCount: 2,
    });
  });

  it("cancels a running agent run", async () => {
    render(<AgentsHubPage />);

    const runCard = await screen.findByTestId("agent-run-run-1");
    fireEvent.click(within(runCard).getByTestId("agent-cancel-run-run-1"));

    await waitFor(() => {
      expect(mockAgentsApi.cancelRun).toHaveBeenCalledWith("run-1");
    });
  });

  it("approves a single gated step of a run", async () => {
    render(<AgentsHubPage />);

    const runCard = await screen.findByTestId("agent-run-run-1");
    fireEvent.click(within(runCard).getByTestId("agent-step-approve-run-1-1"));

    await waitFor(() => {
      expect(mockAgentsApi.approveStep).toHaveBeenCalledWith("run-1", "1", true);
    });
  });

  it("shows the persisted agent event audit trail", async () => {
    render(<AgentsHubPage />);

    await waitFor(() => {
      expect(mockAgentsApi.listEvents).toHaveBeenCalled();
    });

    const list = await screen.findByTestId("agents-events-list");
    expect(within(list).getByTestId("agent-event-ev-1")).toHaveTextContent("run_planned");
    expect(within(list).getByTestId("agent-event-ev-1")).toHaveTextContent("planned_steps:2");
  });
});
