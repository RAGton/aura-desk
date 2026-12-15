import { useEffect, useMemo, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import {
  Archive,
  Bot,
  Brain,
  ChevronDown,
  ChevronRight,
  ExternalLink,
  Folder,
  FolderOpen,
  FolderPlus,
  MessageSquare,
  MoreHorizontal,
  Pencil,
  Plus,
  Search,
  SquarePen,
  Trash2,
  X,
} from "lucide-react";

import type {
  AgentBotRecord,
  ChatSession,
  CreateSessionInput,
} from "../../lib/auraTypes";
import type { Project } from "../../lib/ipc";
import { Button, Input, Popover } from "../../components/ui";
import {
  slugifyBankId,
  type AuraChatProject,
  type AuraChatProjectsState,
} from "./auraChatProjects";

export type SidebarBankMode = "none" | "existing" | "create";
export type SidebarCategoryTab = "all" | "common" | "projects" | "agents";

export interface CreateProjectPayload {
  name: string;
  contextNote: string;
  bankMode: SidebarBankMode;
  bankId: string | null;
}

export interface AuraChatSidebarProps {
  sessions: ChatSession[];
  activeSessionId: string;
  projectsState: AuraChatProjectsState;
  selectedProjectFilter: string | null;
  onSelectProjectFilter: (projectId: string | null) => void;
  availableBanks: string[];
  backendProjects?: Project[];
  backendBots?: AgentBotRecord[];
  creatingSession?: boolean;
  onSelectSession: (sessionId: string) => void;
  onNewChat: (projectIdOverride?: string | null) => void;
  onNewBoundSession?: (input: CreateSessionInput) => void;
  onCreateProject: (payload: CreateProjectPayload) => Promise<void>;
  onDeleteProject: (projectId: string) => void;
  onAssignSessionProject: (sessionId: string, projectId: string | null) => void;
  onRenameSession?: (sessionId: string, newTitle: string) => Promise<void> | void;
  onArchiveSession?: (sessionId: string) => Promise<void> | void;
  onOpenSessions?: () => void;
  onOpenBank?: (bankId: string) => void;
  onClose?: () => void;
  surfaceClassName?: string;
  borderClassName?: string;
}

const EXPANDED_PROJECTS_STORAGE_KEY = "auradesk_expanded_projects_v1";

function loadExpandedProjects(): Record<string, boolean> {
  if (typeof window === "undefined") return {};
  try {
    const raw = window.localStorage.getItem(EXPANDED_PROJECTS_STORAGE_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" ? (parsed as Record<string, boolean>) : {};
  } catch {
    return {};
  }
}

export function AuraChatSidebar({
  sessions,
  activeSessionId,
  projectsState,
  selectedProjectFilter,
  onSelectProjectFilter,
  availableBanks,
  backendProjects = [],
  backendBots = [],
  creatingSession = false,
  onSelectSession,
  onNewChat,
  onNewBoundSession,
  onCreateProject,
  onDeleteProject,
  onAssignSessionProject,
  onRenameSession,
  onArchiveSession,
  onOpenSessions,
  onOpenBank,
  onClose,
  surfaceClassName,
  borderClassName,
}: AuraChatSidebarProps) {
  const { t } = useTranslation();
  const [search, setSearch] = useState("");
  const [categoryTab, setCategoryTab] = useState<SidebarCategoryTab>("all");
  const [newProjOpen, setNewProjOpen] = useState(false);
  const [projName, setProjName] = useState("");
  const [projContext, setProjContext] = useState("");
  const [bankMode, setBankMode] = useState<SidebarBankMode>("create");
  const [selectedExistingBank, setSelectedExistingBank] = useState<string>(
    () => availableBanks[0] ?? "aura-main"
  );
  const [customBankId, setCustomBankId] = useState("");
  const [bankIdEdited, setBankIdEdited] = useState(false);
  const [savingProject, setSavingProject] = useState(false);
  const [menuSessionId, setMenuSessionId] = useState<string | null>(null);
  const [editingSessionId, setEditingSessionId] = useState<string | null>(null);
  const [editingTitle, setEditingTitle] = useState("");
  const [expandedProjects, setExpandedProjects] = useState<Record<string, boolean>>(() =>
    loadExpandedProjects()
  );

  useEffect(() => {
    if (typeof window === "undefined") return;
    try {
      window.localStorage.setItem(
        EXPANDED_PROJECTS_STORAGE_KEY,
        JSON.stringify(expandedProjects)
      );
    } catch {
      // ignore storage quota errors
    }
  }, [expandedProjects]);

  const toggleProjectExpanded = (key: string, currentExpanded: boolean) => {
    setExpandedProjects((prev) => ({
      ...prev,
      [key]: !currentExpanded,
    }));
  };

  const projectMap = useMemo(() => {
    const map = new Map<string, AuraChatProject>();
    for (const p of projectsState.projects) {
      map.set(p.id, p);
    }
    return map;
  }, [projectsState.projects]);

  const countsByProject = useMemo(() => {
    const counts = new Map<string, number>();
    let generalCount = 0;
    let projectSessionsCount = 0;
    let agentSessionsCount = 0;
    for (const s of sessions) {
      const pid = projectsState.sessionProjectMap[s.id];
      const hasLocalProj = Boolean(pid && projectMap.has(pid));
      if (hasLocalProj) {
        counts.set(pid, (counts.get(pid) ?? 0) + 1);
      }
      if (s.scopeKind === "bot") {
        agentSessionsCount += 1;
      } else if (s.scopeKind === "project" || hasLocalProj) {
        projectSessionsCount += 1;
      } else {
        generalCount += 1;
      }
    }
    return { counts, generalCount, projectSessionsCount, agentSessionsCount };
  }, [projectMap, projectsState.sessionProjectMap, sessions]);

  const {
    sortedSessions,
    sessionsByBackendProject,
    sessionsByLocalProject,
    filteredSessions,
  } = useMemo(() => {
    const needle = search.trim().toLowerCase();
    const matchesSearch = (s: ChatSession) => {
      if (!needle) return true;
      const resolvedTitle = t(s.title, { defaultValue: s.title }).toLowerCase();
      const preview = (s.lastMessagePreview ?? "").toLowerCase();
      return resolvedTitle.includes(needle) || preview.includes(needle);
    };

    const sorted = [...sessions].sort((a, b) =>
      (b.lastActivityAt || b.updatedAt || "").localeCompare(
        a.lastActivityAt || a.updatedAt || ""
      )
    );

    const byBackend = new Map<string, ChatSession[]>();
    const byLocal = new Map<string, ChatSession[]>();

    for (const s of sorted) {
      if (!matchesSearch(s)) continue;
      if (s.scopeKind === "project" && s.projectId) {
        const list = byBackend.get(s.projectId) ?? [];
        list.push(s);
        byBackend.set(s.projectId, list);
        continue;
      }
      if (s.scopeKind !== "bot") {
        const assignedPid = projectsState.sessionProjectMap[s.id];
        if (assignedPid && projectMap.has(assignedPid)) {
          const list = byLocal.get(assignedPid) ?? [];
          list.push(s);
          byLocal.set(assignedPid, list);
        }
      }
    }

    const filtered = sorted.filter((s) => {
      const assignedPid = projectsState.sessionProjectMap[s.id];
      const hasLocalProj = Boolean(assignedPid && projectMap.has(assignedPid));
      const isBot = s.scopeKind === "bot";
      const isProj = s.scopeKind === "project" || hasLocalProj;

      if (selectedProjectFilter === "general" || categoryTab === "common") {
        if (isBot || isProj) return false;
      } else if (selectedProjectFilter) {
        if (assignedPid !== selectedProjectFilter && s.projectId !== selectedProjectFilter) {
          return false;
        }
      } else if (categoryTab === "projects") {
        if (!isProj) return false;
      } else if (categoryTab === "agents") {
        if (!isBot) return false;
      }

      return matchesSearch(s);
    });

    return {
      sortedSessions: sorted,
      sessionsByBackendProject: byBackend,
      sessionsByLocalProject: byLocal,
      filteredSessions: filtered,
    };
  }, [
    categoryTab,
    projectMap,
    projectsState.sessionProjectMap,
    search,
    selectedProjectFilter,
    sessions,
    t,
  ]);

  const showProjectTree = categoryTab === "all" || categoryTab === "projects";
  const needle = search.trim().toLowerCase();

  const isBackendProjExpanded = (projId: string, projSessions: ChatSession[]): boolean => {
    const key = `backend:${projId}`;
    if (key in expandedProjects) return Boolean(expandedProjects[key]);
    if (selectedProjectFilter === projId) return true;
    if (projSessions.some((s) => s.id === activeSessionId)) return true;
    if (needle && projSessions.length > 0) return true;
    return false;
  };

  const isLocalProjExpanded = (projId: string, projSessions: ChatSession[]): boolean => {
    const key = `local:${projId}`;
    if (key in expandedProjects) return Boolean(expandedProjects[key]);
    if (selectedProjectFilter === projId) return true;
    if (projSessions.some((s) => s.id === activeSessionId)) return true;
    if (needle && projSessions.length > 0) return true;
    return false;
  };

  const renderedInTreeSessionIds = useMemo(() => {
    const ids = new Set<string>();
    if (!showProjectTree) return ids;
    for (const proj of backendProjects) {
      const list = sessionsByBackendProject.get(proj.id) ?? [];
      if (isBackendProjExpanded(proj.id, list)) {
        for (const s of list) ids.add(s.id);
      }
    }
    for (const proj of projectsState.projects) {
      const list = sessionsByLocalProject.get(proj.id) ?? [];
      if (isLocalProjExpanded(proj.id, list)) {
        for (const s of list) ids.add(s.id);
      }
    }
    return ids;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    activeSessionId,
    backendProjects,
    expandedProjects,
    needle,
    projectsState.projects,
    selectedProjectFilter,
    sessionsByBackendProject,
    sessionsByLocalProject,
    showProjectTree,
  ]);

  const flatSessions = useMemo(
    () => filteredSessions.filter((s) => !renderedInTreeSessionIds.has(s.id)),
    [filteredSessions, renderedInTreeSessionIds]
  );

  void sortedSessions;

  const handleProjNameChange = (value: string) => {
    setProjName(value);
    if (!bankIdEdited) {
      setCustomBankId(slugifyBankId(value));
    }
  };

  const resetProjectForm = () => {
    setNewProjOpen(false);
    setProjName("");
    setProjContext("");
    setBankMode("create");
    setCustomBankId("");
    setBankIdEdited(false);
  };

  const handleSubmitProject = async (e: FormEvent) => {
    e.preventDefault();
    const cleanName = projName.trim();
    if (!cleanName || savingProject) return;

    let resolvedBankId: string | null = null;
    if (bankMode === "existing") {
      resolvedBankId = selectedExistingBank || availableBanks[0] || null;
    } else if (bankMode === "create") {
      resolvedBankId = slugifyBankId(customBankId || cleanName) || null;
    }

    setSavingProject(true);
    try {
      await onCreateProject({
        name: cleanName,
        contextNote: projContext.trim(),
        bankMode,
        bankId: resolvedBankId,
      });
      resetProjectForm();
    } finally {
      setSavingProject(false);
    }
  };

  const activeTargetProjectForNewChat =
    selectedProjectFilter && selectedProjectFilter !== "general"
      ? selectedProjectFilter
      : null;

  const renderSessionRow = (session: ChatSession, opts?: { nested?: boolean }) => {
    const isActive = session.id === activeSessionId;
    const isBound = session.scopeKind === "project" || session.scopeKind === "bot";
    const assignedPid = projectsState.sessionProjectMap[session.id] ?? "";
    const assignedProject = assignedPid ? projectMap.get(assignedPid) : undefined;
    const boundBackendProj = session.projectId
      ? backendProjects.find((p) => p.id === session.projectId)
      : undefined;
    const boundBackendBot = session.botId
      ? backendBots.find((b) => b.id === session.botId)
      : undefined;
    const boundSubtitle = opts?.nested
      ? session.lastMessagePreview || null
      : session.scopeKind === "bot"
        ? `bot: ${
            boundBackendBot
              ? t(boundBackendBot.name, { defaultValue: boundBackendBot.name })
              : session.botId ?? ""
          }`
        : session.scopeKind === "project"
          ? `project: ${boundBackendProj?.name ?? session.projectId ?? ""}`
          : null;
    const label = t(session.title, { defaultValue: session.title });
    const isEditing = editingSessionId === session.id;

    return (
      <div
        key={session.id}
        className={`group flex items-center gap-1 rounded-lg border-l-2 px-2 py-1.5 transition-colors ${
          isActive
            ? "border-sky-400 bg-sky-500/20 text-white ring-1 ring-sky-400/25"
            : "border-transparent text-slate-300 hover:bg-slate-800/60"
        }`}
      >
        {isEditing ? (
          <form
            className="flex-1 min-w-0 flex items-center gap-1"
            onSubmit={(e) => {
              e.preventDefault();
              const trimmed = editingTitle.trim();
              setEditingSessionId(null);
              if (trimmed && trimmed !== label) {
                void onRenameSession?.(session.id, trimmed);
              }
            }}
          >
            <input
              type="text"
              autoFocus
              data-testid={`aura-session-rename-input-${session.id}`}
              value={editingTitle}
              onChange={(e) => setEditingTitle(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  setEditingSessionId(null);
                }
              }}
              onBlur={() => setEditingSessionId(null)}
              placeholder={t("hermes.sidebar.renamePlaceholder")}
              aria-label={t("hermes.sidebar.renamePlaceholder")}
              className="w-full h-6 rounded border border-sky-400/50 bg-slate-950 px-1.5 text-[11px] text-slate-100 focus:outline-none"
            />
          </form>
        ) : (
          <button
            type="button"
            data-testid={`aura-sidebar-session-${session.id}`}
            onClick={() => onSelectSession(session.id)}
            className="flex-1 min-w-0 text-left space-y-0.5 cursor-pointer"
          >
            <div className="flex items-center gap-1.5 min-w-0">
              {session.scopeKind === "bot" ? (
                <Bot className="h-3 w-3 shrink-0 text-cyan-400" aria-hidden="true" />
              ) : session.scopeKind === "project" || assignedProject ? (
                <Folder className="h-3 w-3 shrink-0 text-emerald-400" aria-hidden="true" />
              ) : (
                <MessageSquare className="h-3 w-3 shrink-0 text-slate-400" aria-hidden="true" />
              )}
              <span className="truncate text-[11px] font-medium">{label}</span>
            </div>
            {(boundSubtitle || !opts?.nested) && (
              <div className="truncate text-[10px] text-slate-400 pl-[18px]">
                {boundSubtitle
                  ? boundSubtitle
                  : assignedProject
                    ? `${t("hermes.sidebar.projectBadge")}: ${assignedProject.name}${
                        assignedProject.bankId ? ` · ${assignedProject.bankId}` : ""
                      }`
                    : session.lastMessagePreview || t("hermes.sidebar.commonBadge")}
              </div>
            )}
          </button>
        )}

        {!isBound && projectsState.projects.length > 0 && !isEditing && (
          <div
            className="relative inline-flex h-5 w-5 shrink-0 items-center justify-center rounded opacity-45 group-hover:opacity-100 focus-within:opacity-100 hover:bg-slate-800/80 text-slate-400 hover:text-sky-300 transition-opacity"
            title={t("hermes.sidebar.moveToProject")}
          >
            <Folder className="h-3 w-3 pointer-events-none" aria-hidden="true" />
            <select
              value={assignedProject ? assignedProject.id : ""}
              onChange={(e) =>
                onAssignSessionProject(
                  session.id,
                  e.target.value ? e.target.value : null
                )
              }
              aria-label={t("hermes.sidebar.moveToProject")}
              title={t("hermes.sidebar.moveToProject")}
              className="absolute inset-0 h-full w-full opacity-0 cursor-pointer"
            >
              <option value="" className="bg-slate-950">
                {t("hermes.sidebar.generalContext")}
              </option>
              {projectsState.projects.map((p) => (
                <option key={p.id} value={p.id} className="bg-slate-950">
                  {p.name}
                </option>
              ))}
            </select>
          </div>
        )}

        {(onRenameSession || onArchiveSession) && !isEditing && (
          <Popover
            open={menuSessionId === session.id}
            onOpenChange={(open) => setMenuSessionId(open ? session.id : null)}
            side="bottom"
            align="end"
            ariaLabel={t("hermes.sidebar.sessionActions")}
            panelClassName="min-w-[160px] border-sky-400/25 bg-slate-950/95 p-1 flex flex-col gap-0.5"
            trigger={
              <button
                type="button"
                data-testid={`aura-session-menu-${session.id}`}
                onClick={(e) => {
                  e.stopPropagation();
                  setMenuSessionId((prev) => (prev === session.id ? null : session.id));
                }}
                aria-label={t("hermes.sidebar.sessionActions")}
                title={t("hermes.sidebar.sessionActions")}
                className="inline-flex h-5 w-5 shrink-0 items-center justify-center rounded opacity-55 group-hover:opacity-100 focus:opacity-100 hover:bg-slate-800/80 text-slate-400 hover:text-sky-200 transition-opacity cursor-pointer"
              >
                <MoreHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            }
          >
            {onRenameSession && (
              <button
                type="button"
                data-testid={`aura-session-rename-${session.id}`}
                onClick={() => {
                  setMenuSessionId(null);
                  setEditingTitle(label);
                  setEditingSessionId(session.id);
                }}
                className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-[11px] text-slate-200 hover:bg-sky-500/15 hover:text-white cursor-pointer"
              >
                <Pencil className="h-3 w-3 text-sky-400" aria-hidden="true" />
                <span>{t("hermes.sidebar.rename")}</span>
              </button>
            )}
            {onArchiveSession && (
              <button
                type="button"
                data-testid={`aura-session-archive-${session.id}`}
                onClick={() => {
                  setMenuSessionId(null);
                  void onArchiveSession(session.id);
                }}
                className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-[11px] text-slate-300 hover:bg-amber-500/15 hover:text-amber-200 cursor-pointer"
              >
                <Archive className="h-3 w-3 text-amber-400" aria-hidden="true" />
                <span>{t("hermes.sidebar.archive")}</span>
              </button>
            )}
          </Popover>
        )}
      </div>
    );
  };

  return (
    <aside
      data-testid="aura-chat-sidebar"
      aria-label={t("hermes.sidebar.title")}
      className={`flex flex-col w-full h-full min-h-0 border-r select-none ${
        surfaceClassName ?? "bg-slate-950/75"
      } ${borderClassName ?? "border-sky-400/15"}`}
    >
      {/* Top actions: New Chat + close on compact screens */}
      <div className="p-2.5 space-y-2 border-b border-sky-400/15 shrink-0">
        <div className="flex items-center gap-1.5">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={creatingSession}
            data-testid="aura-sidebar-new-chat"
            onClick={() => onNewChat(activeTargetProjectForNewChat)}
            title={t("hermes.newSession")}
            aria-label={t("hermes.newSession")}
            className="flex-1 justify-start h-8 rounded-lg px-2.5 text-xs text-slate-100 hover:bg-sky-500/15 hover:text-sky-100 border border-sky-400/20"
          >
            <SquarePen className="h-3.5 w-3.5 text-sky-400 shrink-0" aria-hidden="true" />
            <span className="truncate">
              {categoryTab === "common"
                ? t("hermes.sidebar.newCommonChat")
                : t("hermes.sidebar.newChat")}
            </span>
          </Button>

          {onClose && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={onClose}
              aria-label={t("compact.close", { defaultValue: "Close" })}
              className="h-8 w-8 p-0 shrink-0 rounded-lg text-slate-400 hover:text-white xl:hidden"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          )}
        </div>

        <div className="relative">
          <Search
            className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 h-3 w-3 text-slate-400"
            aria-hidden="true"
          />
          <input
            type="search"
            data-testid="aura-sidebar-search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("hermes.sidebar.searchPlaceholder")}
            aria-label={t("hermes.sidebar.searchPlaceholder")}
            className="w-full h-7 rounded-lg border border-sky-400/15 bg-slate-900/70 pl-7 pr-2 text-[11px] text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-sky-400/50"
          />
        </div>
      </div>

      {/* Scrollable Projects + Recent Conversations */}
      <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-3">
        {/* Segmented Category Filter Tabs: Todos | Comum | Projetos | Agentes */}
        <div className="grid grid-cols-2 gap-1 rounded-xl bg-slate-900/70 p-1 border border-sky-400/10">
          <button
            type="button"
            data-testid="aura-project-all"
            onClick={() => {
              setCategoryTab("all");
              onSelectProjectFilter(null);
            }}
            className={`flex items-center justify-between gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors cursor-pointer ${
              categoryTab === "all" && selectedProjectFilter === null
                ? "bg-sky-500/20 text-sky-100 ring-1 ring-sky-400/30"
                : "text-slate-300 hover:bg-slate-800/60"
            }`}
          >
            <span className="truncate">{t("hermes.sidebar.tabAll")}</span>
            <span className="text-[10px] text-slate-400 tabular-nums">{sessions.length}</span>
          </button>

          <button
            type="button"
            data-testid="aura-project-general"
            onClick={() => {
              const next = categoryTab === "common" ? "all" : "common";
              setCategoryTab(next);
              onSelectProjectFilter(next === "common" ? "general" : null);
            }}
            className={`flex items-center justify-between gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors cursor-pointer ${
              categoryTab === "common" || selectedProjectFilter === "general"
                ? "bg-emerald-500/20 text-emerald-100 ring-1 ring-emerald-400/30"
                : "text-slate-300 hover:bg-slate-800/60"
            }`}
          >
            <span className="truncate">{t("hermes.sidebar.tabCommon")}</span>
            <span className="text-[10px] text-slate-400 tabular-nums">
              {countsByProject.generalCount}
            </span>
          </button>

          <button
            type="button"
            data-testid="aura-tab-projects"
            onClick={() => {
              const next = categoryTab === "projects" ? "all" : "projects";
              setCategoryTab(next);
              if (next === "projects" && selectedProjectFilter === "general") {
                onSelectProjectFilter(null);
              }
            }}
            className={`flex items-center justify-between gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors cursor-pointer ${
              categoryTab === "projects"
                ? "bg-sky-500/20 text-sky-100 ring-1 ring-sky-400/30"
                : "text-slate-300 hover:bg-slate-800/60"
            }`}
          >
            <span className="truncate">{t("hermes.sidebar.tabProjects")}</span>
            <span className="text-[10px] text-slate-400 tabular-nums">
              {countsByProject.projectSessionsCount}
            </span>
          </button>

          <button
            type="button"
            data-testid="aura-tab-agents"
            onClick={() => {
              setCategoryTab((prev) => (prev === "agents" ? "all" : "agents"));
              onSelectProjectFilter(null);
            }}
            className={`flex items-center justify-between gap-1 rounded-lg px-2 py-1 text-[11px] font-medium transition-colors cursor-pointer ${
              categoryTab === "agents"
                ? "bg-cyan-500/20 text-cyan-100 ring-1 ring-cyan-400/30"
                : "text-slate-300 hover:bg-slate-800/60"
            }`}
          >
            <span className="truncate">{t("hermes.sidebar.tabAgents")}</span>
            <span className="text-[10px] text-slate-400 tabular-nums">
              {countsByProject.agentSessionsCount}
            </span>
          </button>
        </div>

        {/* Projects / Folders Section (shown in Todos and Projetos) */}
        {(categoryTab === "all" || categoryTab === "projects") && (
        <div className="space-y-1.5">
          <div className="flex items-center justify-between px-1">
            <span className="text-[10px] font-semibold uppercase tracking-wide text-slate-500">
              {t("hermes.sidebar.projectsTitle")}
            </span>
            <button
              type="button"
              data-testid="aura-new-project-btn"
              onClick={() => setNewProjOpen((v) => !v)}
              className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] text-sky-300 hover:bg-sky-500/15 transition-colors"
            >
              <FolderPlus className="h-3 w-3" aria-hidden="true" />
              <span>{t("hermes.sidebar.newProject")}</span>
            </button>
          </div>

          {newProjOpen && (
            <form
              data-testid="aura-new-project-form"
              onSubmit={(e) => void handleSubmitProject(e)}
              className="rounded-xl border border-sky-400/25 bg-slate-900/90 p-2 space-y-2"
            >
              <Input
                containerClassName="w-full"
                data-testid="aura-project-name-input"
                value={projName}
                onChange={(e) => handleProjNameChange(e.target.value)}
                placeholder={t("hermes.sidebar.projectNamePlaceholder")}
                aria-label={t("hermes.sidebar.projectNamePlaceholder")}
                className="h-7 px-2 text-xs bg-slate-950/80 border-sky-400/25"
                autoFocus
              />
              <Input
                containerClassName="w-full"
                data-testid="aura-project-context-input"
                value={projContext}
                onChange={(e) => setProjContext(e.target.value)}
                placeholder={t("hermes.sidebar.projectContextPlaceholder")}
                aria-label={t("hermes.sidebar.projectContextPlaceholder")}
                className="h-7 px-2 text-[11px] bg-slate-950/80 border-sky-400/20"
              />

              <div className="space-y-1">
                <label className="block text-[10px] text-slate-400">
                  {t("hermes.sidebar.bankLinkLabel")}
                </label>
                <select
                  data-testid="aura-project-bank-mode"
                  value={bankMode}
                  onChange={(e) => setBankMode(e.target.value as SidebarBankMode)}
                  className="w-full h-7 rounded-lg border border-sky-400/25 bg-slate-950/80 px-2 text-[11px] text-slate-100 focus:outline-none"
                >
                  <option value="create">{t("hermes.sidebar.bankModeCreate")}</option>
                  <option value="existing">{t("hermes.sidebar.bankModeExisting")}</option>
                  <option value="none">{t("hermes.sidebar.bankModeNone")}</option>
                </select>
              </div>

              {bankMode === "existing" && (
                <select
                  data-testid="aura-project-bank-select"
                  value={selectedExistingBank}
                  onChange={(e) => setSelectedExistingBank(e.target.value)}
                  aria-label={t("hermes.sidebar.bankSelectLabel")}
                  className="w-full h-7 rounded-lg border border-sky-400/25 bg-slate-950/80 px-2 text-[11px] text-slate-100 focus:outline-none"
                >
                  {(availableBanks.length > 0 ? availableBanks : ["aura-main"]).map((b) => (
                    <option key={b} value={b}>
                      {b}
                    </option>
                  ))}
                </select>
              )}

              {bankMode === "create" && (
                <Input
                  containerClassName="w-full"
                  data-testid="aura-project-bank-id-input"
                  value={customBankId}
                  onChange={(e) => {
                    setBankIdEdited(true);
                    setCustomBankId(e.target.value);
                  }}
                  placeholder={t("hermes.sidebar.bankIdPlaceholder")}
                  aria-label={t("hermes.sidebar.bankIdPlaceholder")}
                  className="h-7 px-2 text-[11px] font-mono bg-slate-950/80 border-cyan-400/30"
                />
              )}

              <div className="flex items-center justify-end gap-1.5 pt-0.5">
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onClick={resetProjectForm}
                  className="h-6 px-2 text-[11px] text-slate-400"
                >
                  {t("common.cancel", { defaultValue: "Cancel" })}
                </Button>
                <Button
                  type="submit"
                  size="sm"
                  variant="primary"
                  disabled={!projName.trim() || savingProject}
                  data-testid="aura-project-create-submit"
                  className="h-6 px-2.5 text-[11px]"
                >
                  {t("hermes.sidebar.createProject")}
                </Button>
              </div>
            </form>
          )}

          {projectsState.projects.length === 0 ? (
            <p className="px-2 py-1 text-[10px] text-slate-500">
              {t("hermes.sidebar.noProjects")}
            </p>
          ) : (
            <div className="space-y-1">
              {projectsState.projects.map((proj) => {
                const isSelected = selectedProjectFilter === proj.id;
                const projSessions = sessionsByLocalProject.get(proj.id) ?? [];
                const isExpanded = isLocalProjExpanded(proj.id, projSessions);
                const count = countsByProject.counts.get(proj.id) ?? 0;
                return (
                  <div key={proj.id} className="space-y-0.5">
                    <div
                      className={`group flex items-center gap-1 rounded-lg px-1 py-1 transition-colors ${
                        isSelected ? "bg-sky-500/20 text-sky-100" : "text-slate-300 hover:bg-slate-800/60"
                      }`}
                    >
                      <button
                        type="button"
                        data-testid={`aura-local-project-toggle-${proj.id}`}
                        aria-expanded={isExpanded}
                        aria-label={
                          isExpanded
                            ? t("hermes.sidebar.collapseProject")
                            : t("hermes.sidebar.expandProject")
                        }
                        onClick={() => toggleProjectExpanded(`local:${proj.id}`, isExpanded)}
                        className="p-0.5 rounded text-slate-400 hover:text-sky-200 shrink-0 cursor-pointer"
                      >
                        {isExpanded ? (
                          <ChevronDown className="h-3 w-3" aria-hidden="true" />
                        ) : (
                          <ChevronRight className="h-3 w-3" aria-hidden="true" />
                        )}
                      </button>

                      <button
                        type="button"
                        data-testid={`aura-project-item-${proj.id}`}
                        onClick={() => {
                          onSelectProjectFilter(isSelected ? null : proj.id);
                          if (!isExpanded) {
                            setExpandedProjects((prev) => ({ ...prev, [`local:${proj.id}`]: true }));
                          }
                        }}
                        className="flex-1 min-w-0 flex items-center gap-1.5 text-left text-[11px] cursor-pointer"
                      >
                        {isSelected || isExpanded ? (
                          <FolderOpen className="h-3.5 w-3.5 text-sky-300 shrink-0" aria-hidden="true" />
                        ) : (
                          <Folder className="h-3.5 w-3.5 text-slate-400 shrink-0" aria-hidden="true" />
                        )}
                        <span className="truncate flex-1 font-medium">{proj.name}</span>
                        <span className="text-[10px] text-slate-400 tabular-nums shrink-0">
                          {count}
                        </span>
                      </button>

                      {proj.bankId && (
                        <button
                          type="button"
                          onClick={() => onOpenBank?.(proj.bankId!)}
                          title={t("hermes.station.memoryBankTag", { bank: proj.bankId })}
                          aria-label={t("hermes.station.memoryBankTag", { bank: proj.bankId })}
                          className="inline-flex items-center gap-1 max-w-[78px] rounded-full border border-cyan-400/25 px-1.5 py-0.5 text-[9px] text-cyan-200 bg-cyan-500/10 hover:bg-cyan-500/25 shrink-0"
                        >
                          <Brain className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
                          <span className="truncate font-mono">{proj.bankId}</span>
                        </button>
                      )}

                      <button
                        type="button"
                        onClick={() => onNewChat(proj.id)}
                        title={t("hermes.sidebar.newChatInProject", { name: proj.name })}
                        aria-label={t("hermes.sidebar.newChatInProject", { name: proj.name })}
                        className="opacity-0 group-hover:opacity-100 focus:opacity-100 p-0.5 rounded text-slate-400 hover:text-sky-200 transition-opacity shrink-0"
                      >
                        <Plus className="h-3 w-3" aria-hidden="true" />
                      </button>

                      <button
                        type="button"
                        onClick={() => onDeleteProject(proj.id)}
                        title={t("hermes.sidebar.deleteProject")}
                        aria-label={t("hermes.sidebar.deleteProject")}
                        className="opacity-0 group-hover:opacity-100 focus:opacity-100 p-0.5 rounded text-slate-500 hover:text-rose-300 transition-opacity shrink-0"
                      >
                        <Trash2 className="h-3 w-3" aria-hidden="true" />
                      </button>
                    </div>

                    {isExpanded && (
                      <div className="pl-2.5 ml-2.5 border-l border-sky-400/15 space-y-0.5 py-0.5">
                        {projSessions.length === 0 ? (
                          <p className="px-2 py-1 text-[10px] text-slate-500">
                            {t("hermes.sidebar.projectChatsEmpty")}
                          </p>
                        ) : (
                          projSessions.map((s) => renderSessionRow(s, { nested: true }))
                        )}
                        <button
                          type="button"
                          disabled={creatingSession}
                          onClick={() => onNewChat(proj.id)}
                          className="w-full flex items-center gap-1.5 rounded-lg px-2 py-1 text-[10px] text-sky-300/85 hover:bg-sky-500/10 hover:text-sky-200 transition-colors cursor-pointer"
                        >
                          <Plus className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
                          <span>{t("hermes.sidebar.newChatShort")}</span>
                        </button>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
        )}

        {/* Backend Persisted Projects & Agents (4E-D authoritative bindings) */}
        {((categoryTab === "all" || categoryTab === "projects") && backendProjects.length > 0 ||
          (categoryTab === "all" || categoryTab === "agents") && backendBots.length > 0) &&
          onNewBoundSession && (
          <div className="space-y-1.5 border-t border-sky-400/10 pt-2">
            {(categoryTab === "all" || categoryTab === "projects") && backendProjects.length > 0 && (
              <div className="space-y-1">
                <div className="px-1 text-[10px] font-semibold uppercase tracking-wide text-slate-500">
                  {t("hermes.sidebar.persistedProjects", { defaultValue: "Workspaces" })}
                </div>
                {backendProjects.map((proj) => {
                  const projSessions = sessionsByBackendProject.get(proj.id) ?? [];
                  const isExpanded = isBackendProjExpanded(proj.id, projSessions);
                  return (
                    <div
                      key={proj.id}
                      data-testid={`aura-backend-project-node-${proj.id}`}
                      className="space-y-0.5"
                    >
                      <div className="group flex items-center gap-1 rounded-lg px-1 py-1 text-slate-300 hover:bg-slate-800/60 transition-colors">
                        <button
                          type="button"
                          data-testid={`aura-project-toggle-${proj.id}`}
                          aria-expanded={isExpanded}
                          aria-label={
                            isExpanded
                              ? t("hermes.sidebar.collapseProject")
                              : t("hermes.sidebar.expandProject")
                          }
                          onClick={() => toggleProjectExpanded(`backend:${proj.id}`, isExpanded)}
                          className="p-0.5 rounded text-slate-400 hover:text-sky-200 shrink-0 cursor-pointer"
                        >
                          {isExpanded ? (
                            <ChevronDown className="h-3 w-3" aria-hidden="true" />
                          ) : (
                            <ChevronRight className="h-3 w-3" aria-hidden="true" />
                          )}
                        </button>

                        <button
                          type="button"
                          onClick={() => toggleProjectExpanded(`backend:${proj.id}`, isExpanded)}
                          className="flex-1 min-w-0 flex items-center gap-1.5 text-left text-[11px] cursor-pointer"
                        >
                          {isExpanded ? (
                            <FolderOpen className="h-3.5 w-3.5 shrink-0 text-sky-400" aria-hidden="true" />
                          ) : (
                            <Folder className="h-3.5 w-3.5 shrink-0 text-sky-400" aria-hidden="true" />
                          )}
                          <span className="truncate flex-1 font-medium">{proj.name}</span>
                          <span className="text-[10px] text-slate-400 tabular-nums shrink-0">
                            {projSessions.length}
                          </span>
                        </button>

                        <button
                          type="button"
                          disabled={creatingSession}
                          data-testid={`aura-new-project-session-${proj.id}`}
                          aria-label={t("hermes.sidebar.newChatInProject", { name: proj.name })}
                          title={t("hermes.sidebar.newChatInProject", { name: proj.name })}
                          onClick={() => {
                            setExpandedProjects((prev) => ({
                              ...prev,
                              [`backend:${proj.id}`]: true,
                            }));
                            onNewBoundSession({ projectId: proj.id, title: proj.name });
                          }}
                          className="p-0.5 rounded text-sky-400 hover:bg-sky-500/15 hover:text-sky-200 transition-colors shrink-0 cursor-pointer"
                        >
                          <Plus className="h-3 w-3" aria-hidden="true" />
                        </button>
                      </div>

                      {isExpanded && (
                        <div className="pl-2.5 ml-2.5 border-l border-sky-400/15 space-y-0.5 py-0.5">
                          <div
                            title={`project:${proj.id}`}
                            className="px-2 py-0.5 text-[9px] text-cyan-300/70 font-mono truncate"
                          >
                            {t("hermes.sidebar.sharedContextHint")} · project:{proj.id.slice(0, 8)}
                          </div>
                          {projSessions.length === 0 ? (
                            <p className="px-2 py-1 text-[10px] text-slate-500">
                              {t("hermes.sidebar.projectChatsEmpty")}
                            </p>
                          ) : (
                            projSessions.map((s) => renderSessionRow(s, { nested: true }))
                          )}
                          <button
                            type="button"
                            disabled={creatingSession}
                            data-testid={`aura-project-inline-new-chat-${proj.id}`}
                            onClick={() =>
                              onNewBoundSession({ projectId: proj.id, title: proj.name })
                            }
                            className="w-full flex items-center gap-1.5 rounded-lg px-2 py-1 text-[10px] text-sky-300/85 hover:bg-sky-500/10 hover:text-sky-200 transition-colors cursor-pointer"
                          >
                            <Plus className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
                            <span>{t("hermes.sidebar.newChatShort")}</span>
                          </button>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}

            {(categoryTab === "all" || categoryTab === "agents") && backendBots.length > 0 && (
              <div className="space-y-0.5">
                <div className="px-1 text-[10px] font-semibold uppercase tracking-wide text-slate-500">
                  {t("hermes.sidebar.agents", { defaultValue: "Agents" })}
                </div>
                {backendBots.map((bot) => (
                  <button
                    key={bot.id}
                    type="button"
                    disabled={creatingSession}
                    data-testid={`aura-new-bot-session-${bot.slug}`}
                    onClick={() =>
                      onNewBoundSession({
                        botRef: bot.id,
                        title: t(bot.name, { defaultValue: bot.name }),
                      })
                    }
                    className="w-full flex items-center justify-between gap-1.5 rounded-lg px-2 py-1 text-left text-[11px] text-slate-300 hover:bg-cyan-500/15 hover:text-cyan-100 transition-colors"
                  >
                    <span className="inline-flex items-center gap-1.5 min-w-0">
                      <Bot className="h-3 w-3 shrink-0 text-cyan-400" aria-hidden="true" />
                      <span className="truncate">{t(bot.name, { defaultValue: bot.name })}</span>
                    </span>
                    <Plus className="h-3 w-3 shrink-0 text-cyan-400" aria-hidden="true" />
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        {/* Recent / Unnested Conversations */}
        {(categoryTab !== "projects" || flatSessions.length > 0) && (
          <div className="space-y-1">
            <div className="px-1 text-[10px] font-semibold uppercase tracking-wide text-slate-500">
              {t("hermes.sidebar.recentsTitle")}
            </div>

            {flatSessions.length === 0 ? (
              <p className="px-2 py-2 text-[11px] text-slate-500">
                {t("hermes.sidebar.noChats")}
              </p>
            ) : (
              <div className="space-y-0.5">
                {flatSessions.map((session) => renderSessionRow(session))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* Footer link to full Sessions & Context Center */}
      {onOpenSessions && (
        <div className="p-2 border-t border-sky-400/15 shrink-0">
          <button
            type="button"
            onClick={onOpenSessions}
            className="w-full inline-flex items-center justify-center gap-1.5 rounded-lg px-2 py-1.5 text-[11px] text-slate-300 hover:bg-slate-800/70 hover:text-white transition-colors"
          >
            <ExternalLink className="h-3 w-3 text-sky-400" aria-hidden="true" />
            <span>{t("hermes.openSessions")}</span>
          </button>
        </div>
      )}
    </aside>
  );
}
