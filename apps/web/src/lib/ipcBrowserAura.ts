import type {
  AgentBotRecord,
  AgentDescriptor,
  AgentEventRecord,
  AgentExecutionSummary,
  AgentPlanStep,
  AgentRunRecord,
  AgentSkillRecord,
  AgentsOverview,
  AgentToolEntry,
  ChatMessage,
  ChatSession,
  ContextEventRecord,
  ContextInspection,
  ContextLayerSnapshot,
  ContextPackage,
  HindsightBankStats,
  HindsightBankSummary,
  HindsightDirective,
  HindsightDocumentDetail,
  HindsightDocumentItem,
  HindsightDocumentPage,
  HindsightEntityDetail,
  HindsightEntityItem,
  HindsightEntityPage,
  HindsightGalaxyGlobe,
  HindsightGalaxyLink,
  HindsightGalaxySnapshot,
  HindsightGlobalSearchHit,
  HindsightGraphEdge,
  HindsightGraphNode,
  HindsightGraphPayload,
  HindsightMemoryDetail,
  HindsightMemoryHistoryEntry,
  HindsightMemoryItem,
  HindsightMemoryPage,
  HindsightMentalModel,
  HindsightMentalModelPage,
  HindsightOperation,
  HindsightTag,
  InstallSkillInput,
  KnowledgeDocumentDetail,
  KnowledgeDocumentEntry,
  KnowledgeDocumentsResult,
  KnowledgeEntityEntry,
  KnowledgeExplorerOverview,
  KnowledgeGraphPayload,
  KnowledgeRelationEntry,
  KnowledgeSearchResult,
  McpPluginRecord,
  MemoryDatabaseRef,
  MemoryDetail,
  MemoryDocument,
  MemoryNeighbor,
  MemorySearchHit,
  MemorySearchRequest,
  MemorySearchResult,
  NormalizedPluginEvent,
  PrivatePluginAuditEntry,
  PrivatePluginManifest,
  PrivatePluginRecord,
  UpsertBotInput,
  UpsertMcpPluginInput,
} from "./auraTypes";
import type {
  HermesChatReply,
  HindsightRecallItem,
  HindsightStatus,
  PersistedChatMessage,
  ProviderCandidate,
  ProviderInput,
  ProviderProbeResult,
  ProviderRecord,
  ProposalItem,
  RaglightStatus,
} from "./ipc";

export interface BrowserAuraStateSlice {
  tasks: Array<{
    status: string;
    title: string;
    id?: string;
    description?: string | null;
    tags?: string[] | null;
    created_at?: string;
    updated_at?: string;
  }>;
  reminders: Array<{ status: string; title: string }>;
  alerts: Array<{ resolution?: string | null; title: string }>;
  proposals?: ProposalItem[];
  settings: Record<string, unknown>;
  projects?: Array<{ id: string; name: string; status?: string }>;
  chatSessions?: ChatSession[];
  chatMessages?: PersistedChatMessage[];
  contextEvents?: ContextEventRecord[];
  agentToolPolicies?: Record<string, { permission: string; enabled: boolean }>;
  agentRuns?: AgentRunRecord[];
  agentEvents?: AgentEventRecord[];
  agentBots?: AgentBotRecord[];
  agentSkills?: AgentSkillRecord[];
  mcpPlugins?: McpPluginRecord[];
  privatePlugins?: PrivatePluginRecord[];
  privatePluginAudits?: PrivatePluginAuditEntry[];
  privatePluginEvents?: NormalizedPluginEvent[];
  aiProviders?: ProviderRecord[];
}

export interface BrowserAuraDeps<TDb extends BrowserAuraStateSlice> {
  db: TDb;
  args: Record<string, unknown>;
  nowIso: string;
  genId: () => string;
  saveBrowserDb: (db: TDb) => void;
  runBrowserHermesPrompt: (db: TDb, prompt: string, nowIso: string) => HermesChatReply;
}

const DEFAULT_SESSION_ID = "default";
const DEFAULT_TOKEN_BUDGET = 8192;
const RECENT_TAIL_KEEP = 6;
const COMPRESS_USAGE_RATIO = 0.72;
const APPROACHING_USAGE_RATIO = 0.55;

function allowLiveProxyFetch(): boolean {
  const meta = import.meta as ImportMeta & { env?: { MODE?: string; VITEST?: unknown } };
  const mode = meta.env?.MODE;
  const isVitest = mode === "test" || Boolean(meta.env?.VITEST);
  return typeof window !== "undefined" && !isVitest && typeof fetch === "function";
}

function asStr(v: unknown): string | null {
  return typeof v === "string" && v.trim().length > 0 ? v.trim() : null;
}

function asNum(v: unknown, fallback = 0): number {
  return typeof v === "number" && Number.isFinite(v) ? v : fallback;
}

function looseStrings(v: unknown): string[] {
  if (Array.isArray(v)) {
    return v
      .map((item) => (typeof item === "string" ? item.trim() : ""))
      .filter(Boolean);
  }
  if (typeof v === "string") {
    return v
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
  }
  return [];
}

async function fetchJsonWithTimeout(url: string, timeoutMs = 3500): Promise<unknown> {
  const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;
  try {
    const resp = await fetch(url, {
      method: "GET",
      headers: { Accept: "application/json" },
      signal: controller?.signal,
    });
    if (!resp.ok) {
      throw new Error(`HTTP ${resp.status}`);
    }
    return await resp.json();
  } finally {
    if (timer) clearTimeout(timer);
  }
}

async function fetchHindsight(
  path: string,
  query?: Record<string, string | number | string[] | undefined>
) {
  const params = new URLSearchParams();
  if (query) {
    for (const [k, v] of Object.entries(query)) {
      if (v === undefined || v === null) continue;
      // An array is sent as a repeated parameter, the way FastAPI reads it.
      if (Array.isArray(v)) {
        for (const item of v) {
          if (String(item).trim() !== "") params.append(k, String(item));
        }
        continue;
      }
      if (String(v).trim() !== "") params.set(k, String(v));
    }
  }
  const qs = params.toString();
  return fetchJsonWithTimeout(`/__hindsight${path}${qs ? `?${qs}` : ""}`, 6000);
}

async function fetchHindsightWrite(
  method: "POST" | "PUT" | "PATCH" | "DELETE",
  path: string,
  body?: unknown,
  timeoutMs = 8000
): Promise<unknown> {
  const controller = typeof AbortController !== "undefined" ? new AbortController() : null;
  const timer = controller ? setTimeout(() => controller.abort(), timeoutMs) : null;
  try {
    const resp = await fetch(`/__hindsight${path}`, {
      method,
      headers: {
        Accept: "application/json",
        ...(body !== undefined ? { "Content-Type": "application/json" } : {}),
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
      signal: controller?.signal,
    });
    if (!resp.ok) {
      throw new Error(`HTTP ${resp.status}`);
    }
    const text = await resp.text();
    return text.trim() ? JSON.parse(text) : {};
  } finally {
    if (timer) clearTimeout(timer);
  }
}

function normalizeMemoryItem(raw: Record<string, unknown>): HindsightMemoryItem {
  return {
    id: String(raw.id ?? ""),
    text: String(raw.text ?? raw.content ?? ""),
    context: asStr(raw.context),
    date: asStr(raw.date),
    factType: asStr(raw.fact_type ?? raw.type),
    documentId: asStr(raw.document_id),
    mentionedAt: asStr(raw.mentioned_at),
    occurredStart: asStr(raw.occurred_start),
    occurredEnd: asStr(raw.occurred_end),
    entities: looseStrings(raw.entities),
    tags: looseStrings(raw.tags),
    chunkId: asStr(raw.chunk_id),
    proofCount: asNum(raw.proof_count, 0),
    state: asStr(raw.state),
  };
}

function normalizeBankStats(raw: Record<string, unknown>, bankId: string): HindsightBankStats {
  const nodesMap =
    raw.nodes_by_fact_type && typeof raw.nodes_by_fact_type === "object"
      ? (raw.nodes_by_fact_type as Record<string, number>)
      : {};
  const linksMap =
    raw.links_by_link_type && typeof raw.links_by_link_type === "object"
      ? (raw.links_by_link_type as Record<string, number>)
      : {};
  return {
    bankId: asStr(raw.bank_id) ?? bankId,
    totalNodes: asNum(raw.total_nodes, 0),
    totalLinks: asNum(raw.total_links, 0),
    totalDocuments: asNum(raw.total_documents, 0),
    nodesByFactType: nodesMap,
    linksByLinkType: linksMap,
    pendingOperations: asNum(raw.pending_operations, 0),
    failedOperations: asNum(raw.failed_operations, 0),
    pendingConsolidation: asNum(raw.pending_consolidation, 0),
    failedConsolidation: asNum(raw.failed_consolidation, 0),
    lastConsolidatedAt: asStr(raw.last_consolidated_at),
    lastMemoryWriteAt: asStr(raw.last_memory_write_at),
  };
}

async function proxyHindsightBanksList(): Promise<HindsightBankSummary[]> {
  const data = (await fetchHindsight("/v1/default/banks")) as {
    banks?: Array<{ bank_id?: string; id?: string; name?: string }>;
  };
  const list = Array.isArray(data?.banks) ? data.banks : [];
  const enriched = await Promise.all(
    list.map(async (b) => {
      const id = String(b.bank_id ?? b.id ?? b.name ?? "").trim();
      if (!id) return null;
      const name = String(b.name ?? id);
      try {
        const statsRaw = (await fetchHindsight(
          `/v1/default/banks/${encodeURIComponent(id)}/stats`
        )) as Record<string, unknown>;
        return {
          id,
          name,
          totalNodes: asNum(statsRaw.total_nodes, 0),
          totalLinks: asNum(statsRaw.total_links, 0),
          totalDocuments: asNum(statsRaw.total_documents, 0),
        } satisfies HindsightBankSummary;
      } catch {
        return {
          id,
          name,
          totalNodes: 0,
          totalLinks: 0,
          totalDocuments: 0,
        } satisfies HindsightBankSummary;
      }
    })
  );
  return enriched.filter((x): x is HindsightBankSummary => x !== null);
}

async function proxyHindsightGraph(
  bank: string,
  limit = 100,
  query?: string | null,
  factType?: string | null
): Promise<HindsightGraphPayload> {
  const cleanType = factType && factType !== "all" ? factType : undefined;
  const raw = (await fetchHindsight(`/v1/default/banks/${encodeURIComponent(bank)}/graph`, {
    limit: Math.min(200, Math.max(1, limit)),
    q: query ?? undefined,
    type: cleanType,
  })) as Record<string, unknown>;
  const rawNodes = Array.isArray(raw?.nodes) ? raw.nodes : [];
  const rawEdges = Array.isArray(raw?.edges) ? raw.edges : [];

  const nodes: HindsightGraphNode[] = rawNodes
    .map((entry) => (entry && typeof entry === "object" ? (entry as { data?: Record<string, unknown> }).data ?? (entry as Record<string, unknown>) : null))
    .filter((d): d is Record<string, unknown> => d !== null)
    .map((d) => ({
      id: String(d.id ?? ""),
      label: String(d.label ?? d.text ?? ""),
      text: String(d.text ?? d.label ?? ""),
      date: asStr(d.date),
      context: asStr(d.context),
      entities: looseStrings(d.entities),
      color: asStr(d.color),
    }));

  const edges: HindsightGraphEdge[] = rawEdges
    .map((entry) => (entry && typeof entry === "object" ? (entry as { data?: Record<string, unknown> }).data ?? (entry as Record<string, unknown>) : null))
    .filter((d): d is Record<string, unknown> => d !== null)
    .map((d) => ({
      id: String(d.id ?? `${d.source ?? ""}-${d.target ?? ""}`),
      source: String(d.source ?? ""),
      target: String(d.target ?? ""),
      linkType: asStr(d.linkType ?? d.link_type),
      weight: typeof d.weight === "number" ? d.weight : null,
      entityName: asStr(d.entityName ?? d.entity_name),
      color: asStr(d.color),
      lineStyle: asStr(d.lineStyle ?? d.line_style),
    }));

  return {
    nodes,
    edges,
    totalUnits: asNum(raw?.total_units, nodes.length),
  };
}

function resolveCanonicalDefaultProviderAndModel(db: BrowserAuraStateSlice): {
  provider: string;
  model: string;
} {
  const registered = db.aiProviders ?? [];
  if (registered.length > 0) {
    const activeId = String(db.settings["ai.active_provider_id"] ?? "").trim();
    const enabled = registered.filter((p) => p.enabled);
    const chosen =
      (activeId ? enabled.find((p) => p.id === activeId) : undefined) ??
      [...enabled].sort((a, b) => a.priority - b.priority)[0] ??
      registered[0];
    const model =
      (chosen.defaultModel ?? "").trim() ||
      chosen.models.find((m) => m.trim().length > 0)?.trim() ||
      chosen.kind;
    return { provider: chosen.kind, model };
  }
  const activeProvider = String(db.settings["ai.provider"] ?? "offline");
  const model = String(db.settings["ai.model"] ?? "") || activeProvider;
  return { provider: activeProvider, model };
}

function defaultChatSession(nowIso: string, db: BrowserAuraStateSlice): ChatSession {
  const { provider: activeProvider, model } = resolveCanonicalDefaultProviderAndModel(db);
  return {
    id: DEFAULT_SESSION_ID,
    title: "sessions.defaultTitle",
    status: "active",
    semanticSummary: "",
    contextState: "healthy",
    compressionState: "none",
    compressionCount: 0,
    estimatedTokens: 0,
    tokenBudget: DEFAULT_TOKEN_BUDGET,
    model,
    provider: activeProvider,
    associatedMemories: [],
    toolsUsed: [],
    messageCount: 0,
    lastMessagePreview: null,
    scopeKind: "global",
    projectId: null,
    botId: null,
    allowGlobalRead: false,
    createdAt: nowIso,
    updatedAt: nowIso,
    lastActivityAt: nowIso,
  };
}

function normalizeLegacySession(sess: ChatSession): ChatSession {
  const scopeKind = sess.scopeKind ?? "global";
  return {
    ...sess,
    scopeKind,
    projectId: sess.projectId ?? null,
    botId: sess.botId ?? null,
    allowGlobalRead: Boolean(sess.allowGlobalRead),
  };
}

function ensureSessions(db: BrowserAuraStateSlice, nowIso: string): ChatSession[] {
  if (!Array.isArray(db.chatSessions)) db.chatSessions = [];
  if (!db.chatSessions.some((s) => s.id === DEFAULT_SESSION_ID)) {
    db.chatSessions.unshift(defaultChatSession(nowIso, db));
  }
  return db.chatSessions;
}

function estimateTokens(text: string): number {
  const chars = text.trim().length;
  return chars === 0 ? 0 : Math.max(1, Math.ceil(chars / 4));
}

function compactPreview(text: string, maxChars = 140): string {
  const flat = text.replace(/\s+/g, " ").trim();
  if (flat.length <= maxChars) return flat;
  return `${flat.slice(0, Math.max(1, maxChars - 3))}...`;
}

function buildContextLayers(
  db: BrowserAuraStateSlice,
  session: ChatSession,
  messages: PersistedChatMessage[]
): { layers: ContextLayerSnapshot[]; totalTokens: number } {
  const systemText = "aura_persona_policy";
  const systemTokens = estimateTokens(systemText);
  const userFactsText = `tasks:${db.tasks.length};reminders:${db.reminders.length}`;
  const userTokens = estimateTokens(userFactsText);
  const summaryTokens = estimateTokens(session.semanticSummary);
  const recent = messages.slice(-RECENT_TAIL_KEEP);
  const recentTokens = recent.reduce((acc, m) => acc + estimateTokens(m.content), 0);
  const retrievedTokens = session.associatedMemories.length * 16;
  const pendingAlerts = db.alerts.filter((a) => !a.resolution).length;
  const workingText = `pending_tasks=${db.tasks.filter((t) => t.status !== "done").length}; pending_alerts=${pendingAlerts}`;
  const workingTokens = estimateTokens(workingText);
  const toolTokens = session.toolsUsed.length * 12;

  const layers: ContextLayerSnapshot[] = [
    {
      kind: "system",
      label: "system",
      tokenCount: systemTokens,
      itemCount: 1,
      preview: systemText,
    },
    {
      kind: "user",
      label: "user",
      tokenCount: userTokens,
      itemCount: db.tasks.length + db.reminders.length,
      preview: userFactsText,
    },
    {
      kind: "session",
      label: "session",
      tokenCount: summaryTokens,
      itemCount: session.semanticSummary.trim() ? 1 : 0,
      preview: compactPreview(session.semanticSummary || "—"),
    },
    {
      kind: "recent",
      label: "recent",
      tokenCount: recentTokens,
      itemCount: recent.length,
      preview: compactPreview(recent.map((m) => `[${m.role}] ${m.content}`).join(" | ") || "—"),
    },
    {
      kind: "retrieved",
      label: "retrieved",
      tokenCount: retrievedTokens,
      itemCount: session.associatedMemories.length,
      preview: session.associatedMemories.slice(0, 4).join(", ") || "—",
    },
    {
      kind: "working",
      label: "working",
      tokenCount: workingTokens,
      itemCount: 2,
      preview: workingText,
    },
    {
      kind: "tool",
      label: "tool",
      tokenCount: toolTokens,
      itemCount: session.toolsUsed.length,
      preview: session.toolsUsed.slice(0, 4).join(", ") || "—",
    },
  ];

  const totalTokens = layers.reduce((acc, l) => acc + l.tokenCount, 0);
  return { layers, totalTokens };
}

function defaultAgentDescriptors(): AgentDescriptor[] {
  return [
    {
      role: "orchestrator",
      name: "agentsHub.roles.orchestrator.name",
      responsibility: "agentsHub.roles.orchestrator.responsibility",
      status: "ready",
      capabilities: ["intent_routing", "multi_step_planning", "safety_gating"],
      safetyBoundary: "agentsHub.roles.orchestrator.safety",
    },
    {
      role: "memory_agent",
      name: "agentsHub.roles.memory_agent.name",
      responsibility: "agentsHub.roles.memory_agent.responsibility",
      status: "ready",
      capabilities: ["hindsight_recall", "hindsight_retain", "graph_traversal"],
      safetyBoundary: "agentsHub.roles.memory_agent.safety",
    },
    {
      role: "research_agent",
      name: "agentsHub.roles.research_agent.name",
      responsibility: "agentsHub.roles.research_agent.responsibility",
      status: "ready",
      capabilities: ["document_retrieval", "entity_graph_query", "evidence_synthesis"],
      safetyBoundary: "agentsHub.roles.research_agent.safety",
    },
    {
      role: "browser_agent",
      name: "agentsHub.roles.browser_agent.name",
      responsibility: "agentsHub.roles.browser_agent.responsibility",
      status: "guarded",
      capabilities: ["browser.navigate", "browser.extract_page"],
      safetyBoundary: "agentsHub.roles.browser_agent.safety",
    },
    {
      role: "computer_agent",
      name: "agentsHub.roles.computer_agent.name",
      responsibility: "agentsHub.roles.computer_agent.responsibility",
      status: "guarded",
      capabilities: ["computer.focus_window", "computer.capture_screen"],
      safetyBoundary: "agentsHub.roles.computer_agent.safety",
    },
    {
      role: "system_agent",
      name: "agentsHub.roles.system_agent.name",
      responsibility: "agentsHub.roles.system_agent.responsibility",
      status: "guarded",
      capabilities: ["system.read_workspace_file", "system.run_shell_command"],
      safetyBoundary: "agentsHub.roles.system_agent.safety",
    },
    {
      role: "context_manager",
      name: "agentsHub.roles.context_manager.name",
      responsibility: "agentsHub.roles.context_manager.responsibility",
      status: "ready",
      capabilities: ["context_compression", "token_monitoring"],
      safetyBoundary: "agentsHub.roles.context_manager.safety",
    },
    {
      role: "tool_registry",
      name: "agentsHub.roles.tool_registry.name",
      responsibility: "agentsHub.roles.tool_registry.responsibility",
      status: "ready",
      capabilities: ["policy_enforcement", "schema_validation"],
      safetyBoundary: "agentsHub.roles.tool_registry.safety",
    },
  ];
}

function builtinToolsCatalog(db: BrowserAuraStateSlice): AgentToolEntry[] {
  const base: AgentToolEntry[] = [
    {
      toolName: "memory.hindsight_recall",
      agentRole: "memory_agent",
      description: "agentsHub.tools.hindsight_recall",
      permission: "allow",
      riskLevel: "read",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "memory.hindsight_retain",
      agentRole: "memory_agent",
      description: "agentsHub.tools.hindsight_retain",
      permission: "require_approval",
      riskLevel: "write",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "research.knowledge_query",
      agentRole: "research_agent",
      description: "agentsHub.tools.knowledge_query",
      permission: "allow",
      riskLevel: "read",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "context.compress_session",
      agentRole: "context_manager",
      description: "agentsHub.tools.compress_session",
      permission: "allow",
      riskLevel: "write",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "propose_create_task",
      agentRole: "orchestrator",
      description: "agentsHub.tools.propose_create_task",
      permission: "require_approval",
      riskLevel: "write",
      enabled: true,
      source: "auradesk_mcp",
    },
    {
      toolName: "propose_create_reminder",
      agentRole: "orchestrator",
      description: "agentsHub.tools.propose_create_reminder",
      permission: "require_approval",
      riskLevel: "write",
      enabled: true,
      source: "auradesk_mcp",
    },
    {
      toolName: "browser.navigate",
      agentRole: "browser_agent",
      description: "agentsHub.tools.browser_navigate",
      permission: "require_approval",
      riskLevel: "privileged",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "browser.extract_page",
      agentRole: "browser_agent",
      description: "agentsHub.tools.browser_extract",
      permission: "require_approval",
      riskLevel: "privileged",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "computer.focus_window",
      agentRole: "computer_agent",
      description: "agentsHub.tools.computer_focus",
      permission: "require_approval",
      riskLevel: "privileged",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "computer.capture_screen",
      agentRole: "computer_agent",
      description: "agentsHub.tools.computer_capture",
      permission: "require_approval",
      riskLevel: "privileged",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "system.read_workspace_file",
      agentRole: "system_agent",
      description: "agentsHub.tools.system_read_file",
      permission: "allow",
      riskLevel: "read",
      enabled: true,
      source: "agent_runtime",
    },
    {
      toolName: "system.run_shell_command",
      agentRole: "system_agent",
      description: "agentsHub.tools.system_shell",
      permission: "require_approval",
      riskLevel: "destructive",
      enabled: true,
      source: "agent_runtime",
    },
  ];

  const plugins = ensureMcpPlugins(db, "2026-11-22T00:00:00Z");
  const known = new Set(base.map((t) => t.toolName));
  for (const plugin of plugins) {
    for (const toolName of plugin.discoveredTools) {
      if (!known.has(toolName)) {
        known.add(toolName);
        base.push({
          toolName,
          agentRole: "tool_registry",
          description: `MCP tool (${plugin.name})`,
          permission: "require_approval",
          riskLevel: "write",
          enabled: plugin.enabled,
          source: `mcp:${plugin.slug}`,
        });
      }
    }
  }

  const overrides = db.agentToolPolicies ?? {};
  return base.map((tool) => {
    const ov = overrides[tool.toolName];
    return ov ? { ...tool, permission: ov.permission, enabled: ov.enabled } : tool;
  });
}

function slugifyName(raw: string): string {
  const s = raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return s || "item";
}

function ensureAgentSkills(db: BrowserAuraStateSlice, nowIso: string): AgentSkillRecord[] {
  if (!Array.isArray(db.agentSkills)) {
    db.agentSkills = [
      {
        id: "skill-hindsight-curator",
        slug: "hindsight-memory-curator",
        name: "agentsHub.seeds.skill_hindsight_name",
        description: "agentsHub.seeds.skill_hindsight_desc",
        version: "1.2.0",
        sourceKind: "builtin",
        sourceUri: "builtin://skills/hindsight-memory-curator",
        installPath: "~/.auradesk/skills/hindsight-memory-curator/SKILL.md",
        skillMarkdown:
          "# Hindsight_Memory_Curator\n\nUse `memory.hindsight_recall` before answering and retain validated facts with topic_keys.",
        enabled: true,
        installedAt: nowIso,
        updatedAt: nowIso,
      },
      {
        id: "skill-nixos-flake-ops",
        slug: "nixos-flake-ops",
        name: "agentsHub.seeds.skill_nixos_name",
        description: "agentsHub.seeds.skill_nixos_desc",
        version: "1.0.0",
        sourceKind: "catalog",
        sourceUri: "https://github.com/ragton/aura-skills/tree/main/nixos-flake-ops",
        installPath: "~/.auradesk/skills/nixos-flake-ops/SKILL.md",
        skillMarkdown:
          "# NixOS_Flakes_Operations\n\nValidate `flake.nix`, `PKG_CONFIG_PATH`, and `nix_develop` builds.",
        enabled: true,
        installedAt: nowIso,
        updatedAt: nowIso,
      },
    ];
  }
  return db.agentSkills;
}

function ensureAgentBots(db: BrowserAuraStateSlice, nowIso: string): AgentBotRecord[] {
  ensureAgentSkills(db, nowIso);
  if (!Array.isArray(db.agentBots)) {
    db.agentBots = [
      {
        id: "bot-aura-professora",
        slug: "aura-professora",
        name: "agentsHub.seeds.bot_study_name",
        roleKind: "study_coach",
        icon: "brain",
        description: "agentsHub.seeds.bot_study_desc",
        systemPrompt: "agentsHub.seeds.bot_study_prompt",
        preferredProvider: "auto",
        preferredModel: "gemini-2.5-pro",
        hindsightBank: "estudos",
        skillIds: ["skill-hindsight-curator"],
        enabled: true,
        pinnedInChat: true,
        createdAt: nowIso,
        updatedAt: nowIso,
      },
      {
        id: "bot-rust-architect",
        slug: "rust-clean-architect",
        name: "agentsHub.seeds.bot_rust_name",
        roleKind: "code_reviewer",
        icon: "cpu",
        description: "agentsHub.seeds.bot_rust_desc",
        systemPrompt: "agentsHub.seeds.bot_rust_prompt",
        preferredProvider: "auto",
        preferredModel: "gpt-4.1",
        hindsightBank: "engenharia",
        skillIds: ["skill-hindsight-curator", "skill-nixos-flake-ops"],
        enabled: true,
        pinnedInChat: true,
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    ];
  }
  return db.agentBots;
}

function ensureMcpPlugins(db: BrowserAuraStateSlice, nowIso: string): McpPluginRecord[] {
  if (!Array.isArray(db.mcpPlugins)) {
    db.mcpPlugins = [
      {
        id: "mcp-auradesk-builtin",
        slug: "auradesk-core-mcp",
        name: "agentsHub.seeds.mcp_core_name",
        transport: "stdio",
        commandOrUrl: "auradesk-mcp",
        args: ["--stdio"],
        envVars: [],
        enabled: true,
        lastHealthStatus: "healthy",
        lastHealthCheckedAt: nowIso,
        discoveredTools: ["propose_create_task", "propose_create_reminder"],
        createdAt: nowIso,
        updatedAt: nowIso,
      },
      {
        id: "mcp-hindsight-local",
        slug: "hindsight-memory-mcp",
        name: "agentsHub.seeds.mcp_hindsight_name",
        transport: "http_sse",
        commandOrUrl: "http://127.0.0.1:8919/mcp",
        args: [],
        envVars: [],
        enabled: true,
        lastHealthStatus: "healthy",
        lastHealthCheckedAt: nowIso,
        discoveredTools: ["memory.hindsight_recall", "memory.hindsight_retain"],
        createdAt: nowIso,
        updatedAt: nowIso,
      },
    ];
  }
  return db.mcpPlugins;
}

async function detectBrowserKnowledgeEndpoint(): Promise<{
  serviceKind: string;
  online: boolean;
  prefix: string;
  diagnosticMessage: string | null;
}> {
  if (!allowLiveProxyFetch()) {
    return {
      serviceKind: "offline",
      online: false,
      prefix: "",
      diagnosticMessage: "lightrag_offline: live HTTP disabled in test runtime",
    };
  }
  try {
    const health = (await fetchJsonWithTimeout("/__lightrag/health", 1500)) as Record<
      string,
      unknown
    >;
    if (health && (health.core_version || health.configuration || health.pipeline_busy !== undefined)) {
      return { serviceKind: "lightrag", online: true, prefix: "/__lightrag", diagnosticMessage: null };
    }
  } catch {
    // try RAGLight managed server
  }
  try {
    await fetchJsonWithTimeout("/__raglight/health", 1500);
    return {
      serviceKind: "raglight_managed",
      online: true,
      prefix: "/__raglight",
      diagnosticMessage: null,
    };
  } catch {
    return {
      serviceKind: "offline",
      online: false,
      prefix: "",
      diagnosticMessage: "LightRAG / RAGLight endpoint offline (127.0.0.1:9621 / 8000)",
    };
  }
}

/**
 * ── Unified memory access layer (browser mode) ────────────────────────────
 *
 * The browser build has no Rust memory service, so every row here comes from
 * a source that really exists: the Hindsight daemon behind `/__hindsight`,
 * the LightRAG/RAGLight endpoint behind `/__lightrag`, or the local browser
 * database. When a source is unreachable it contributes zero rows and is
 * reported through `offlineSources` — nothing is ever invented.
 */

const MEMORY_SCOPES = ["hindsight", "lightrag", "local"] as const;
const MEMORY_MODES = [
  "text",
  "semantic",
  "id",
  "entity",
  "document",
  "category",
  "source",
] as const;

type MemoryScope = (typeof MEMORY_SCOPES)[number];
type MemoryMode = (typeof MEMORY_MODES)[number];

interface MemoryCandidate {
  id: string;
  source: MemoryScope;
  bankId?: string;
  bankName?: string;
  title: string;
  content: string;
  category?: string;
  origin?: string;
  context?: string;
  documentId?: string;
  entities: string[];
  tags: string[];
  createdAt?: string;
  updatedAt?: string;
}

function normalizeMemoryModes(raw: unknown): MemoryMode[] {
  const requested = Array.isArray(raw) ? raw : typeof raw === "string" ? raw.split(",") : [];
  const picked = requested
    .map((mode) => String(mode).trim().toLowerCase())
    .filter((mode): mode is MemoryMode => (MEMORY_MODES as readonly string[]).includes(mode));
  return picked.length > 0 ? Array.from(new Set(picked)) : ["text"];
}

function normalizeMemoryScopes(raw: unknown): MemoryScope[] {
  const requested = Array.isArray(raw) ? raw : typeof raw === "string" ? raw.split(",") : [];
  const picked = requested
    .map((scope) => String(scope).trim().toLowerCase())
    .filter((scope): scope is MemoryScope => (MEMORY_SCOPES as readonly string[]).includes(scope));
  return picked.length > 0 ? Array.from(new Set(picked)) : [...MEMORY_SCOPES];
}

function tokenizeMemoryText(text: string): string[] {
  return text
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter((token) => token.length > 2);
}

/**
 * Scores a candidate against the requested dimensions. The best dimension
 * wins, and a row that matches none of them is not a hit at all.
 */
function scoreMemoryCandidate(
  candidate: MemoryCandidate,
  query: string,
  modes: MemoryMode[],
): { matchKind: MemoryMode; score: number } | null {
  const needle = query.trim().toLowerCase();
  const matches: Array<{ matchKind: MemoryMode; score: number }> = [];

  for (const mode of modes) {
    switch (mode) {
      case "id": {
        if (!needle) break;
        const id = candidate.id.toLowerCase();
        if (id === needle) matches.push({ matchKind: mode, score: 1 });
        else if (id.startsWith(needle)) matches.push({ matchKind: mode, score: 0.88 });
        else if (id.includes(needle)) matches.push({ matchKind: mode, score: 0.72 });
        break;
      }
      case "entity": {
        if (!needle) break;
        const exact = candidate.entities.find((e) => e.toLowerCase() === needle);
        const partial = candidate.entities.find((e) => e.toLowerCase().includes(needle));
        if (exact) matches.push({ matchKind: mode, score: 0.95 });
        else if (partial) matches.push({ matchKind: mode, score: 0.78 });
        break;
      }
      case "document": {
        if (!needle || !candidate.documentId) break;
        const doc = candidate.documentId.toLowerCase();
        if (doc === needle) matches.push({ matchKind: mode, score: 0.92 });
        else if (doc.includes(needle)) matches.push({ matchKind: mode, score: 0.75 });
        break;
      }
      case "category": {
        if (!needle || !candidate.category) break;
        const category = candidate.category.toLowerCase();
        if (category === needle) matches.push({ matchKind: mode, score: 0.9 });
        else if (category.includes(needle)) matches.push({ matchKind: mode, score: 0.72 });
        break;
      }
      case "source": {
        if (!needle) break;
        if (candidate.source === needle) matches.push({ matchKind: mode, score: 0.85 });
        break;
      }
      case "text": {
        if (!needle) break;
        const haystack = `${candidate.title}\n${candidate.content}`.toLowerCase();
        if (!haystack.includes(needle)) break;
        matches.push({
          matchKind: mode,
          score: candidate.title.toLowerCase().includes(needle) ? 0.82 : 0.68,
        });
        break;
      }
      case "semantic": {
        if (!needle) break;
        const queryTokens = tokenizeMemoryText(needle);
        if (queryTokens.length === 0) break;
        const docTokens = new Set(
          tokenizeMemoryText(
            `${candidate.title} ${candidate.content} ${candidate.entities.join(" ")}`,
          ),
        );
        const overlap = queryTokens.filter((token) => docTokens.has(token)).length / queryTokens.length;
        if (overlap > 0) matches.push({ matchKind: mode, score: 0.5 + 0.45 * overlap });
        break;
      }
    }
  }

  if (matches.length === 0) return null;
  return matches.reduce((best, current) => (current.score > best.score ? current : best));
}

async function collectHindsightCandidates(
  targetBank: string | null,
  limit: number,
  query: string,
  useQueryFilter: boolean,
  factType?: string | null,
): Promise<{ candidates: MemoryCandidate[]; offline: boolean }> {
  if (!allowLiveProxyFetch()) {
    return { candidates: [], offline: true };
  }

  let banks: HindsightBankSummary[];
  try {
    banks = targetBank
      ? [{ id: targetBank, name: targetBank, totalNodes: 0, totalLinks: 0, totalDocuments: 0 }]
      : await proxyHindsightBanksList();
  } catch {
    return { candidates: [], offline: true };
  }

  const cleanType = factType && factType !== "all" ? factType : undefined;
  const candidates: MemoryCandidate[] = [];
  const seen = new Set<string>();
  let failed = false;

  for (const bank of banks) {
    try {
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank.id)}/memories/list`,
        {
          limit,
          offset: 0,
          q: useQueryFilter && query ? query : undefined,
          type: cleanType,
        },
      )) as { items?: Array<Record<string, unknown>> };
      for (const entry of Array.isArray(raw?.items) ? raw.items : []) {
        const item = normalizeMemoryItem(entry);
        if (!item.id || seen.has(item.id)) continue;
        seen.add(item.id);
        const firstLine = item.text.split("\n")[0] ?? item.text;
        candidates.push({
          id: item.id,
          source: "hindsight",
          bankId: bank.id,
          bankName: bank.name,
          title: item.context || firstLine.slice(0, 80),
          content: item.text,
          category: item.factType ?? undefined,
          origin: "hindsight",
          context: item.context ?? undefined,
          documentId: item.documentId ?? undefined,
          entities: item.entities,
          tags: item.tags,
          createdAt: item.date ?? item.mentionedAt ?? undefined,
          updatedAt: item.mentionedAt ?? undefined,
        });
      }
    } catch {
      failed = true;
    }
  }

  return { candidates, offline: failed && candidates.length === 0 };
}

async function collectLightragCandidates(
  limit: number,
): Promise<{ candidates: MemoryCandidate[]; offline: boolean; diagnostic: string | null }> {
  const probe = await detectBrowserKnowledgeEndpoint();
  if (!probe.online || probe.serviceKind !== "lightrag") {
    return {
      candidates: [],
      offline: true,
      diagnostic: probe.diagnosticMessage ?? "lightrag_offline",
    };
  }

  try {
    const raw = (await fetchJsonWithTimeout(`${probe.prefix}/documents`, 3000)) as {
      statuses?: Record<string, Array<Record<string, unknown>>>;
    };
    const candidates: MemoryCandidate[] = [];
    for (const arr of Object.values(raw?.statuses ?? {})) {
      for (const doc of Array.isArray(arr) ? arr : []) {
        const id = String(doc.id ?? "");
        if (!id) continue;
        const preview = String(doc.content_summary ?? "");
        candidates.push({
          id,
          source: "lightrag",
          bankId: "lightrag",
          bankName: "lightrag",
          title: String(doc.file_path ?? id),
          content: String(doc.content ?? preview),
          category: "document",
          origin: "lightrag",
          entities: [],
          tags: [],
          createdAt: asStr(doc.created_at) ?? undefined,
          updatedAt: asStr(doc.updated_at ?? doc.created_at) ?? undefined,
        });
      }
    }
    return { candidates: candidates.slice(0, limit), offline: false, diagnostic: null };
  } catch (err) {
    return {
      candidates: [],
      offline: true,
      diagnostic: `lightrag_offline: ${err instanceof Error ? err.message : String(err)}`,
    };
  }
}

function collectLocalCandidates(
  db: BrowserAuraStateSlice,
  limit: number,
): MemoryCandidate[] {
  const candidates: MemoryCandidate[] = [];

  for (const message of db.chatMessages ?? []) {
    if (!message.id) continue;
    candidates.push({
      id: message.id,
      source: "local",
      bankId: "local",
      bankName: "local",
      title: compactPreview(message.content, 80) || message.role,
      content: message.content,
      category: message.role,
      origin: "browser-local:chat_messages",
      entities: [],
      tags: message.sessionId ? [`session:${message.sessionId}`] : [],
      createdAt: message.createdAt,
      updatedAt: message.createdAt,
    });
  }

  for (const task of db.tasks ?? []) {
    if (!task.id) continue;
    candidates.push({
      id: task.id,
      source: "local",
      bankId: "local",
      bankName: "local",
      title: task.title,
      content: task.description ?? task.title,
      category: "task",
      origin: "browser-local:tasks",
      entities: [],
      tags: task.tags ?? [],
      createdAt: task.created_at,
      updatedAt: task.updated_at,
    });
  }

  return candidates.slice(0, limit);
}

function localCandidateOrigin(candidate: MemoryCandidate): string {
  return candidate.origin ?? "browser-local";
}

function localCandidateTable(candidate: MemoryCandidate): string {
  return candidate.origin === "browser-local:tasks" ? "tasks" : "chat_messages";
}

function recordAgentEvent(
  db: BrowserAuraStateSlice,
  event: Omit<AgentEventRecord, "id" | "createdAt" | "sessionId"> & {
    createdAt?: string;
    sessionId?: string | null;
  },
  genId: () => string,
  nowIso: string,
): AgentEventRecord {
  if (!Array.isArray(db.agentEvents)) db.agentEvents = [];
  const record: AgentEventRecord = {
    id: genId(),
    createdAt: event.createdAt ?? nowIso,
    runId: event.runId,
    sessionId: event.sessionId ?? undefined,
    agentRole: event.agentRole,
    eventType: event.eventType,
    stepId: event.stepId,
    toolName: event.toolName,
    detail: event.detail,
  };
  db.agentEvents.unshift(record);
  db.agentEvents = db.agentEvents.slice(0, 200);
  return record;
}

/**
 * Returns the session with the given id, creating it when it is unknown.
 *
 * Falling back to another session would write the messages of one
 * conversation into another one.
 */
function ensureBrowserSession(
  sessions: ChatSession[],
  sid: string,
  nowIso: string,
  db: BrowserAuraStateSlice
): ChatSession {
  const found = sessions.find((s) => s.id === sid);
  if (found) return found;
  const created: ChatSession = {
    ...defaultChatSession(nowIso, db),
    id: sid,
    title: "sessions.untitledSession",
  };
  sessions.unshift(created);
  return created;
}

/** True when a session title is still the generic placeholder. */
function isGenericBrowserSessionTitle(title: string | undefined | null): boolean {
  const clean = (title ?? "").trim();
  if (!clean) return true;
  if (
    clean === "Aura Main Session" ||
    clean === "sessions.defaultTitle" ||
    clean === "sessions.newTitle" ||
    clean === "sessions.untitledSession" ||
    clean === "default"
  ) {
    return true;
  }
  return /^aura-\d{4}-\d{2}-\d{2}$/.test(clean);
}

/**
 * Builds a conversation title from the real context of the conversation.
 *
 * Mirrors the Rust `derive_conversation_title`: the user's own words with
 * the conversational opener removed, capped on a word boundary, with the
 * assistant's answer as the fallback.
 */
function deriveBrowserSessionTitle(
  userMessage: string,
  assistantMessage?: string | null
): string {
  const candidate = (raw: string): string => {
    const collapsed = raw.split(/\s+/).filter(Boolean).join(" ").trim();
    if (!collapsed) return "";
    let sentence = "";
    for (const ch of collapsed) {
      if (ch === "." || ch === "!" || ch === "?" || ch === ";") break;
      sentence += ch;
    }
    const body = (sentence.trim() || collapsed).trim();
    const lower = body.toLowerCase();
    const openers = [
      "por favor, ",
      "por favor ",
      "please, ",
      "please ",
      "olá, ",
      "ola, ",
      "oi, ",
      "preciso que ",
      "preciso de ",
      "preciso ",
      "quero que ",
      "quero ",
      "gostaria de ",
      "me ajude a ",
    ];
    let stripped = body;
    for (const opener of openers) {
      if (lower.startsWith(opener)) {
        stripped = body.slice(opener.length).trimStart();
        break;
      }
    }
    stripped = stripped.replace(/[.!?:;,]+$/, "").trim();
    if (!stripped) return "";
    stripped = stripBrowserLeadingVerb(stripped);
    stripped = stripBrowserLeadingArticle(stripped);
    const max = 48;
    if (stripped.length <= max) {
      return stripped.charAt(0).toUpperCase() + stripped.slice(1);
    }
    const head = stripped.slice(0, max);
    const cut = head.lastIndexOf(" ");
    const trimmed = (cut > 0 ? head.slice(0, cut) : head).trim();
    if (!trimmed) return "";
    return `${trimmed.charAt(0).toUpperCase()}${trimmed.slice(1)}…`;
  };

  const fromUser = candidate(userMessage);
  if (fromUser) return fromUser;
  if (assistantMessage) return candidate(assistantMessage);
  return "";
}

/** Removes the verb that opens a request, when enough words are left. */
function stripBrowserLeadingVerb(text: string): string {
  const verbs = [
    "configurar", "criar", "fazer", "gerar", "analisar", "revisar", "organizar",
    "preparar", "instalar", "migrar", "buscar", "montar", "definir", "escrever",
    "enviar", "marcar", "agendar", "planejar", "implementar", "backupar",
    "publicar", "atualizar", "explicar", "traduzir",
  ];
  const lower = text.toLowerCase();
  for (const verb of verbs) {
    if (lower.startsWith(verb)) {
      const rest = text.slice(verb.length).trimStart();
      if (rest.split(/\s+/).filter(Boolean).length >= 3) return rest;
      return text;
    }
  }
  return text;
}

/** Drops the article that opens a noun phrase, when enough words are left. */
function stripBrowserLeadingArticle(text: string): string {
  const articles = ["um ", "uma ", "o ", "a ", "os ", "as "];
  const lower = text.toLowerCase();
  for (const article of articles) {
    if (lower.startsWith(article)) {
      const rest = text.slice(article.length).trimStart();
      if (rest.split(/\s+/).filter(Boolean).length >= 2) return rest;
      return text;
    }
  }
  return text;
}

export async function handleAuraBrowserIpc<TDb extends BrowserAuraStateSlice>(
  cmd: string,
  deps: BrowserAuraDeps<TDb>
): Promise<{ handled: true; result: unknown } | { handled: false }> {
  const { db, args, nowIso, genId, saveBrowserDb, runBrowserHermesPrompt } = deps;

  switch (cmd) {
    case "hindsight_status": {
      const configuredDefault = String(db.settings["hindsight.default_bank"] ?? "aura-main");
      const base: HindsightStatus = {
        enabled: db.settings["hindsight.enabled"] !== false,
        baseUrl: String(db.settings["hindsight.base_url"] ?? "http://127.0.0.1:8919"),
        defaultBank: configuredDefault,
        autoCreateBanks: db.settings["hindsight.auto_create_banks"] !== false,
        dailyMaintenance: db.settings["hindsight.daily_maintenance"] !== false,
        lastMaintenanceDate: String(db.settings["hindsight.last_maintenance_date"] ?? ""),
        online: false,
        banks: [],
        localCount: 0,
      };
      if (allowLiveProxyFetch() && base.enabled) {
        try {
          const banks = await proxyHindsightBanksList();
          if (banks.length > 0) {
            return {
              handled: true,
              result: {
                ...base,
                online: true,
                banks: banks.map((b) => b.id),
                defaultBank: banks.some((b) => b.id === configuredDefault)
                  ? configuredDefault
                  : banks[0].id,
              } satisfies HindsightStatus,
            };
          }
        } catch {
          // honest offline status
        }
      }
      return { handled: true, result: base };
    }

    case "hindsight_recall": {
      if (!allowLiveProxyFetch()) {
        return { handled: true, result: [] as HindsightRecallItem[] };
      }
      try {
        const banks = await proxyHindsightBanksList();
        const bank = asStr(args.bank) ?? banks[0]?.id ?? "aura-main";
        const limit = Math.min(50, Math.max(1, asNum(args.limit, 12)));
        const query = asStr(args.query);
        const page = (await fetchHindsight(
          `/v1/default/banks/${encodeURIComponent(bank)}/memories/list`,
          { limit, offset: 0, q: query ?? undefined }
        )) as { items?: Array<Record<string, unknown>> };
        const items: HindsightRecallItem[] = (Array.isArray(page?.items) ? page.items : []).map(
          (item) => ({
            id: String(item.id ?? ""),
            bank,
            content: String(item.text ?? item.content ?? ""),
            source: "hindsight_http",
            createdAt: asStr(item.date ?? item.mentioned_at),
          })
        );
        return { handled: true, result: items };
      } catch {
        return { handled: true, result: [] as HindsightRecallItem[] };
      }
    }

    case "hindsight_banks_list": {
      if (!allowLiveProxyFetch()) {
        return { handled: true, result: [] as HindsightBankSummary[] };
      }
      const banks = await proxyHindsightBanksList();
      return { handled: true, result: banks };
    }

    case "hindsight_bank_update": {
      const bankId = String(args.bankId ?? args.bank_id ?? "").trim();
      if (!bankId) throw new Error("bank_id_required");
      const name = asStr(args.name) ?? bankId;
      const mission = asStr(args.mission);
      const background = asStr(args.background);
      if (allowLiveProxyFetch()) {
        // The daemon updates a bank with the same PUT that creates one.
        await fetchHindsightWrite("PUT", `/v1/default/banks/${encodeURIComponent(bankId)}`, {
          name,
          ...(mission
            ? { mission, retain_mission: mission, reflect_mission: mission }
            : {}),
          ...(background ? { background } : {}),
        });
      }
      return {
        handled: true,
        result: {
          id: bankId,
          name,
          totalNodes: 0,
          totalLinks: 0,
          totalDocuments: 0,
        } satisfies HindsightBankSummary,
      };
    }

    case "hindsight_bank_delete": {
      const bankId = String(args.bankId ?? args.bank_id ?? "").trim();
      if (!bankId) throw new Error("bank_id_required");
      if (allowLiveProxyFetch()) {
        await fetchHindsightWrite(
          "DELETE",
          `/v1/default/banks/${encodeURIComponent(bankId)}`,
        );
      }
      return { handled: true, result: null };
    }

    case "hindsight_bank_create": {
      const bankId = String(args.bankId ?? args.bank_id ?? "").trim();
      if (!bankId) throw new Error("bank_id_required");
      const name = asStr(args.name) ?? bankId;
      const mission = asStr(args.mission);
      const background = asStr(args.background);
      if (allowLiveProxyFetch()) {
        await fetchHindsightWrite("PUT", `/v1/default/banks/${encodeURIComponent(bankId)}`, {
          name,
          ...(mission
            ? { mission, retain_mission: mission, reflect_mission: mission }
            : {}),
          ...(background ? { background } : {}),
        });
      }
      return {
        handled: true,
        result: {
          id: bankId,
          name,
          totalNodes: 0,
          totalLinks: 0,
          totalDocuments: 0,
        } satisfies HindsightBankSummary,
      };
    }

    case "hindsight_bank_stats": {
      const bank = String(args.bank ?? "");
      if (!allowLiveProxyFetch() || !bank) {
        return { handled: true, result: normalizeBankStats({}, bank) };
      }
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/stats`
      )) as Record<string, unknown>;
      return { handled: true, result: normalizeBankStats(raw ?? {}, bank) };
    }

    case "hindsight_memories_list": {
      const bank = String(args.bank ?? "");
      const limit = Math.min(200, Math.max(1, asNum(args.limit, 25)));
      const offset = Math.max(0, asNum(args.offset, 0));
      const query = asStr(args.query);
      const factType = asStr(args.factType ?? args.fact_type);
      const tags = Array.isArray(args.tags)
        ? (args.tags as unknown[]).map((t) => String(t)).filter(Boolean)
        : [];
      if (!allowLiveProxyFetch() || !bank) {
        return {
          handled: true,
          result: { items: [], total: 0, limit, offset } satisfies HindsightMemoryPage,
        };
      }
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/memories/list`,
        {
          limit,
          offset,
          q: query ?? undefined,
          type: factType && factType !== "all" ? factType : undefined,
          tags: tags.length ? tags : undefined,
        }
      )) as { items?: Array<Record<string, unknown>>; total?: number; limit?: number; offset?: number };
      return {
        handled: true,
        result: {
          items: (Array.isArray(raw?.items) ? raw.items : []).map(normalizeMemoryItem),
          total: asNum(raw?.total, 0),
          limit: asNum(raw?.limit, limit),
          offset: asNum(raw?.offset, offset),
        } satisfies HindsightMemoryPage,
      };
    }

    case "hindsight_memory_retain": {
      const bank = String(args.bank ?? "").trim();
      const content = String(args.content ?? "").trim();
      if (!bank || !content) throw new Error("memory_content_required");
      const context = asStr(args.context);
      const tags = looseStrings(args.tags);
      if (!allowLiveProxyFetch()) {
        return { handled: true, result: { ok: true } };
      }
      const res = await fetchHindsightWrite(
        "POST",
        `/v1/default/banks/${encodeURIComponent(bank)}/memories`,
        {
          items: [{ content, ...(context ? { context } : {}), ...(tags.length ? { tags } : {}) }],
          async: false,
        }
      );
      return { handled: true, result: res };
    }

    case "hindsight_memory_get": {
      const bank = String(args.bank ?? "");
      const memoryId = String(args.memoryId ?? args.memory_id ?? "");
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/memories/${encodeURIComponent(memoryId)}`
      )) as Record<string, unknown>;
      const sourceMemoriesRaw = Array.isArray(raw?.source_memories)
        ? (raw.source_memories as Array<Record<string, unknown>>)
        : [];
      const historyRaw = Array.isArray(raw?.history)
        ? (raw.history as Array<Record<string, unknown>>)
        : [];
      const detail: HindsightMemoryDetail = {
        id: String(raw?.id ?? memoryId),
        text: String(raw?.text ?? ""),
        context: asStr(raw?.context),
        date: asStr(raw?.date),
        factType: asStr(raw?.type ?? raw?.fact_type),
        documentId: asStr(raw?.document_id),
        mentionedAt: asStr(raw?.mentioned_at),
        occurredStart: asStr(raw?.occurred_start),
        occurredEnd: asStr(raw?.occurred_end),
        entities: looseStrings(raw?.entities),
        tags: looseStrings(raw?.tags),
        chunkId: asStr(raw?.chunk_id),
        state: asStr(raw?.state),
        sourceMemoryIds: looseStrings(raw?.source_memory_ids),
        sourceMemories: sourceMemoriesRaw.map(normalizeMemoryItem),
        history: historyRaw.map(
          (entry): HindsightMemoryHistoryEntry => ({
            id: asStr(entry.id),
            text: asStr(entry.text),
            changedAt: asStr(entry.changed_at),
            createdAt: asStr(entry.created_at),
            occurredAt: asStr(entry.occurred_at),
            action: asStr(entry.action),
            raw: entry,
          })
        ),
      };
      return { handled: true, result: detail };
    }

    case "hindsight_memory_history": {
      const bank = String(args.bank ?? "");
      const memoryId = String(args.memoryId ?? args.memory_id ?? "");
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/memories/${encodeURIComponent(memoryId)}/history`
      )) as Array<Record<string, unknown>> | { history?: Array<Record<string, unknown>> };
      const arr = Array.isArray(raw) ? raw : Array.isArray(raw?.history) ? raw.history : [];
      return {
        handled: true,
        result: arr.map(
          (entry): HindsightMemoryHistoryEntry => ({
            id: asStr(entry.id),
            text: asStr(entry.text),
            changedAt: asStr(entry.changed_at),
            createdAt: asStr(entry.created_at),
            occurredAt: asStr(entry.occurred_at),
            action: asStr(entry.action),
            raw: entry,
          })
        ),
      };
    }

    case "hindsight_memory_update":
    case "hindsight_memory_invalidate":
    case "hindsight_memory_restore": {
      const bank = String(args.bank ?? "");
      const memoryId = String(args.memoryId ?? args.memory_id ?? "");
      const body: Record<string, unknown> = {};
      if (args.text !== undefined && args.text !== null) body.text = String(args.text);
      if (args.context !== undefined && args.context !== null) {
        body.context = String(args.context);
      }
      if (args.factType !== undefined && args.factType !== null) {
        body.fact_type = String(args.factType);
      }
      if (args.reason !== undefined && args.reason !== null) {
        body.reason = String(args.reason);
      }
      if (cmd === "hindsight_memory_invalidate") body.state = "invalidated";
      if (cmd === "hindsight_memory_restore") body.state = "valid";
      const raw = (await fetchHindsightWrite(
        "PATCH",
        `/v1/default/banks/${encodeURIComponent(bank)}/memories/${encodeURIComponent(memoryId)}`,
        body
      )) as Record<string, unknown>;
      // The curation endpoint answers with a free-form body; fall back to a
      // read so the UI always gets a complete detail.
      const detail = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/memories/${encodeURIComponent(memoryId)}`
      )) as Record<string, unknown>;
      const source = raw && typeof raw === "object" && raw.id ? raw : detail;
      return {
        handled: true,
        result: {
          id: String(source?.id ?? memoryId),
          text: String(source?.text ?? ""),
          context: asStr(source?.context),
          date: asStr(source?.date),
          factType: asStr(source?.type ?? source?.fact_type),
          documentId: asStr(source?.document_id),
          mentionedAt: asStr(source?.mentioned_at),
          occurredStart: asStr(source?.occurred_start),
          occurredEnd: asStr(source?.occurred_end),
          entities: looseStrings(source?.entities),
          tags: looseStrings(source?.tags),
          chunkId: asStr(source?.chunk_id),
          state: asStr(source?.state),
          sourceMemoryIds: looseStrings(source?.source_memory_ids),
          sourceMemories: Array.isArray(source?.source_memories)
            ? (source?.source_memories as Array<Record<string, unknown>>).map(
                normalizeMemoryItem
              )
            : [],
          history: [],
        } satisfies HindsightMemoryDetail,
      };
    }

    case "hindsight_memories_clear": {
      const bank = String(args.bank ?? "");
      const factType = asStr(args.factType ?? args.fact_type);
      const qs = factType ? `?type=${encodeURIComponent(factType)}` : "";
      const raw = await fetchHindsightWrite(
        "DELETE",
        `/v1/default/banks/${encodeURIComponent(bank)}/memories${qs}`
      );
      return { handled: true, result: raw };
    }

    case "hindsight_document_delete": {
      const bank = String(args.bank ?? "");
      const docId = String(args.documentId ?? args.document_id ?? "");
      await fetchHindsightWrite(
        "DELETE",
        `/v1/default/banks/${encodeURIComponent(bank)}/documents/${encodeURIComponent(docId)}`
      );
      return { handled: true, result: true };
    }

    case "hindsight_operation_cancel": {
      const bank = String(args.bank ?? "");
      const opId = String(args.operationId ?? args.operation_id ?? "");
      await fetchHindsightWrite(
        "DELETE",
        `/v1/default/banks/${encodeURIComponent(bank)}/operations/${encodeURIComponent(opId)}`
      );
      return { handled: true, result: true };
    }

    case "hindsight_operation_retry": {
      const bank = String(args.bank ?? "");
      const opId = String(args.operationId ?? args.operation_id ?? "");
      await fetchHindsightWrite(
        "POST",
        `/v1/default/banks/${encodeURIComponent(bank)}/operations/${encodeURIComponent(opId)}/retry`
      );
      return { handled: true, result: true };
    }

    case "hindsight_tags_list": {
      const bank = String(args.bank ?? "");
      const limit = Math.min(200, Math.max(1, asNum(args.limit, 25)));
      const query = asStr(args.query);
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/tags`,
        { limit, q: query ?? undefined }
      )) as { items?: Array<Record<string, unknown>> };
      return {
        handled: true,
        result: (Array.isArray(raw?.items) ? raw.items : []).map(
          (item): HindsightTag => ({
            tag: String(item.tag ?? item.name ?? ""),
            count: asNum(item.count, 0),
          })
        ),
      };
    }

    case "hindsight_documents_list": {
      const bank = String(args.bank ?? "");
      const limit = Math.min(200, Math.max(1, asNum(args.limit, 25)));
      const offset = Math.max(0, asNum(args.offset, 0));
      const query = asStr(args.query);
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/documents`,
        { limit, offset, q: query ?? undefined }
      )) as { items?: Array<Record<string, unknown>>; total?: number; limit?: number; offset?: number };
      return {
        handled: true,
        result: {
          items: (Array.isArray(raw?.items) ? raw.items : []).map(
            (d): HindsightDocumentItem => ({
              id: String(d.id ?? ""),
              bankId: asStr(d.bank_id),
              contentHash: asStr(d.content_hash),
              createdAt: asStr(d.created_at),
              updatedAt: asStr(d.updated_at),
              textLength: asNum(d.text_length, 0),
              memoryUnitCount: asNum(d.memory_unit_count, 0),
              context: asStr((d.retain_params as Record<string, unknown> | undefined)?.context ?? d.context),
              tags: looseStrings(d.tags),
            })
          ),
          total: asNum(raw?.total, 0),
          limit: asNum(raw?.limit, limit),
          offset: asNum(raw?.offset, offset),
        } satisfies HindsightDocumentPage,
      };
    }

    case "hindsight_document_get": {
      const bank = String(args.bank ?? "");
      const docId = String(args.documentId ?? args.document_id ?? "");
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/documents/${encodeURIComponent(docId)}`
      )) as Record<string, unknown>;
      return {
        handled: true,
        result: {
          id: String(raw?.id ?? docId),
          bankId: asStr(raw?.bank_id),
          originalText: typeof raw?.original_text === "string" ? raw.original_text : null,
          contentHash: asStr(raw?.content_hash),
          createdAt: asStr(raw?.created_at),
          updatedAt: asStr(raw?.updated_at),
          memoryUnitCount: asNum(raw?.memory_unit_count, 0),
          nodesByFactType:
            raw?.nodes_by_fact_type && typeof raw.nodes_by_fact_type === "object"
              ? (raw.nodes_by_fact_type as Record<string, number>)
              : {},
          tags: looseStrings(raw?.tags),
          context: asStr(
            (raw?.retain_params as Record<string, unknown> | undefined)?.context ?? raw?.context
          ),
          metadata: raw?.document_metadata ?? null,
        } satisfies HindsightDocumentDetail,
      };
    }

    case "hindsight_entities_list": {
      const bank = String(args.bank ?? "");
      const limit = Math.min(200, Math.max(1, asNum(args.limit, 25)));
      const offset = Math.max(0, asNum(args.offset, 0));
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/entities`,
        { limit, offset }
      )) as { items?: Array<Record<string, unknown>>; total?: number; limit?: number; offset?: number };
      return {
        handled: true,
        result: {
          items: (Array.isArray(raw?.items) ? raw.items : []).map(
            (e): HindsightEntityItem => ({
              id: String(e.id ?? ""),
              canonicalName: String(e.canonical_name ?? e.id ?? ""),
              mentionCount: asNum(e.mention_count, 0),
              firstSeen: asStr(e.first_seen),
              lastSeen: asStr(e.last_seen),
            })
          ),
          total: asNum(raw?.total, 0),
          limit: asNum(raw?.limit, limit),
          offset: asNum(raw?.offset, offset),
        } satisfies HindsightEntityPage,
      };
    }

    case "hindsight_entity_get": {
      const bank = String(args.bank ?? "");
      const entityId = String(args.entityId ?? args.entity_id ?? "");
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/entities/${encodeURIComponent(entityId)}`
      )) as Record<string, unknown>;
      const obs = Array.isArray(raw?.observations)
        ? (raw.observations as Array<Record<string, unknown>>)
        : [];
      return {
        handled: true,
        result: {
          id: String(raw?.id ?? entityId),
          canonicalName: String(raw?.canonical_name ?? entityId),
          mentionCount: asNum(raw?.mention_count, 0),
          firstSeen: asStr(raw?.first_seen),
          lastSeen: asStr(raw?.last_seen),
          observations: obs.map((o) => ({
            text: String(o.text ?? ""),
            mentionedAt: asStr(o.mentioned_at),
          })),
        } satisfies HindsightEntityDetail,
      };
    }

    case "hindsight_graph": {
      const bank = String(args.bank ?? "");
      const limit = asNum(args.limit, 100);
      const query = asStr(args.query);
      const factType = asStr(args.factType ?? args.fact_type);
      if (!allowLiveProxyFetch() || !bank) {
        return {
          handled: true,
          result: { nodes: [], edges: [], totalUnits: 0 } satisfies HindsightGraphPayload,
        };
      }
      return {
        handled: true,
        result: await proxyHindsightGraph(bank, limit, query, factType),
      };
    }

    case "hindsight_mental_models": {
      const bank = String(args.bank ?? "");
      const limit = Math.min(200, Math.max(1, asNum(args.limit, 25)));
      if (!allowLiveProxyFetch() || !bank) {
        return {
          handled: true,
          result: { items: [], total: 0, limit, offset: 0 } satisfies HindsightMentalModelPage,
        };
      }
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/mental-models`,
        { limit, detail: "content" }
      )) as { items?: Array<Record<string, unknown>>; total?: number; limit?: number; offset?: number };
      return {
        handled: true,
        result: {
          items: (Array.isArray(raw?.items) ? raw.items : []).map(
            (m): HindsightMentalModel => ({
              id: String(m.id ?? ""),
              bankId: asStr(m.bank_id),
              name: String(m.name ?? ""),
              sourceQuery: asStr(m.source_query),
              content: typeof m.content === "string" ? m.content : null,
              tags: looseStrings(m.tags),
              lastRefreshedAt: asStr(m.last_refreshed_at),
              lastMemorySeenAt: asStr(m.last_memory_seen_at),
              lastRefreshFailedAt: asStr(m.last_refresh_failed_at),
              createdAt: asStr(m.created_at),
              isStale: Boolean(m.is_stale),
            })
          ),
          total: asNum(raw?.total, 0),
          limit: asNum(raw?.limit, limit),
          offset: asNum(raw?.offset, 0),
        } satisfies HindsightMentalModelPage,
      };
    }

    case "hindsight_mental_model_create": {
      const bank = String(args.bank ?? "").trim();
      const name = String(args.name ?? "").trim();
      const sourceQuery = String(args.sourceQuery ?? args.source_query ?? "").trim();
      if (!bank || !name || !sourceQuery) {
        throw new Error("mental_model_name_and_query_required");
      }
      const customId = asStr(args.customId ?? args.custom_id);
      const tags = looseStrings(args.tags);
      if (!allowLiveProxyFetch()) {
        return {
          handled: true,
          result: {
            id: customId ?? genId(),
            bankId: bank,
            name,
            sourceQuery,
            content: null,
            tags,
            lastRefreshedAt: nowIso,
            lastMemorySeenAt: null,
            lastRefreshFailedAt: null,
            createdAt: nowIso,
            isStale: false,
          } satisfies HindsightMentalModel,
        };
      }
      const m = (await fetchHindsightWrite(
        "POST",
        `/v1/default/banks/${encodeURIComponent(bank)}/mental-models`,
        {
          name,
          source_query: sourceQuery,
          ...(customId ? { id: customId } : {}),
          ...(tags.length ? { tags } : {}),
        }
      )) as Record<string, unknown>;
      return {
        handled: true,
        result: {
          id: String(m?.id ?? customId ?? genId()),
          bankId: asStr(m?.bank_id) ?? bank,
          name: String(m?.name ?? name),
          sourceQuery: asStr(m?.source_query) ?? sourceQuery,
          content: typeof m?.content === "string" ? m.content : null,
          tags: looseStrings(m?.tags ?? tags),
          lastRefreshedAt: asStr(m?.last_refreshed_at),
          lastMemorySeenAt: asStr(m?.last_memory_seen_at),
          lastRefreshFailedAt: asStr(m?.last_refresh_failed_at),
          createdAt: asStr(m?.created_at) ?? nowIso,
          isStale: Boolean(m?.is_stale),
        } satisfies HindsightMentalModel,
      };
    }

    case "hindsight_mental_model_refresh": {
      const bank = String(args.bank ?? "").trim();
      const modelId = String(args.modelId ?? args.model_id ?? "").trim();
      if (!allowLiveProxyFetch() || !bank || !modelId) {
        return { handled: true, result: { ok: true } };
      }
      const res = await fetchHindsightWrite(
        "POST",
        `/v1/default/banks/${encodeURIComponent(bank)}/mental-models/${encodeURIComponent(modelId)}/refresh`
      );
      return { handled: true, result: res };
    }

    case "hindsight_mental_model_delete": {
      const bank = String(args.bank ?? "").trim();
      const modelId = String(args.modelId ?? args.model_id ?? "").trim();
      if (allowLiveProxyFetch() && bank && modelId) {
        await fetchHindsightWrite(
          "DELETE",
          `/v1/default/banks/${encodeURIComponent(bank)}/mental-models/${encodeURIComponent(modelId)}`
        );
      }
      return { handled: true, result: true };
    }

    case "hindsight_directives_list": {
      const bank = String(args.bank ?? "").trim();
      if (!allowLiveProxyFetch() || !bank) {
        return { handled: true, result: [] as HindsightDirective[] };
      }
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/directives`,
        { active_only: "false", limit: 100 }
      )) as { items?: Array<Record<string, unknown>> };
      return {
        handled: true,
        result: (Array.isArray(raw?.items) ? raw.items : []).map(
          (d): HindsightDirective => ({
            id: String(d.id ?? ""),
            bankId: asStr(d.bank_id) ?? bank,
            name: String(d.name ?? ""),
            content: String(d.content ?? ""),
            priority: asNum(d.priority, 0),
            isActive: d.is_active !== false,
            tags: looseStrings(d.tags),
            createdAt: asStr(d.created_at),
            updatedAt: asStr(d.updated_at),
          })
        ),
      };
    }

    case "hindsight_directive_create": {
      const bank = String(args.bank ?? "").trim();
      const name = String(args.name ?? "").trim();
      const content = String(args.content ?? "").trim();
      if (!bank || !name || !content) {
        throw new Error("directive_name_and_content_required");
      }
      const tags = looseStrings(args.tags);
      if (!allowLiveProxyFetch()) {
        return {
          handled: true,
          result: {
            id: genId(),
            bankId: bank,
            name,
            content,
            priority: 0,
            isActive: true,
            tags,
            createdAt: nowIso,
            updatedAt: nowIso,
          } satisfies HindsightDirective,
        };
      }
      const d = (await fetchHindsightWrite(
        "POST",
        `/v1/default/banks/${encodeURIComponent(bank)}/directives`,
        { name, content, priority: 0, is_active: true, tags }
      )) as Record<string, unknown>;
      return {
        handled: true,
        result: {
          id: String(d?.id ?? genId()),
          bankId: asStr(d?.bank_id) ?? bank,
          name: String(d?.name ?? name),
          content: String(d?.content ?? content),
          priority: asNum(d?.priority, 0),
          isActive: d?.is_active !== false,
          tags: looseStrings(d?.tags ?? tags),
          createdAt: asStr(d?.created_at) ?? nowIso,
          updatedAt: asStr(d?.updated_at) ?? nowIso,
        } satisfies HindsightDirective,
      };
    }

    case "hindsight_directive_delete": {
      const bank = String(args.bank ?? "").trim();
      const directiveId = String(args.directiveId ?? args.directive_id ?? "").trim();
      if (allowLiveProxyFetch() && bank && directiveId) {
        await fetchHindsightWrite(
          "DELETE",
          `/v1/default/banks/${encodeURIComponent(bank)}/directives/${encodeURIComponent(directiveId)}`
        );
      }
      return { handled: true, result: true };
    }

    case "hindsight_operations_list": {
      const bank = String(args.bank ?? "").trim();
      const limit = Math.min(100, Math.max(1, asNum(args.limit, 20)));
      if (!allowLiveProxyFetch() || !bank) {
        return { handled: true, result: [] as HindsightOperation[] };
      }
      const raw = (await fetchHindsight(
        `/v1/default/banks/${encodeURIComponent(bank)}/operations`,
        { limit }
      )) as { operations?: Array<Record<string, unknown>>; items?: Array<Record<string, unknown>> };
      const list = Array.isArray(raw?.operations)
        ? raw.operations
        : Array.isArray(raw?.items)
          ? raw.items
          : [];
      return {
        handled: true,
        result: list.map(
          (op): HindsightOperation => ({
            id: String(op.id ?? op.operation_id ?? ""),
            operationType: String(op.operation_type ?? op.task_type ?? "operation"),
            status: String(op.status ?? "unknown"),
            createdAt: asStr(op.created_at),
            updatedAt: asStr(op.updated_at),
            errorMessage: asStr(op.error_message),
          })
        ),
      };
    }

    case "hindsight_bank_consolidate": {
      const bank = String(args.bank ?? "").trim();
      if (!allowLiveProxyFetch() || !bank) {
        return { handled: true, result: { ok: true } };
      }
      const res = await fetchHindsightWrite(
        "POST",
        `/v1/default/banks/${encodeURIComponent(bank)}/consolidate`
      );
      return { handled: true, result: res };
    }

    case "hindsight_global_search": {
      if (!allowLiveProxyFetch()) {
        return { handled: true, result: [] as HindsightGlobalSearchHit[] };
      }
      const query = String(args.query ?? "").trim();
      const targetBank = asStr(args.bank);
      const factType = asStr(args.factType ?? args.fact_type);
      const limit = Math.min(200, Math.max(1, asNum(args.limit, 25)));
      const { candidates } = await collectHindsightCandidates(
        targetBank,
        limit,
        query,
        true,
        factType,
      );
      const hits: HindsightGlobalSearchHit[] = candidates.map((candidate) => ({
        id: candidate.id,
        bankId: candidate.bankId ?? "",
        bankName: candidate.bankName ?? candidate.bankId ?? "",
        text: candidate.content,
        context: candidate.context ?? null,
        factType: candidate.category ?? null,
        date: candidate.createdAt ?? null,
        documentId: candidate.documentId ?? null,
        entities: candidate.entities,
        tags: candidate.tags,
        matchKind: "text",
      }));
      return { handled: true, result: hits };
    }

    case "hindsight_galaxy_snapshot": {
      const bankFilter = asStr(args.bankFilter ?? args.bank_filter);
      const perBank = Math.min(50, Math.max(4, asNum(args.limitPerBank ?? args.limit_per_bank, 18)));
      if (!allowLiveProxyFetch()) {
        return {
          handled: true,
          result: {
            online: false,
            banks: [],
            globes: [],
            links: [],
            totalRealNodes: 0,
          } satisfies HindsightGalaxySnapshot,
        };
      }
      try {
        const banks = await proxyHindsightBanksList();
        const selected = bankFilter ? banks.filter((b) => b.id === bankFilter) : banks;
        const globes: HindsightGalaxyGlobe[] = [];
        const links: HindsightGalaxyLink[] = [];
        const seen = new Set<string>();

        await Promise.all(
          selected.map(async (b) => {
            try {
              const rawPage = (await fetchHindsight(
                `/v1/default/banks/${encodeURIComponent(b.id)}/memories/list`,
                { limit: perBank, offset: 0 }
              )) as { items?: Array<Record<string, unknown>> };
              for (const entry of Array.isArray(rawPage?.items) ? rawPage.items : []) {
                const item = normalizeMemoryItem(entry);
                if (!item.id || seen.has(item.id)) continue;
                seen.add(item.id);
                const firstLine = item.text.split("\n")[0] ?? item.text;
                globes.push({
                  id: item.id,
                  bankId: b.id,
                  bankName: b.name,
                  title: item.context || firstLine.slice(0, 64),
                  content: item.text,
                  factType: item.factType ?? "world",
                  date: item.date ?? item.mentionedAt,
                  context: item.context,
                  documentId: item.documentId,
                  entities: item.entities,
                  tags: item.tags,
                });
              }
            } catch {
              // ignore individual bank read error
            }
            try {
              const gr = await proxyHindsightGraph(b.id, perBank * 2, null);
              for (const e of gr.edges) {
                links.push({
                  source: e.source,
                  target: e.target,
                  bankId: b.id,
                  linkType: e.linkType,
                  weight: e.weight ?? 0.5,
                  entityName: e.entityName,
                });
              }
            } catch {
              // ignore individual graph error
            }
          })
        );

        return {
          handled: true,
          result: {
            online: banks.length > 0,
            banks,
            globes,
            links,
            totalRealNodes: banks.reduce((sum, b) => sum + b.totalNodes, 0),
          } satisfies HindsightGalaxySnapshot,
        };
      } catch {
        return {
          handled: true,
          result: {
            online: false,
            banks: [],
            globes: [],
            links: [],
            totalRealNodes: 0,
          } satisfies HindsightGalaxySnapshot,
        };
      }
    }

    case "memory_search": {
      const request = (
        args.request && typeof args.request === "object" ? args.request : args
      ) as Partial<MemorySearchRequest>;
      const query = String(request.query ?? "").trim();
      const bank = asStr(request.bank);
      const limit = Math.min(200, Math.max(1, asNum(request.limit, 30)));
      const modes = normalizeMemoryModes(request.modes);
      const scopes = normalizeMemoryScopes(request.scopes);
      const onlyTextMode = modes.length === 1 && modes[0] === "text";
      // The kind filter — the same one the Rust layer applies.
      const factType = (asStr(request.factType) ?? "").toLowerCase();

      const matched: MemorySearchHit[] = [];
      const offlineSources: string[] = [];
      const bySource: Record<string, number> = {};
      const diagnostics: string[] = [];

      const pushCandidates = (candidates: MemoryCandidate[]) => {
        for (const candidate of candidates) {
          if (factType) {
            // A memory that does not declare its kind is dropped too, the
            // same way the Rust layer drops it.
            const category = (candidate.category ?? "").trim().toLowerCase();
            if (category !== factType) continue;
          }
          const scored = scoreMemoryCandidate(candidate, query, modes);
          if (!scored) continue;
          matched.push({
            id: candidate.id,
            source: candidate.source,
            bankId: candidate.bankId,
            bankName: candidate.bankName,
            title: candidate.title,
            content: candidate.content,
            category: candidate.category,
            origin: candidate.origin,
            documentId: candidate.documentId,
            entities: candidate.entities,
            tags: candidate.tags,
            createdAt: candidate.createdAt,
            updatedAt: candidate.updatedAt,
            matchKind: scored.matchKind,
            score: Math.round(scored.score * 100) / 100,
          });
        }
      };

      for (const scope of scopes) {
        if (scope === "hindsight") {
          const { candidates, offline } = await collectHindsightCandidates(
            bank,
            limit,
            query,
            onlyTextMode,
          );
          if (offline) offlineSources.push("hindsight");
          pushCandidates(candidates);
        } else if (scope === "lightrag") {
          const { candidates, offline, diagnostic } = await collectLightragCandidates(limit);
          if (offline) {
            offlineSources.push("lightrag");
            if (diagnostic) diagnostics.push(diagnostic);
          }
          pushCandidates(candidates);
        } else {
          pushCandidates(collectLocalCandidates(db, limit));
        }
      }

      for (const hit of matched) {
        bySource[hit.source] = (bySource[hit.source] ?? 0) + 1;
      }

      matched.sort((a, b) => b.score - a.score);

      const result: MemorySearchResult = {
        hits: matched.slice(0, limit),
        total: matched.length,
        bySource,
        modesApplied: modes,
        offlineSources,
      };
      if (diagnostics.length > 0) result.diagnostic = diagnostics.join(" | ");
      return { handled: true, result };
    }

    case "memory_detail": {
      const source = String(args.source ?? "hindsight");
      const bank = String(args.bank ?? "");
      const memoryId = String(args.memoryId ?? args.memory_id ?? "");
      if (!memoryId) throw new Error("memoryId is required");

      if (source === "hindsight") {
        const raw = (await fetchHindsight(
          `/v1/default/banks/${encodeURIComponent(bank)}/memories/${encodeURIComponent(memoryId)}`,
        )) as Record<string, unknown>;
        const item = normalizeMemoryItem(raw);
        const historyRaw = Array.isArray(raw?.history)
          ? (raw.history as Array<Record<string, unknown>>)
          : [];

        const graph = await proxyHindsightGraph(bank, 200, null).catch(
          (): HindsightGraphPayload => ({ nodes: [], edges: [], totalUnits: 0 }),
        );
        const titleOf = (id: string) =>
          graph.nodes.find((node) => node.id === id)?.label ??
          graph.nodes.find((node) => node.id === id)?.text ??
          id;
        const relations: MemoryNeighbor[] = graph.edges
          .filter((edge) => edge.source === memoryId)
          .map((edge) => ({
            id: edge.target,
            source: "hindsight" as const,
            bankId: bank,
            title: titleOf(edge.target),
            category: edge.linkType ?? undefined,
            relationKind: edge.linkType ?? undefined,
            weight: edge.weight ?? 0.5,
          }));
        const neighbors: MemoryNeighbor[] = graph.edges
          .filter((edge) => edge.target === memoryId)
          .map((edge) => ({
            id: edge.source,
            source: "hindsight" as const,
            bankId: bank,
            title: titleOf(edge.source),
            category: edge.linkType ?? undefined,
            relationKind: edge.linkType ?? undefined,
            weight: edge.weight ?? 0.5,
          }));

        const documents: MemoryDocument[] = [];
        if (item.documentId) {
          try {
            const docRaw = (await fetchHindsight(
              `/v1/default/banks/${encodeURIComponent(bank)}/documents/${encodeURIComponent(item.documentId)}`,
            )) as Record<string, unknown>;
            const docText =
              typeof docRaw?.original_text === "string" ? docRaw.original_text : "";
            documents.push({
              id: item.documentId,
              title:
                asStr((docRaw?.retain_params as Record<string, unknown> | undefined)?.context) ??
                asStr(docRaw?.context) ??
                item.documentId,
              preview: docText.slice(0, 200),
              origin: "hindsight",
            });
          } catch {
            // The document may have been purged — the memory still stands.
          }
        }

        const databaseRefs: MemoryDatabaseRef[] = [
          { table: "hindsight.memories", id: item.id || memoryId, bank },
        ];

        const history = historyRaw.map(
          (entry): { timestamp: string; kind: string; summary: string } => ({
            timestamp:
              asStr(entry.changed_at) ?? asStr(entry.created_at) ?? asStr(entry.occurred_at) ?? "",
            kind: asStr(entry.action) ?? "revision",
            summary: asStr(entry.text) ?? "",
          }),
        );

        const detail: MemoryDetail = {
          id: item.id || memoryId,
          source: "hindsight",
          bankId: bank,
          bankName: bank,
          title: item.context ?? item.text.split("\n")[0]?.slice(0, 80) ?? memoryId,
          content: item.text,
          category: item.factType ?? undefined,
          origin: "hindsight",
          createdAt: item.date ?? item.mentionedAt ?? undefined,
          updatedAt: item.mentionedAt ?? undefined,
          context: item.context ?? undefined,
          documentId: item.documentId ?? undefined,
          entities: item.entities,
          tags: item.tags,
          relations,
          documents,
          databaseRefs,
          history,
          neighbors,
        };
        return { handled: true, result: detail };
      }

      if (source === "lightrag") {
        const { candidates, offline, diagnostic } = await collectLightragCandidates(200);
        if (offline) throw new Error(diagnostic ?? "lightrag_offline");
        const candidate = candidates.find((row) => row.id === memoryId);
        if (!candidate) throw new Error(`memory_not_found: ${memoryId}`);
        const documents: MemoryDocument[] = [
          {
            id: candidate.id,
            title: candidate.title,
            preview: candidate.content.slice(0, 200),
            origin: "lightrag",
          },
        ];
        const detail: MemoryDetail = {
          id: candidate.id,
          source: "lightrag",
          bankId: "lightrag",
          bankName: "lightrag",
          title: candidate.title,
          content: candidate.content,
          category: candidate.category,
          origin: "lightrag",
          createdAt: candidate.createdAt,
          updatedAt: candidate.updatedAt,
          entities: candidate.entities,
          tags: candidate.tags,
          relations: [],
          documents,
          databaseRefs: [{ table: "lightrag.documents", id: candidate.id, bank: "lightrag" }],
          history: candidate.updatedAt
            ? [{ timestamp: candidate.updatedAt, kind: "updated", summary: candidate.title }]
            : [],
          neighbors: [],
        };
        return { handled: true, result: detail };
      }

      // Local store: chat turns and tasks that really exist in the browser db.
      const candidate = collectLocalCandidates(db, 500).find((row) => row.id === memoryId);
      if (!candidate) throw new Error(`memory_not_found: ${memoryId}`);
      const localNeighbors: MemoryNeighbor[] = [];
      if (candidate.origin === "browser-local:chat_messages") {
        const sessionTag = candidate.tags.find((tag) => tag.startsWith("session:"));
        const sessionId = sessionTag?.slice("session:".length);
        for (const message of db.chatMessages ?? []) {
          if (message.id === candidate.id) continue;
          if (sessionId && message.sessionId !== sessionId) continue;
          localNeighbors.push({
            id: message.id,
            source: "local",
            bankId: "local",
            title: compactPreview(message.content, 80) || message.role,
            category: message.role,
            relationKind: "same_session",
            weight: 1,
          });
        }
      }
      const detail: MemoryDetail = {
        id: candidate.id,
        source: "local",
        bankId: "local",
        bankName: "local",
        title: candidate.title,
        content: candidate.content,
        category: candidate.category,
        origin: localCandidateOrigin(candidate),
        createdAt: candidate.createdAt,
        updatedAt: candidate.updatedAt,
        entities: candidate.entities,
        tags: candidate.tags,
        relations: [],
        documents: [],
        databaseRefs: [
          { table: localCandidateTable(candidate), id: candidate.id, bank: "local" },
        ],
        history: candidate.createdAt
          ? [{ timestamp: candidate.createdAt, kind: "created", summary: candidate.title }]
          : [],
        neighbors: localNeighbors,
      };
      return { handled: true, result: detail };
    }

    case "memory_neighbors": {
      const source = String(args.source ?? "hindsight");
      const bank = String(args.bank ?? "");
      const memoryId = String(args.memoryId ?? args.memory_id ?? "");
      if (!memoryId) throw new Error("memoryId is required");

      if (source === "hindsight") {
        const graph = await proxyHindsightGraph(bank, 200, null).catch(
          (): HindsightGraphPayload => ({ nodes: [], edges: [], totalUnits: 0 }),
        );
        const titleOf = (id: string) =>
          graph.nodes.find((node) => node.id === id)?.label ??
          graph.nodes.find((node) => node.id === id)?.text ??
          id;
        const neighbors: MemoryNeighbor[] = graph.edges
          .filter((edge) => edge.target === memoryId)
          .map((edge) => ({
            id: edge.source,
            source: "hindsight" as const,
            bankId: bank,
            title: titleOf(edge.source),
            category: edge.linkType ?? undefined,
            relationKind: edge.linkType ?? undefined,
            weight: edge.weight ?? 0.5,
          }));
        return { handled: true, result: neighbors };
      }

      if (source === "lightrag") {
        const probe = await detectBrowserKnowledgeEndpoint();
        if (!probe.online || probe.serviceKind !== "lightrag") {
          throw new Error(probe.diagnosticMessage ?? "lightrag_offline");
        }
        const raw = (await fetchJsonWithTimeout(`${probe.prefix}/graphs?label=*`, 3500)) as {
          nodes?: Array<Record<string, unknown>>;
          edges?: Array<Record<string, unknown>>;
        };
        const neighbors: MemoryNeighbor[] = (Array.isArray(raw?.edges) ? raw.edges : [])
          .filter((edge) => String(edge.target ?? "") === memoryId)
          .map((edge) => {
            const props = (edge.properties as Record<string, unknown> | undefined) ?? edge;
            return {
              id: String(edge.source ?? ""),
              source: "lightrag" as const,
              bankId: "lightrag",
              title: String(props.description ?? edge.source ?? ""),
              category: asStr(props.entity_type) ?? undefined,
              relationKind: asStr(props.description) ?? undefined,
              weight: asNum(props.weight, 1),
            };
          });
        return { handled: true, result: neighbors };
      }

      const candidate = collectLocalCandidates(db, 500).find((row) => row.id === memoryId);
      if (!candidate) throw new Error(`memory_not_found: ${memoryId}`);
      const sessionTag = candidate.tags.find((tag) => tag.startsWith("session:"));
      const sessionId = sessionTag?.slice("session:".length);
      const neighbors: MemoryNeighbor[] = (db.chatMessages ?? [])
        .filter((message) => message.id !== candidate.id)
        .filter((message) => !sessionId || message.sessionId === sessionId)
        .map((message) => ({
          id: message.id,
          source: "local" as const,
          bankId: "local",
          title: compactPreview(message.content, 80) || message.role,
          category: message.role,
          relationKind: "same_session",
          weight: 1,
        }));
      return { handled: true, result: neighbors };
    }

    case "raglight_status": {
      const folders = String(db.settings["raglight.folders"] ?? "")
        .split(/[;\n]/)
        .map((s) => s.trim())
        .filter(Boolean);
      const baseUrl = String(db.settings["raglight.base_url"] ?? "http://127.0.0.1:8000");
      const probe = await detectBrowserKnowledgeEndpoint();
      const liveManaged = probe.online && probe.serviceKind === "raglight_managed";
      return {
        handled: true,
        result: {
          enabled: Boolean(db.settings["raglight.enabled"]),
          mode: String(db.settings["raglight.mode"] ?? "managed_local"),
          baseUrl,
          provider: String(db.settings["raglight.provider"] ?? "ollama"),
          embeddingModel: String(db.settings["raglight.embedding_model"] ?? "nomic-embed-text"),
          llmModel: String(db.settings["raglight.llm_model"] ?? "qwen3:0.6b"),
          vectorStore: String(db.settings["raglight.vector_store"] ?? "chroma"),
          folders,
          hasApiKey: Boolean(String(db.settings["raglight.api_key"] ?? "").trim()),
          installed: liveManaged,
          running: liveManaged,
          managedPid: null,
          venvPath: "browser-local://raglight/.venv",
          dbPath: "browser-local://raglight/db",
          pythonTool: null,
        } satisfies RaglightStatus,
      };
    }

    case "knowledge_overview": {
      const folders = String(db.settings["raglight.folders"] ?? "")
        .split(/[;\n]/)
        .map((s) => s.trim())
        .filter(Boolean);
      const baseUrl = String(db.settings["raglight.base_url"] ?? "http://127.0.0.1:9621");
      const probe = await detectBrowserKnowledgeEndpoint();
      const statusCounts: Record<string, number> = {};
      let documentsCount = 0;
      let entitiesCount = 0;
      let relationsCount = 0;

      if (probe.online && probe.serviceKind === "lightrag") {
        try {
          const docs = (await fetchJsonWithTimeout(`${probe.prefix}/documents`, 2500)) as {
            statuses?: Record<string, Array<Record<string, unknown>>>;
          };
          if (docs?.statuses && typeof docs.statuses === "object") {
            for (const [st, arr] of Object.entries(docs.statuses)) {
              const count = Array.isArray(arr) ? arr.length : 0;
              statusCounts[st] = count;
              documentsCount += count;
            }
          }
          const gr = (await fetchJsonWithTimeout(`${probe.prefix}/graphs?label=*`, 2500)) as {
            nodes?: unknown[];
            edges?: unknown[];
          };
          entitiesCount = Array.isArray(gr?.nodes) ? gr.nodes.length : 0;
          relationsCount = Array.isArray(gr?.edges) ? gr.edges.length : 0;
        } catch {
          // keep partial honest counts
        }
      }

      return {
        handled: true,
        result: {
          serviceKind: probe.serviceKind,
          online: probe.online,
          baseUrl,
          documentsCount,
          entitiesCount,
          relationsCount,
          configuredFolders: folders,
          localFileCount: 0,
          statusCounts,
          diagnosticMessage: probe.diagnosticMessage,
        } satisfies KnowledgeExplorerOverview,
      };
    }

    case "knowledge_documents_list": {
      const probe = await detectBrowserKnowledgeEndpoint();
      if (!probe.online || probe.serviceKind !== "lightrag") {
        return {
          handled: true,
          result: {
            serviceKind: probe.serviceKind,
            online: probe.online,
            documents: [],
            diagnosticMessage: probe.diagnosticMessage,
          } satisfies KnowledgeDocumentsResult,
        };
      }
      const query = (asStr(args.query) ?? "").toLowerCase();
      const raw = (await fetchJsonWithTimeout(`${probe.prefix}/documents`, 3000)) as {
        statuses?: Record<string, Array<Record<string, unknown>>>;
      };
      const documents: KnowledgeDocumentEntry[] = [];
      if (raw?.statuses && typeof raw.statuses === "object") {
        for (const [st, arr] of Object.entries(raw.statuses)) {
          for (const d of Array.isArray(arr) ? arr : []) {
            const title = String(d.file_path ?? d.id ?? "");
            const preview = String(d.content_summary ?? "");
            if (query && !title.toLowerCase().includes(query) && !preview.toLowerCase().includes(query)) {
              continue;
            }
            documents.push({
              id: String(d.id ?? ""),
              title,
              sourcePath: asStr(d.file_path),
              status: String(d.status ?? st),
              contentPreview: preview.slice(0, 220),
              contentLength: asNum(d.content_length, preview.length),
              chunksCount: asNum(d.chunks_count, 0),
              entities: [],
              updatedAt: asStr(d.updated_at ?? d.created_at),
              origin: "lightrag",
            });
          }
        }
      }
      return {
        handled: true,
        result: {
          serviceKind: probe.serviceKind,
          online: true,
          documents,
          diagnosticMessage: null,
        } satisfies KnowledgeDocumentsResult,
      };
    }

    case "knowledge_document_get": {
      const docId = String(args.docId ?? args.doc_id ?? "");
      const probe = await detectBrowserKnowledgeEndpoint();
      if (!probe.online || probe.serviceKind !== "lightrag") {
        throw new Error(probe.diagnosticMessage ?? "knowledge_offline");
      }
      const docs = (await fetchJsonWithTimeout(`${probe.prefix}/documents`, 3000)) as {
        statuses?: Record<string, Array<Record<string, unknown>>>;
      };
      let found: Record<string, unknown> | null = null;
      if (docs?.statuses) {
        for (const arr of Object.values(docs.statuses)) {
          const hit = (Array.isArray(arr) ? arr : []).find((d) => String(d.id ?? "") === docId);
          if (hit) {
            found = hit;
            break;
          }
        }
      }
      if (!found) throw new Error(`document_not_found: ${docId}`);
      return {
        handled: true,
        result: {
          id: docId,
          title: String(found.file_path ?? docId),
          sourcePath: asStr(found.file_path),
          content: String(found.content ?? found.content_summary ?? ""),
          status: String(found.status ?? "indexed"),
          entities: [],
          relations: [],
          origin: "lightrag",
        } satisfies KnowledgeDocumentDetail,
      };
    }

    case "knowledge_graph": {
      const probe = await detectBrowserKnowledgeEndpoint();
      if (!probe.online || probe.serviceKind !== "lightrag") {
        return {
          handled: true,
          result: {
            serviceKind: probe.serviceKind,
            online: probe.online,
            entities: [],
            relations: [],
            diagnosticMessage: probe.diagnosticMessage,
          } satisfies KnowledgeGraphPayload,
        };
      }
      const label = asStr(args.label) ?? "*";
      const raw = (await fetchJsonWithTimeout(
        `${probe.prefix}/graphs?label=${encodeURIComponent(label)}`,
        3500
      )) as {
        nodes?: Array<Record<string, unknown>>;
        edges?: Array<Record<string, unknown>>;
      };
      const entities: KnowledgeEntityEntry[] = (Array.isArray(raw?.nodes) ? raw.nodes : []).map(
        (n) => {
          const props = (n.properties as Record<string, unknown> | undefined) ?? n;
          return {
            id: String(n.id ?? ""),
            name: String(props.entity_id ?? n.id ?? ""),
            entityType: String(props.entity_type ?? "entity"),
            description: String(props.description ?? ""),
            sourceId: asStr(props.source_id),
          };
        }
      );
      const relations: KnowledgeRelationEntry[] = (Array.isArray(raw?.edges) ? raw.edges : []).map(
        (e) => {
          const props = (e.properties as Record<string, unknown> | undefined) ?? e;
          return {
            id: String(e.id ?? `${e.source ?? ""}-${e.target ?? ""}`),
            source: String(e.source ?? ""),
            target: String(e.target ?? ""),
            description: String(props.description ?? ""),
            keywords: looseStrings(props.keywords),
            weight: asNum(props.weight, 1),
            sourceId: asStr(props.source_id),
          };
        }
      );
      return {
        handled: true,
        result: {
          serviceKind: probe.serviceKind,
          online: true,
          entities,
          relations,
          diagnosticMessage: null,
        } satisfies KnowledgeGraphPayload,
      };
    }

    case "knowledge_search": {
      const probe = await detectBrowserKnowledgeEndpoint();
      if (!probe.online) {
        return {
          handled: true,
          result: {
            serviceKind: probe.serviceKind,
            online: false,
            answer: "",
            sources: [],
            matchingDocuments: [],
            matchingEntities: [],
            matchingRelations: [],
            diagnosticMessage: probe.diagnosticMessage,
          } satisfies KnowledgeSearchResult,
        };
      }
      return {
        handled: true,
        result: {
          serviceKind: probe.serviceKind,
          online: true,
          answer: "",
          sources: [],
          matchingDocuments: [],
          matchingEntities: [],
          matchingRelations: [],
          diagnosticMessage: null,
        } satisfies KnowledgeSearchResult,
      };
    }

    case "chat_sessions_list": {
      const sessions = ensureSessions(db, nowIso);
      const query = (asStr(args.query) ?? "").toLowerCase();
      const status = asStr(args.status);
      const dateFrom = asStr(args.dateFrom ?? args.date_from);
      const dateTo = asStr(args.dateTo ?? args.date_to);
      const messages = db.chatMessages ?? [];
      const filtered = sessions.filter((s) => {
        if (status && status !== "all" && s.status !== status) return false;
        if (dateFrom && s.createdAt.slice(0, 10) < dateFrom) return false;
        if (dateTo && s.createdAt.slice(0, 10) > dateTo) return false;
        if (query) {
          const inSession =
            s.title.toLowerCase().includes(query) ||
            s.semanticSummary.toLowerCase().includes(query) ||
            (s.lastMessagePreview ?? "").toLowerCase().includes(query);
          const inMsg = messages.some(
            (m) => m.sessionId === s.id && m.content.toLowerCase().includes(query)
          );
          return inSession || inMsg;
        }
        return true;
      });
      return {
        handled: true,
        result: [...filtered]
          .sort((a, b) => b.lastActivityAt.localeCompare(a.lastActivityAt))
          .map(normalizeLegacySession),
      };
    }

    case "providers_list": {
      const providers = db.aiProviders ?? [];
      return {
        handled: true,
        result: providers.map((p) => ({ ...p, credentials: [] })),
      };
    }

    case "provider_upsert": {
      const providers = db.aiProviders ?? (db.aiProviders = []);
      const input = (args ?? {}) as Partial<ProviderInput> & Record<string, unknown>;
      const nowIso = new Date().toISOString();
      const existing = providers.find((p) => p.id === input.id);
      const record: ProviderRecord = {
        id: String(input.id ?? `prov-${providers.length + 1}`),
        name: String(input.name ?? "Provider"),
        kind: String(input.kind ?? "custom"),
        baseUrl: (input.baseUrl as string | null) ?? null,
        defaultModel: (input.defaultModel as string | null) ?? null,
        models: (input.models as string[] | null) ?? [],
        priority: typeof input.priority === "number" ? input.priority : 100,
        enabled: input.enabled !== false,
        supportsTools: input.supportsTools !== false,
        supportsVision: input.supportsVision === true,
        status: existing?.status ?? "unknown",
        lastError: existing?.lastError ?? null,
        createdAt: existing?.createdAt ?? nowIso,
        updatedAt: nowIso,
        credentials: [],
      };
      if (existing) {
        providers[providers.indexOf(existing)] = record;
      } else {
        providers.push(record);
      }
      saveBrowserDb(db);
      return { handled: true, result: record };
    }

    case "provider_delete": {
      const providerId = asStr(args.providerId ?? args.provider_id);
      const providers = db.aiProviders ?? [];
      db.aiProviders = providers.filter((p) => p.id !== providerId);
      saveBrowserDb(db);
      return { handled: true, result: null };
    }

    case "provider_active": {
      const activeId = String(db.settings["ai.active_provider_id"] ?? "").trim();
      return { handled: true, result: activeId || null };
    }

    case "provider_set_active": {
      const providerId = asStr(args.providerId ?? args.provider_id) ?? "";
      db.settings["ai.active_provider_id"] = providerId;
      saveBrowserDb(db);
      return { handled: true, result: null };
    }

    case "provider_credential_add":
    case "provider_credential_update":
    case "provider_credential_rotate":
    case "provider_credential_delete": {
      // The browser build has no secret store: a credential must never be
      // written to the local storage of the browser.
      throw new Error(
        "credentials_unavailable_in_browser: the browser build cannot store secrets"
      );
    }

    case "providers_resolve": {
      const activeId = String(db.settings["ai.active_provider_id"] ?? "").trim();
      const providers = (db.aiProviders ?? [])
        .filter((p) => p.enabled)
        .filter((p) => !activeId || p.id === activeId)
        .sort((a, b) => a.priority - b.priority);
      const candidates: ProviderCandidate[] = providers.map((p) => ({
        providerId: p.id,
        providerName: p.name,
        kind: p.kind,
        baseUrl: p.baseUrl,
        model: p.defaultModel,
        credentialId: null,
        credentialLabel: null,
        supportsTools: p.supportsTools,
        priority: p.priority,
      }));
      return { handled: true, result: candidates };
    }

    case "provider_test": {
      const result: ProviderProbeResult = {
        ok: false,
        kind: "unavailable_in_browser",
        message: "the browser build cannot reach the provider registry",
        model: null,
      };
      return { handled: true, result };
    }

    case "provider_list_models": {
      const providerId = String(args?.providerId ?? "");
      const list = (db.aiProviders ?? []) as ProviderRecord[];
      const found = list.find((p) => p.id === providerId);
      const models = (found?.models ?? []).map((m) => ({
        providerId,
        modelId: m,
        displayName: m,
        supportsTools: null,
        supportsReasoning: null,
        supportsVision: null,
        supportsStreaming: null,
        contextWindow: null,
        capabilitiesSource: "unknown",
        capabilitiesConfidence: "unknown",
      }));
      return {
        handled: true,
        result: {
          providerId,
          providerKind: found?.kind ?? "unknown",
          fetchedAt: new Date().toISOString(),
          models,
          manualOnly: true,
          note: "Modo navegador: exibindo modelos configurados manualmente.",
        },
      };
    }

    case "chat_sessions_create": {
      const sessions = ensureSessions(db, nowIso);
      const cleanProj = asStr(args.projectId ?? args.project_id);
      const cleanBot = asStr(args.botRef ?? args.bot_ref);
      const allowGlobalRead = Boolean(args.allowGlobalRead ?? args.allow_global_read);
      let scopeKind: "global" | "project" | "bot" = "global";
      let resolvedProj: string | null = null;
      let resolvedBotId: string | null = null;

      if (cleanBot) {
        const bots = ensureAgentBots(db, nowIso);
        const bot = bots.find((b) => b.id === cleanBot || b.slug === cleanBot);
        if (!bot) throw new Error(`not_found agent_bot: ${cleanBot}`);
        if (!bot.enabled) throw new Error(`validation bot_id: agent '${bot.slug}' is disabled`);
        if (!bot.hindsightBank?.trim()) {
          throw new Error(`validation bot_id: agent '${bot.slug}' has no persisted hindsight_bank configured`);
        }
        if (cleanProj) {
          const exists = (db.projects ?? []).some((p) => p.id === cleanProj);
          if (!exists) throw new Error(`not_found project: ${cleanProj}`);
          resolvedProj = cleanProj;
        }
        scopeKind = "bot";
        resolvedBotId = bot.id;
      } else if (cleanProj) {
        const exists = (db.projects ?? []).some((p) => p.id === cleanProj);
        if (!exists) throw new Error(`not_found project: ${cleanProj}`);
        scopeKind = "project";
        resolvedProj = cleanProj;
      }

      const created: ChatSession = {
        ...defaultChatSession(nowIso, db),
        id: genId(),
        title: asStr(args.title) ?? "sessions.untitledSession",
        scopeKind,
        projectId: resolvedProj,
        botId: resolvedBotId,
        allowGlobalRead: scopeKind === "global" ? false : allowGlobalRead,
      };
      sessions.unshift(created);
      saveBrowserDb(db);
      return { handled: true, result: created };
    }

    case "chat_sessions_get": {
      const sessions = ensureSessions(db, nowIso);
      const sid = String(args.sessionId ?? args.session_id ?? DEFAULT_SESSION_ID);
      const found = sessions.find((s) => s.id === sid) ?? null;
      return { handled: true, result: found ? normalizeLegacySession(found) : null };
    }

    case "chat_sessions_rename": {
      const sessions = ensureSessions(db, nowIso);
      const sid = String(args.sessionId ?? args.session_id ?? DEFAULT_SESSION_ID);
      const title = asStr(args.title) ?? "sessions.untitledSession";
      const found = sessions.find((s) => s.id === sid);
      if (!found) throw new Error(`session_not_found: ${sid}`);
      found.title = title;
      found.updatedAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: found };
    }

    case "chat_sessions_auto_title": {
      const sessions = ensureSessions(db, nowIso);
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const found = sessions.find((s) => s.id === sid);
      if (!found) throw new Error(`session_not_found: ${sid}`);
      // A title that is not the generic placeholder was written by the user:
      // it is kept.
      if (!isGenericBrowserSessionTitle(found.title)) {
        return { handled: true, result: found };
      }
      const messages = (db.chatMessages ?? []).filter((m) => m.sessionId === sid);
      const firstUser = messages.find((m) => m.role === "user")?.content ?? "";
      const firstAssistant = messages.find((m) => m.role === "assistant")?.content;
      const title = deriveBrowserSessionTitle(firstUser, firstAssistant);
      if (!title) {
        return { handled: true, result: found };
      }
      found.title = title;
      found.updatedAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: found };
    }

    case "chat_sessions_set_status": {
      const sessions = ensureSessions(db, nowIso);
      const sid = String(args.sessionId ?? args.session_id ?? DEFAULT_SESSION_ID);
      const status = String(args.status ?? "active");
      const found = sessions.find((s) => s.id === sid);
      if (!found) throw new Error(`session_not_found: ${sid}`);
      found.status = status;
      found.updatedAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: found };
    }

    case "chat_sessions_update": {
      const sessions = ensureSessions(db, nowIso);
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const found = sessions.find((s) => s.id === sid);
      if (!found) throw new Error(`session_not_found: ${sid}`);

      const title = asStr(args.title);
      if (title) found.title = title;
      const tokenBudget = asNum(args.tokenBudget ?? args.token_budget, 0);
      if (tokenBudget > 0) found.tokenBudget = tokenBudget;
      const model = asStr(args.model);
      if (model) found.model = model;
      const provider = asStr(args.provider);
      if (provider) found.provider = provider;

      found.updatedAt = nowIso;
      found.lastActivityAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: found };
    }

    case "chat_append": {
      const sessions = ensureSessions(db, nowIso);
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const session = ensureBrowserSession(sessions, sid, nowIso, db);
      const rawRole = String(args.role ?? "user").trim().toLowerCase();
      const role: PersistedChatMessage["role"] =
        rawRole === "assistant" || rawRole === "system" ? rawRole : "user";
      const content = String(args.content ?? "");
      if (!content.trim()) throw new Error("content is required");

      if (!Array.isArray(db.chatMessages)) db.chatMessages = [];
      const reasoningContent = asStr(args.reasoningContent ?? args.reasoning_content) ?? null;
      const message: ChatMessage = {
        id: genId(),
        sessionId: session.id,
        role,
        content,
        reasoningContent,
        provider: session.provider ?? null,
        model: session.model ?? null,
        areaId: null,
        createdAt: nowIso,
      };
      db.chatMessages.push({
        id: message.id,
        sessionId: message.sessionId,
        role,
        content: message.content,
        reasoningContent: message.reasoningContent ?? null,
        provider: message.provider ?? null,
        model: message.model ?? null,
        areaId: message.areaId ?? null,
        createdAt: message.createdAt,
      });

      const sessMsgs = db.chatMessages.filter((m) => m.sessionId === session.id);
      const { totalTokens } = buildContextLayers(db, session, sessMsgs);
      session.messageCount = sessMsgs.length;
      session.lastMessagePreview = compactPreview(content, 120);
      session.estimatedTokens = totalTokens;
      session.updatedAt = nowIso;
      session.lastActivityAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: message };
    }

    case "chat_sessions_delete": {
      const sid = String(args.sessionId ?? args.session_id ?? "");
      if (sid === DEFAULT_SESSION_ID) {
        throw new Error("cannot delete default session");
      }
      db.chatSessions = ensureSessions(db, nowIso).filter((s) => s.id !== sid);
      db.chatMessages = (db.chatMessages ?? []).filter((m) => m.sessionId !== sid);
      db.contextEvents = (db.contextEvents ?? []).filter((e) => e.sessionId !== sid);
      saveBrowserDb(db);
      return { handled: true, result: null };
    }

    case "ai_chat_history": {
      const limit = Math.max(1, asNum(args.limit, 50));
      const sid = asStr(args.sessionId ?? args.session_id);
      const all = Array.isArray(db.chatMessages) ? db.chatMessages : [];
      const scoped = sid ? all.filter((m) => m.sessionId === sid) : all;
      return { handled: true, result: scoped.slice(-limit) };
    }

    case "ai_chat_clear": {
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const before = Array.isArray(db.chatMessages) ? db.chatMessages.length : 0;
      db.chatMessages = (db.chatMessages ?? []).filter((m) => m.sessionId !== sid);
      const sessions = ensureSessions(db, nowIso);
      const sess = sessions.find((s) => s.id === sid);
      if (sess) {
        sess.messageCount = 0;
        sess.lastMessagePreview = null;
        sess.updatedAt = nowIso;
      }
      saveBrowserDb(db);
      return { handled: true, result: before - db.chatMessages.length };
    }

    case "hermes_chat_cancel": {
      // The browser build answers synchronously — there is nothing to stop.
      return { handled: true, result: false };
    }

    case "hermes_chat_send": {
      const prompt = String(args.prompt ?? "");
      if (!prompt.trim()) throw new Error("prompt is required");
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const sessions = ensureSessions(db, nowIso);
      const existing = sessions.find((s) => s.id === sid);
      if (existing && (existing.scopeKind === "project" || existing.scopeKind === "bot")) {
        throw new Error(
          `hermes_chat_send: session '${sid}' is bound to ${existing.scopeKind} context; use agents_run_with_model so NEXORA authorization is enforced`
        );
      }
      const sess = ensureBrowserSession(sessions, sid, nowIso, db);
      const reply = runBrowserHermesPrompt(db, prompt, nowIso);
      if (!Array.isArray(db.chatMessages)) db.chatMessages = [];
      db.chatMessages.push({
        id: genId(),
        sessionId: sess.id,
        role: "user",
        content: prompt.trim(),
        provider: sess.provider ?? "local",
        model: sess.model ?? "offline",
        areaId: null,
        createdAt: nowIso,
      });
      db.chatMessages.push({
        id: genId(),
        sessionId: sess.id,
        role: "assistant",
        content: reply.replyText,
        provider: reply.mode,
        model: sess.model ?? "offline",
        areaId: null,
        createdAt: nowIso,
      });

      const sessMsgs = db.chatMessages.filter((m) => m.sessionId === sess.id);
      const { totalTokens, layers } = buildContextLayers(db, sess, sessMsgs);
      const ratio = totalTokens / Math.max(1024, sess.tokenBudget);
      if (sessMsgs.length > RECENT_TAIL_KEEP && ratio >= COMPRESS_USAGE_RATIO) {
        const splitAt = sessMsgs.length - RECENT_TAIL_KEEP;
        const older = sessMsgs.slice(0, splitAt);
        const preservedIds = older.map((m) => m.id);
        sess.semanticSummary = compactPreview(
          `${sess.semanticSummary}\n${older.map((m) => `[${m.role}] ${m.content}`).join("\n")}`,
          1400
        );
        sess.compressionCount += 1;
        sess.compressionState = "compressed";
        sess.contextState = "compressed";
        if (!Array.isArray(db.contextEvents)) db.contextEvents = [];
        db.contextEvents.unshift({
          id: genId(),
          sessionId: sess.id,
          kind: "compression",
          reason: "autonomous_budget_guard",
          tokensBefore: totalTokens,
          tokensAfter: Math.max(1, Math.round(totalTokens * 0.55)),
          messagesCompressed: older.length,
          preservedMessageIds: preservedIds,
          retrievedMemoryIds: sess.associatedMemories,
          layers,
          createdAt: nowIso,
        });
      } else {
        sess.contextState =
          sess.compressionCount > 0
            ? "compressed"
            : ratio >= APPROACHING_USAGE_RATIO
              ? "approaching_limit"
              : "healthy";
      }

      sess.messageCount = sessMsgs.length;
      sess.lastMessagePreview = compactPreview(reply.replyText, 120);
      sess.estimatedTokens = totalTokens;
      sess.updatedAt = nowIso;
      sess.lastActivityAt = nowIso;
      if (reply.proposal) {
        const toolName =
          reply.proposal.kind === "create_task" ? "propose_create_task" : "propose_create_reminder";
        if (!sess.toolsUsed.includes(toolName)) {
          sess.toolsUsed.push(toolName);
        }
      }
      saveBrowserDb(db);
      return { handled: true, result: reply };
    }

    case "context_engine_inspect": {
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const sessions = ensureSessions(db, nowIso);
      const session = ensureBrowserSession(sessions, sid, nowIso, db);
      const sessMsgs = (db.chatMessages ?? []).filter((m) => m.sessionId === session.id);
      const { layers, totalTokens } = buildContextLayers(db, session, sessMsgs);
      const tokenBudget = Math.max(1024, session.tokenBudget);
      const usagePct = Math.min(100, Math.round((totalTokens / tokenBudget) * 100));
      const events = (db.contextEvents ?? []).filter((e) => e.sessionId === session.id);
      return {
        handled: true,
        result: {
          session,
          layers,
          totalTokens,
          tokenBudget,
          usagePct,
          totalHistoryMessages: sessMsgs.length,
          events,
        } satisfies ContextInspection,
      };
    }

    case "context_engine_compress": {
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const reason = asStr(args.reason) ?? "manual_compress";
      const sessions = ensureSessions(db, nowIso);
      const session = ensureBrowserSession(sessions, sid, nowIso, db);
      const sessMsgs = (db.chatMessages ?? []).filter((m) => m.sessionId === session.id);
      const splitAt = Math.max(0, sessMsgs.length - Math.min(4, sessMsgs.length));
      const older = sessMsgs.slice(0, splitAt);
      const before = buildContextLayers(db, session, sessMsgs);
      if (older.length > 0) {
        session.semanticSummary = compactPreview(
          `${session.semanticSummary}\n${older.map((m) => `[${m.role}] ${compactPreview(m.content, 160)}`).join("\n")}`,
          1400
        );
      }
      session.compressionCount += 1;
      session.compressionState = "compressed";
      session.contextState = "compressed";
      session.updatedAt = nowIso;
      const after = buildContextLayers(db, session, sessMsgs);
      session.estimatedTokens = after.totalTokens;
      if (!Array.isArray(db.contextEvents)) db.contextEvents = [];
      db.contextEvents.unshift({
        id: genId(),
        sessionId: session.id,
        kind: "compression",
        reason,
        tokensBefore: before.totalTokens,
        tokensAfter: after.totalTokens,
        messagesCompressed: older.length,
        preservedMessageIds: older.map((m) => m.id),
        retrievedMemoryIds: session.associatedMemories,
        layers: after.layers,
        createdAt: nowIso,
      });
      saveBrowserDb(db);
      return {
        handled: true,
        result: {
          session,
          layers: after.layers,
          totalTokens: after.totalTokens,
          tokenBudget: Math.max(1024, session.tokenBudget),
          usagePct: Math.min(
            100,
            Math.round((after.totalTokens / Math.max(1024, session.tokenBudget)) * 100)
          ),
          totalHistoryMessages: sessMsgs.length,
          events: db.contextEvents.filter((e) => e.sessionId === session.id),
        } satisfies ContextInspection,
      };
    }

    case "context_engine_build": {
      const sessions = ensureSessions(db, nowIso);
      const sid = asStr(args.sessionId ?? args.session_id) ?? DEFAULT_SESSION_ID;
      const session = ensureBrowserSession(sessions, sid, nowIso, db);
      const userPrompt = asStr(args.userPrompt ?? args.user_prompt);
      const sessMsgs = (db.chatMessages ?? []).filter((m) => m.sessionId === session.id);
      const { layers, totalTokens } = buildContextLayers(db, session, sessMsgs);
      const tokenBudget = Math.max(1024, session.tokenBudget);
      const usagePct = Math.min(100, Math.round((totalTokens / tokenBudget) * 100));

      // Retrieved memories: the ones the session already carries, plus — when a
      // prompt is given and the daemon is reachable — the ones it matches.
      const retrieved = new Set<string>(session.associatedMemories);
      if (userPrompt && allowLiveProxyFetch()) {
        try {
          const { candidates } = await collectHindsightCandidates(null, 5, userPrompt, true);
          for (const candidate of candidates.slice(0, 3)) retrieved.add(candidate.id);
        } catch {
          // Retrieval is best effort — the package stays honest about what it has.
        }
      }

      const recentMessages: ChatMessage[] = sessMsgs.slice(-RECENT_TAIL_KEEP).map((m) => ({
        id: m.id,
        sessionId: m.sessionId,
        role: m.role,
        content: m.content,
        provider: m.provider ?? null,
        model: m.model ?? null,
        areaId: m.areaId ?? null,
        createdAt: m.createdAt,
      }));

      const contextPackage: ContextPackage = {
        session,
        layers,
        recentMessages,
        retrievedMemories: Array.from(retrieved),
        compressedNow: false,
        totalTokens,
        tokenBudget,
        usagePct,
      };
      return { handled: true, result: contextPackage };
    }

    case "agents_overview": {
      const bots = ensureAgentBots(db, nowIso);
      const skills = ensureAgentSkills(db, nowIso);
      const mcpPlugins = ensureMcpPlugins(db, nowIso);
      return {
        handled: true,
        result: {
          agents: defaultAgentDescriptors(),
          tools: builtinToolsCatalog(db),
          runs: db.agentRuns ?? [],
          pendingProposals: (db.proposals ?? []).filter((p) => p.status === "pending").length,
          bots,
          skills,
          mcpPlugins,
        } satisfies AgentsOverview,
      };
    }

    case "agents_bots_list": {
      return { handled: true, result: [...ensureAgentBots(db, nowIso)] };
    }

    case "agents_bots_upsert": {
      const rawInput = (args.input && typeof args.input === "object"
        ? args.input
        : args) as Partial<UpsertBotInput>;
      const name = String(rawInput.name ?? "").trim();
      if (!name) throw new Error("bot name cannot be empty");
      const bots = ensureAgentBots(db, nowIso);
      const existingIdx = rawInput.id ? bots.findIndex((b) => b.id === rawInput.id) : -1;
      const slug = slugifyName(name);
      const record: AgentBotRecord = {
        id: existingIdx >= 0 ? bots[existingIdx].id : String(rawInput.id || `bot-${slug}-${genId()}`),
        slug,
        name,
        roleKind: asStr(rawInput.roleKind) ?? (existingIdx >= 0 ? bots[existingIdx].roleKind : "custom_bot"),
        icon: asStr(rawInput.icon) ?? (existingIdx >= 0 ? bots[existingIdx].icon : "bot"),
        description:
          typeof rawInput.description === "string"
            ? rawInput.description.trim()
            : existingIdx >= 0
              ? bots[existingIdx].description
              : "",
        systemPrompt:
          typeof rawInput.systemPrompt === "string"
            ? rawInput.systemPrompt.trim()
            : existingIdx >= 0
              ? bots[existingIdx].systemPrompt
              : "",
        preferredProvider:
          rawInput.preferredProvider !== undefined
            ? asStr(rawInput.preferredProvider)
            : existingIdx >= 0
              ? bots[existingIdx].preferredProvider
              : "auto",
        preferredModel:
          rawInput.preferredModel !== undefined
            ? asStr(rawInput.preferredModel)
            : existingIdx >= 0
              ? bots[existingIdx].preferredModel
              : null,
        hindsightBank:
          rawInput.hindsightBank !== undefined
            ? asStr(rawInput.hindsightBank)
            : existingIdx >= 0
              ? bots[existingIdx].hindsightBank
              : null,
        skillIds: Array.isArray(rawInput.skillIds)
          ? rawInput.skillIds.map(String)
          : existingIdx >= 0
            ? bots[existingIdx].skillIds
            : [],
        enabled:
          typeof rawInput.enabled === "boolean"
            ? rawInput.enabled
            : existingIdx >= 0
              ? bots[existingIdx].enabled
              : true,
        pinnedInChat:
          typeof rawInput.pinnedInChat === "boolean"
            ? rawInput.pinnedInChat
            : existingIdx >= 0
              ? bots[existingIdx].pinnedInChat
              : true,
        createdAt: existingIdx >= 0 ? bots[existingIdx].createdAt : nowIso,
        updatedAt: nowIso,
      };
      if (existingIdx >= 0) {
        bots[existingIdx] = record;
      } else {
        bots.unshift(record);
      }
      saveBrowserDb(db);
      return { handled: true, result: record };
    }

    case "agents_bots_delete": {
      const botId = String(args.botId ?? args.bot_id ?? "").trim();
      const bots = ensureAgentBots(db, nowIso);
      db.agentBots = bots.filter((b) => b.id !== botId);
      saveBrowserDb(db);
      return { handled: true, result: null };
    }

    case "agents_skills_list": {
      return { handled: true, result: [...ensureAgentSkills(db, nowIso)] };
    }

    case "agents_skills_install": {
      const rawInput = (args.input && typeof args.input === "object"
        ? args.input
        : args) as Partial<InstallSkillInput>;
      const name = String(rawInput.name ?? "").trim();
      if (!name) throw new Error("skill name cannot be empty");
      const skills = ensureAgentSkills(db, nowIso);
      const slug = slugifyName(name);
      const sourceKind = asStr(rawInput.sourceKind) ?? "catalog";
      const sourceUri = asStr(rawInput.sourceUri) ?? `local://skills/${slug}`;
      const description =
        asStr(rawInput.description) ?? `Skill ${name} instalada via ${sourceKind}`;
      const skillMarkdown =
        asStr(rawInput.skillMarkdown) ??
        `---\nname: ${slug}\ndescription: ${description}\n---\n\n# ${name}\n\n${description}`;
      const existingIdx = skills.findIndex((s) => s.slug === slug);
      const record: AgentSkillRecord = {
        id: existingIdx >= 0 ? skills[existingIdx].id : `skill-${slug}-${genId()}`,
        slug,
        name,
        description,
        version: asStr(rawInput.version) ?? "1.0.0",
        sourceKind,
        sourceUri,
        installPath: `~/.auradesk/skills/${slug}/SKILL.md`,
        skillMarkdown,
        enabled: true,
        installedAt: existingIdx >= 0 ? skills[existingIdx].installedAt : nowIso,
        updatedAt: nowIso,
      };
      if (existingIdx >= 0) {
        skills[existingIdx] = record;
      } else {
        skills.unshift(record);
      }
      saveBrowserDb(db);
      return { handled: true, result: record };
    }

    case "agents_skills_import_local": {
      const skills = ensureAgentSkills(db, nowIso);
      const discovered: Array<Omit<AgentSkillRecord, "id" | "installedAt" | "updatedAt">> = [
        {
          slug: "antigravity-guide",
          name: "agentsHub.seeds.skill_agy_name",
          description: "agentsHub.seeds.skill_agy_desc",
          version: "2.0.0",
          sourceKind: "antigravity_import",
          sourceUri: "~/.gemini/antigravity/builtin/skills/antigravity_guide/SKILL.md",
          installPath: "~/.gemini/antigravity/builtin/skills/antigravity_guide/SKILL.md",
          skillMarkdown:
            "# Antigravity_Guide\n\nComprehensive guide for Google_Antigravity skills, rules, MCP_servers, and multi_agent workflows.",
          enabled: true,
        },
        {
          slug: "code-review-coderabbit",
          name: "agentsHub.seeds.skill_review_name",
          description: "agentsHub.seeds.skill_review_desc",
          version: "1.4.0",
          sourceKind: "antigravity_import",
          sourceUri: "~/.gemini/config/plugins/coderabbit/skills/code-review/SKILL.md",
          installPath: "~/.gemini/config/plugins/coderabbit/skills/code-review/SKILL.md",
          skillMarkdown:
            "# Code_Review_Skill\n\nRun structured code_quality and security_checks before merging.",
          enabled: true,
        },
      ];
      for (const item of discovered) {
        if (!skills.some((s) => s.slug === item.slug)) {
          skills.unshift({
            ...item,
            id: `skill-${item.slug}`,
            installedAt: nowIso,
            updatedAt: nowIso,
          });
        }
      }
      saveBrowserDb(db);
      return { handled: true, result: [...skills] };
    }

    case "agents_skills_toggle": {
      const skillId = String(args.skillId ?? args.skill_id ?? "").trim();
      const enabled = Boolean(args.enabled);
      const skills = ensureAgentSkills(db, nowIso);
      const found = skills.find((s) => s.id === skillId || s.slug === skillId);
      if (!found) throw new Error(`skill not found: ${skillId}`);
      found.enabled = enabled;
      found.updatedAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: { ...found } };
    }

    case "agents_skills_delete": {
      const skillId = String(args.skillId ?? args.skill_id ?? "").trim();
      const skills = ensureAgentSkills(db, nowIso);
      db.agentSkills = skills.filter((s) => s.id !== skillId && s.slug !== skillId);
      if (Array.isArray(db.agentBots)) {
        for (const bot of db.agentBots) {
          bot.skillIds = bot.skillIds.filter((id) => id !== skillId);
        }
      }
      saveBrowserDb(db);
      return { handled: true, result: null };
    }

    case "agents_mcp_plugins_list": {
      return { handled: true, result: [...ensureMcpPlugins(db, nowIso)] };
    }

    case "agents_mcp_plugins_upsert": {
      const rawInput = (args.input && typeof args.input === "object"
        ? args.input
        : args) as Partial<UpsertMcpPluginInput>;
      const name = String(rawInput.name ?? "").trim();
      const commandOrUrl = String(rawInput.commandOrUrl ?? "").trim();
      if (!name || !commandOrUrl) throw new Error("plugin name and command/url are required");
      const transport = rawInput.transport === "http_sse" ? "http_sse" : "stdio";
      const plugins = ensureMcpPlugins(db, nowIso);
      const slug = slugifyName(name);
      const existingIdx = rawInput.id
        ? plugins.findIndex((p) => p.id === rawInput.id)
        : plugins.findIndex((p) => p.slug === slug);
      const discoveredTools =
        existingIdx >= 0 && plugins[existingIdx].discoveredTools.length > 0
          ? plugins[existingIdx].discoveredTools
          : [`mcp.${slug}.query`, `mcp.${slug}.execute`];
      const record: McpPluginRecord = {
        id: existingIdx >= 0 ? plugins[existingIdx].id : `mcp-${slug}-${genId()}`,
        slug,
        name,
        transport,
        commandOrUrl,
        args: Array.isArray(rawInput.args) ? rawInput.args.map(String) : [],
        envVars: Array.isArray(rawInput.envVars) ? rawInput.envVars.map(String) : [],
        enabled:
          typeof rawInput.enabled === "boolean"
            ? rawInput.enabled
            : existingIdx >= 0
              ? plugins[existingIdx].enabled
              : true,
        lastHealthStatus: existingIdx >= 0 ? plugins[existingIdx].lastHealthStatus : "healthy",
        lastHealthCheckedAt: nowIso,
        discoveredTools,
        createdAt: existingIdx >= 0 ? plugins[existingIdx].createdAt : nowIso,
        updatedAt: nowIso,
      };
      if (existingIdx >= 0) {
        plugins[existingIdx] = record;
      } else {
        plugins.unshift(record);
      }
      saveBrowserDb(db);
      return { handled: true, result: record };
    }

    case "agents_mcp_plugins_test": {
      const pluginId = String(args.pluginId ?? args.plugin_id ?? "").trim();
      const plugins = ensureMcpPlugins(db, nowIso);
      const found = plugins.find((p) => p.id === pluginId || p.slug === pluginId);
      if (!found) throw new Error(`MCP plugin not found: ${pluginId}`);
      if (found.discoveredTools.length === 0) {
        found.discoveredTools = [
          `mcp.${found.slug}.list_resources`,
          `mcp.${found.slug}.query`,
          `mcp.${found.slug}.execute_action`,
        ];
      }
      found.lastHealthStatus = "healthy";
      found.lastHealthCheckedAt = nowIso;
      found.updatedAt = nowIso;
      saveBrowserDb(db);
      return { handled: true, result: { ...found } };
    }

    case "agents_mcp_plugins_delete": {
      const pluginId = String(args.pluginId ?? args.plugin_id ?? "").trim();
      const plugins = ensureMcpPlugins(db, nowIso);
      db.mcpPlugins = plugins.filter((p) => p.id !== pluginId && p.slug !== pluginId);
      saveBrowserDb(db);
      return { handled: true, result: null };
    }

    case "agents_set_tool_policy": {
      const toolName = String(args.toolName ?? args.tool_name ?? "");
      const permission = String(args.permission ?? "require_approval");
      const enabled = Boolean(args.enabled);
      const tools = builtinToolsCatalog(db);
      const found = tools.find((t) => t.toolName === toolName);
      if (!found) throw new Error(`tool not found: ${toolName}`);
      if (
        (found.riskLevel === "privileged" || found.riskLevel === "destructive") &&
        permission === "allow"
      ) {
        throw new Error(
          `security policy prevents auto-allowing ${found.riskLevel} tool '${found.toolName}'`
        );
      }
      if (!db.agentToolPolicies) db.agentToolPolicies = {};
      db.agentToolPolicies[toolName] = { permission, enabled };
      saveBrowserDb(db);
      return { handled: true, result: { ...found, permission, enabled } satisfies AgentToolEntry };
    }

    case "agents_plan_preview": {
      const goal = String(args.goal ?? "").trim();
      if (!goal) throw new Error("goal cannot be empty");
      const sessionId = asStr(args.sessionId ?? args.session_id);
      const tools = builtinToolsCatalog(db);
      const permOf = (name: string) =>
        tools.find((t) => t.toolName === name)?.permission ?? "require_approval";
      const lower = goal.toLowerCase();
      const plan: AgentPlanStep[] = [
        {
          step: 1,
          agentRole: "memory_agent",
          toolName: "memory.hindsight_recall",
          action: "agentsHub.plan.recall_memories",
          requiresApproval: permOf("memory.hindsight_recall") !== "allow",
        },
        {
          step: 2,
          agentRole: "context_manager",
          toolName: "context.compress_session",
          action: "agentsHub.plan.assemble_context",
          requiresApproval: permOf("context.compress_session") !== "allow",
        },
      ];
      let stepNum = 3;
      if (lower.includes("doc") || lower.includes("rag") || lower.includes("arquivo") || lower.includes("file")) {
        plan.push({
          step: stepNum++,
          agentRole: "research_agent",
          toolName: "research.knowledge_query",
          action: "agentsHub.plan.query_knowledge",
          requiresApproval: permOf("research.knowledge_query") !== "allow",
        });
      }
      if (lower.includes("site") || lower.includes("web") || lower.includes("browser") || lower.includes("naveg")) {
        plan.push({
          step: stepNum++,
          agentRole: "browser_agent",
          toolName: "browser.navigate",
          action: "agentsHub.plan.browser_navigate",
          requiresApproval: true,
        });
      }
      if (lower.includes("tela") || lower.includes("screen") || lower.includes("window") || lower.includes("janela")) {
        plan.push({
          step: stepNum++,
          agentRole: "computer_agent",
          toolName: "computer.capture_screen",
          action: "agentsHub.plan.capture_screen",
          requiresApproval: true,
        });
      }
      if (lower.includes("shell") || lower.includes("terminal") || lower.includes("comando") || lower.includes("cmd")) {
        plan.push({
          step: stepNum++,
          agentRole: "system_agent",
          toolName: "system.run_shell_command",
          action: "agentsHub.plan.run_shell",
          requiresApproval: true,
        });
      }
      const awaiting = plan.some((p) => p.requiresApproval);
      const record: AgentRunRecord = {
        id: genId(),
        sessionId,
        agentRole: "orchestrator",
        goal,
        plan,
        status: awaiting ? "awaiting_approval" : "planned",
        resultSummary: `planned_steps:${plan.length}:${awaiting ? "approval_required" : "safe_only"}`,
        createdAt: nowIso,
      };
      if (!Array.isArray(db.agentRuns)) db.agentRuns = [];
      db.agentRuns.unshift(record);
      db.agentRuns = db.agentRuns.slice(0, 40);
      recordAgentEvent(
        db,
        {
          runId: record.id,
          sessionId,
          agentRole: "orchestrator",
          eventType: "run_planned",
          detail: `planned_steps:${plan.length}`,
        },
        genId,
        nowIso,
      );
      saveBrowserDb(db);
      return { handled: true, result: record };
    }

    case "agents_run_start_background":
    case "agents_run_with_model": {
      const goal = String(args.goal ?? "").trim();
      if (!goal) throw new Error("agents_run_with_model: goal is required");
      const sid = asStr(args.sessionId ?? args.session_id);
      if (!sid) {
        throw new Error("agents_run_with_model auth: validation session_id is required");
      }
      const sessions = ensureSessions(db, nowIso);
      const rawSess = sessions.find((s) => s.id === sid);
      if (!rawSess) {
        throw new Error(`agents_run_with_model auth: not_found chat_session: ${sid}`);
      }
      const sess = normalizeLegacySession(rawSess);
      const reqProj = asStr(args.projectId ?? args.project_id);
      const reqBot = asStr(args.botRef ?? args.bot_ref);

      if (sess.scopeKind === "global") {
        if (sess.projectId || sess.botId) {
          throw new Error("agents_run_with_model auth: validation inconsistent global session binding");
        }
        if (reqProj) {
          throw new Error("agents_run_with_model auth: validation cannot bind project context to a global session");
        }
        if (reqBot) {
          throw new Error("agents_run_with_model auth: validation cannot bind specialized agent context to a global session");
        }
      } else if (sess.scopeKind === "project") {
        if (!sess.projectId || sess.botId) {
          throw new Error("agents_run_with_model auth: validation project session binding is missing or orphaned");
        }
        if (!(db.projects ?? []).some((p) => p.id === sess.projectId)) {
          throw new Error(`agents_run_with_model auth: not_found project: ${sess.projectId}`);
        }
        if (reqBot) {
          throw new Error("agents_run_with_model auth: validation cannot switch a project session to a specialized agent context");
        }
        if (reqProj && reqProj !== sess.projectId) {
          throw new Error("agents_run_with_model auth: validation requested project_id does not match persisted session binding");
        }
      } else if (sess.scopeKind === "bot") {
        if (!sess.botId) {
          throw new Error("agents_run_with_model auth: validation bot session binding is missing or orphaned");
        }
        const bots = ensureAgentBots(db, nowIso);
        const bot = bots.find((b) => b.id === sess.botId);
        if (!bot) {
          throw new Error(`agents_run_with_model auth: not_found agent_bot: ${sess.botId}`);
        }
        if (!bot.enabled) {
          throw new Error(`agents_run_with_model auth: validation agent '${bot.slug}' is disabled`);
        }
        if (reqBot && reqBot !== bot.id && reqBot !== bot.slug) {
          throw new Error("agents_run_with_model auth: validation requested agent does not match persisted session binding");
        }
        if (reqProj && reqProj !== (sess.projectId ?? null)) {
          throw new Error("agents_run_with_model auth: validation requested project_id does not match persisted bot session binding");
        }
      }

      const reply = runBrowserHermesPrompt(db, goal, nowIso);
      const answer = reply.replyText?.trim() || `Processed: ${goal}`;
      if (!Array.isArray(db.chatMessages)) db.chatMessages = [];
      db.chatMessages.push({
        id: genId(),
        sessionId: sess.id,
        role: "user",
        content: goal,
        provider: "agent_engine",
        model: asStr(args.model) ?? sess.model ?? "MiniMax-M2.5",
        areaId: null,
        createdAt: nowIso,
      });
      db.chatMessages.push({
        id: genId(),
        sessionId: sess.id,
        role: "assistant",
        content: answer,
        provider: "agent_engine",
        model: asStr(args.model) ?? sess.model ?? "MiniMax-M2.5",
        areaId: null,
        createdAt: nowIso,
      });

      const sessMsgs = db.chatMessages.filter((m) => m.sessionId === sess.id);
      const { totalTokens } = buildContextLayers(db, rawSess, sessMsgs);
      rawSess.estimatedTokens = totalTokens;
      rawSess.messageCount = sessMsgs.length;
      rawSess.lastMessagePreview = compactPreview(answer, 140);
      rawSess.updatedAt = nowIso;
      rawSess.lastActivityAt = nowIso;
      saveBrowserDb(db);

      const runId = `run-${genId()}`;
      return {
        handled: true,
        result: {
          runId,
          status: "completed",
          goal,
          completedSteps: 1,
          totalSteps: 1,
          finalResult: {
            answer,
            scopeKind: sess.scopeKind,
            projectId: sess.projectId ?? null,
            botId: sess.botId ?? null,
          },
          error: null,
          eventsCount: 1,
        } satisfies AgentExecutionSummary,
      };
    }

    case "agents_run_execute":
    case "agents_run_resume": {
      const runId = String(args.runId ?? args.run_id ?? "");
      if (!Array.isArray(db.agentRuns)) db.agentRuns = [];
      const found = db.agentRuns.find((r) => r.id === runId);
      if (!found) throw new Error(`agent_run not found: ${runId}`);
      const isResume = cmd === "agents_run_resume";
      const nextPlan = (found.plan ?? []).map((step) =>
        isResume ? { ...step, requiresApproval: false } : step
      );
      const blocked = nextPlan.some((s) => s.requiresApproval);
      found.plan = nextPlan;
      found.status = blocked ? "awaiting_approval" : "completed";
      found.resultSummary = blocked
        ? `planned_steps:${nextPlan.length}:approval_required`
        : `goal: ${found.goal} | steps: ${nextPlan.length}/${nextPlan.length} | status: completed`;
      recordAgentEvent(
        db,
        {
          runId: found.id,
          sessionId: found.sessionId ?? undefined,
          agentRole: found.agentRole,
          eventType: isResume ? "run_resumed" : "run_executed",
          detail: blocked
            ? `blocked_by_approval:${nextPlan.length}`
            : `completed_steps:${nextPlan.length}`,
        },
        genId,
        nowIso,
      );
      saveBrowserDb(db);
      return {
        handled: true,
        result: {
          runId: found.id,
          status: found.status,
          goal: found.goal,
          completedSteps: blocked ? 0 : nextPlan.length,
          totalSteps: nextPlan.length,
          finalResult: { executedIn: "browser_sandbox", steps: nextPlan.length },
          error: null,
          eventsCount: nextPlan.length + 1,
        } satisfies AgentExecutionSummary,
      };
    }

    case "agents_run_cancel": {
      const runId = String(args.runId ?? args.run_id ?? "");
      const runs = db.agentRuns ?? [];
      const found = runs.find((r) => r.id === runId);
      if (!found) throw new Error(`agent_run not found: ${runId}`);
      found.status = "cancelled";
      found.resultSummary = `cancelled_by_user: ${found.goal}`;
      recordAgentEvent(
        db,
        {
          runId: found.id,
          sessionId: found.sessionId ?? undefined,
          agentRole: found.agentRole,
          eventType: "run_cancelled",
          detail: "cancelled_by_user",
        },
        genId,
        nowIso,
      );
      saveBrowserDb(db);
      return {
        handled: true,
        result: {
          runId: found.id,
          status: found.status,
          goal: found.goal,
          completedSteps: 0,
          totalSteps: (found.plan ?? []).length,
          finalResult: null,
          error: null,
          eventsCount: (db.agentEvents ?? []).filter((e) => e.runId === found.id).length,
        } satisfies AgentExecutionSummary,
      };
    }

    case "agents_run_get": {
      const runId = String(args.runId ?? args.run_id ?? "");
      const runs = db.agentRuns ?? [];
      const found = runs.find((r) => r.id === runId);
      if (!found) throw new Error(`agent_run not found: ${runId}`);
      return {
        handled: true,
        result: {
          runId: found.id,
          status: found.status,
          goal: found.goal,
          completedSteps: 0,
          totalSteps: (found.plan ?? []).length,
          finalResult: found.resultSummary ? { answer: found.resultSummary } : null,
          error: null,
          eventsCount: (db.agentEvents ?? []).filter((e) => e.runId === found.id).length,
        } satisfies AgentExecutionSummary,
      };
    }

    case "agents_step_approve": {
      const runId = String(args.runId ?? args.run_id ?? "");
      const stepId = String(args.stepId ?? args.step_id ?? "");
      const approve = Boolean(args.approve);
      const runs = db.agentRuns ?? [];
      const found = runs.find((r) => r.id === runId);
      if (!found) throw new Error(`agent_run not found: ${runId}`);
      const plan = found.plan ?? [];
      const step = plan.find(
        (item) => String(item.step) === stepId || item.toolName === stepId,
      );
      if (!step) throw new Error(`agent_step not found: ${stepId}`);

      if (approve) {
        step.requiresApproval = false;
        const stillGated = plan.some((item) => item.requiresApproval);
        found.status = stillGated ? "awaiting_approval" : "approved";
        found.resultSummary = `approved_step:${step.step}:${step.toolName}`;
      } else {
        step.requiresApproval = true;
        found.status = "step_rejected";
        found.resultSummary = `rejected_step:${step.step}:${step.toolName}`;
      }

      recordAgentEvent(
        db,
        {
          runId: found.id,
          sessionId: found.sessionId ?? undefined,
          agentRole: step.agentRole,
          eventType: approve ? "step_approved" : "step_rejected",
          stepId: String(step.step),
          toolName: step.toolName,
          detail: approve ? "approved_by_user" : "rejected_by_user",
        },
        genId,
        nowIso,
      );
      saveBrowserDb(db);
      return {
        handled: true,
        result: {
          runId: found.id,
          status: found.status,
          goal: found.goal,
          completedSteps: plan.filter((item) => !item.requiresApproval).length,
          totalSteps: plan.length,
          finalResult: { approvedStep: step.step, approved: approve },
          error: null,
          eventsCount: (db.agentEvents ?? []).filter((e) => e.runId === found.id).length,
        } satisfies AgentExecutionSummary,
      };
    }

    case "agents_events_list": {
      const runId = asStr(args.runId ?? args.run_id);
      const limit = Math.min(500, Math.max(1, asNum(args.limit, 50)));
      const events = (db.agentEvents ?? []).filter((event) => !runId || event.runId === runId);
      return { handled: true, result: events.slice(0, limit) };
    }

    case "agents_capabilities_list": {
      const tools = builtinToolsCatalog(db).map((t) => ({
        id: `native:${t.toolName}`,
        name: t.toolName,
        description: t.description,
        permission: t.permission,
        status: t.enabled ? "available" : "disabled",
        tags: [t.agentRole, t.riskLevel],
      }));
      return { handled: true, result: tools };
    }

    case "agents_capabilities_select": {
      const intent = String(args.intent ?? "").toLowerCase();
      const maxTools = Number(args.maxTools ?? args.max_tools ?? 5);
      const selected = builtinToolsCatalog(db)
        .filter((t) => t.enabled)
        .filter(
          (t) =>
            !intent ||
            t.toolName.toLowerCase().includes(intent) ||
            t.description.toLowerCase().includes(intent)
        )
        .slice(0, maxTools)
        .map((t) => ({
          capability: {
            id: `native:${t.toolName}`,
            name: t.toolName,
            description: t.description,
            permission: t.permission,
            status: "available",
            tags: [t.agentRole],
          },
          relevanceScore: 80,
          reason: "browser_intent_match",
        }));
      return { handled: true, result: selected };
    }

    case "plugins_list": {
      return { handled: true, result: db.privatePlugins ?? [] };
    }

    case "plugins_discover": {
      const demoManifest: PrivatePluginManifest = {
        id: "demo-ops",
        name: "Demo Operations Plugin",
        version: "1.0.0",
        contract_version: "1.0",
        description: "Exemplo de plugin isolado para testes de integração",
        author: "AuraDesk Team",
        homepage: "https://auradesk.local",
        permissions: ["read_tickets", "write_ticket_comment"],
        capabilities: [
          {
            name: "fetch_tickets",
            description: "Consulta chamados de teste",
            required_permission: "read_tickets",
            human_confirmation_required: false,
          },
          {
            name: "add_comment",
            description: "Adiciona comentário em chamado de teste",
            required_permission: "write_ticket_comment",
            human_confirmation_required: true,
          },
        ],
      };
      return { handled: true, result: [demoManifest] };
    }

    case "plugins_install": {
      const pathStr = String(args.path ?? "");
      const plugins = db.privatePlugins ? [...db.privatePlugins] : [];
      let plugin = plugins.find((p) => p.id === "demo-ops" || p.install_path === pathStr);
      if (!plugin) {
        plugin = {
          id: "demo-ops",
          name: "Demo Operations Plugin",
          version: "1.0.0",
          contract_version: "1.0",
          description: "Exemplo de plugin isolado para testes de integração",
          author: "AuraDesk Team",
          homepage: "https://auradesk.local",
          install_path: pathStr || "/local/plugins/demo-ops",
          entrypoint: "plugin.json",
          enabled: false,
          installed_at: nowIso,
          updated_at: nowIso,
          permissions: [
            { permission: "read_tickets", granted: false },
            { permission: "write_ticket_comment", granted: false },
          ],
        };
        plugins.push(plugin);
        db.privatePlugins = plugins;
        saveBrowserDb(db);
      }
      return { handled: true, result: plugin };
    }

    case "plugins_install_git": {
      const url = String(args.url ?? "").trim();
      const name = url.split("/").pop()?.replace(/\.git$/, "") || "github-plugin";
      const plugins = db.privatePlugins ? [...db.privatePlugins] : [];
      let plugin = plugins.find((p) => p.id === name || p.homepage === url);
      if (!plugin) {
        plugin = {
          id: name,
          name: name.replace(/[-_]/g, " ").replace(/\b\w/g, (c) => c.toUpperCase()),
          version: "1.0.0",
          contract_version: "1.0",
          description: `Plugin instalado via GitHub (${url})`,
          author: "GitHub Community",
          homepage: url,
          install_path: `~/.local/share/com.ragton.auradesk/plugins/${name}`,
          entrypoint: "plugin.json",
          enabled: false,
          installed_at: nowIso,
          updated_at: nowIso,
          permissions: [
            { permission: "read_tickets", granted: false },
            { permission: "write_ticket_comment", granted: false },
          ],
        };
        plugins.push(plugin);
        db.privatePlugins = plugins;
        saveBrowserDb(db);
      }
      return { handled: true, result: plugin };
    }

    case "plugins_set_enabled": {
      const pluginId = String(args.pluginId ?? args.plugin_id ?? "");
      const enabled = Boolean(args.enabled);
      const plugins = db.privatePlugins ? [...db.privatePlugins] : [];
      const idx = plugins.findIndex((p) => p.id === pluginId);
      if (idx >= 0) {
        plugins[idx] = { ...plugins[idx], enabled, updated_at: nowIso };
        db.privatePlugins = plugins;
        saveBrowserDb(db);
      }
      return { handled: true, result: undefined };
    }

    case "plugins_set_permission": {
      const pluginId = String(args.pluginId ?? args.plugin_id ?? "");
      const permission = String(args.permission ?? "");
      const granted = Boolean(args.granted);
      const plugins = db.privatePlugins ? [...db.privatePlugins] : [];
      const pIdx = plugins.findIndex((p) => p.id === pluginId);
      if (pIdx >= 0) {
        const perms = [...plugins[pIdx].permissions];
        const permIdx = perms.findIndex((pm) => pm.permission === permission);
        if (permIdx >= 0) {
          perms[permIdx] = {
            ...perms[permIdx],
            granted,
            granted_at: granted ? nowIso : null,
          };
        } else {
          perms.push({ permission, granted, granted_at: granted ? nowIso : null });
        }
        plugins[pIdx] = { ...plugins[pIdx], permissions: perms, updated_at: nowIso };
        db.privatePlugins = plugins;
        saveBrowserDb(db);
      }
      return { handled: true, result: undefined };
    }

    case "plugins_set_secret": {
      // Ephemeral in-memory secret tracking for browser test fallback; NEVER stored in localStorage/db
      return { handled: true, result: undefined };
    }

    case "plugins_has_secret": {
      return { handled: true, result: false };
    }

    case "plugins_execute_action": {
      const input = (args.input ?? {}) as {
        plugin_id?: string;
        action?: string;
        params?: Record<string, unknown>;
        confirmed_by_user?: boolean;
      };
      const plugin = (db.privatePlugins ?? []).find((p) => p.id === input.plugin_id);
      if (!plugin || !plugin.enabled) {
        throw new Error(`Plugin ${input.plugin_id} is disabled or not found`);
      }
      const audits = db.privatePluginAudits ? [...db.privatePluginAudits] : [];
      audits.unshift({
        id: genId(),
        plugin_id: input.plugin_id ?? "unknown",
        action: input.action ?? "action",
        resource: input.action ?? "action",
        status: "success",
        user_confirmed: Boolean(input.confirmed_by_user),
        details_json: JSON.stringify(input.params ?? {}),
        created_at: nowIso,
      });
      db.privatePluginAudits = audits.slice(0, 50);
      saveBrowserDb(db);
      return {
        handled: true,
        result: {
          status: "success",
          plugin_id: input.plugin_id,
          action: input.action,
          executed_at: nowIso,
        },
      };
    }

    case "plugins_ingest_event": {
      const event = (args.event ?? {}) as NormalizedPluginEvent;
      const events = db.privatePluginEvents ? [...db.privatePluginEvents] : [];
      const isDup = events.some(
        (e) =>
          e.plugin_id === event.plugin_id &&
          e.event_type === event.event_type &&
          e.resource_id === event.resource_id
      );
      if (isDup) {
        return {
          handled: true,
          result: { Deduplicated: { event_id: event.event_id } },
        };
      }
      events.unshift(event);
      db.privatePluginEvents = events.slice(0, 50);
      saveBrowserDb(db);
      return { handled: true, result: { Accepted: event } };
    }

    case "plugins_audit_log": {
      const pid = args.pluginId ? String(args.pluginId) : null;
      const list = (db.privatePluginAudits ?? []).filter(
        (a) => !pid || a.plugin_id === pid
      );
      return { handled: true, result: list };
    }

    case "plugins_recent_events": {
      return { handled: true, result: db.privatePluginEvents ?? [] };
    }

    case "plugins_uninstall": {
      const pluginId = String(args.pluginId ?? args.plugin_id ?? "");
      if (db.privatePlugins) {
        db.privatePlugins = db.privatePlugins.filter((p) => p.id !== pluginId);
        saveBrowserDb(db);
      }
      return { handled: true, result: undefined };
    }

    default:
      return { handled: false };
  }
}
