import { startTransition, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Download,
  RefreshCw,
  X,
} from "lucide-react";

import { AuraSpaceBackdrop } from "../../components/AuraSpaceBackdrop";
import { CommandPalette } from "../../components/CommandPalette";
import { ReminderModal } from "../../components/ReminderModal";
import { Button, Toast } from "../../components/ui";
import { AuraChatPanel } from "../../features/aura-chat/AuraChatPanel";
import { AuraMonitoringPanel } from "../../features/aura-chat/AuraMonitoringPanel";
import {
  aiApi,
  alertsApi,
  dashboardApi,
  desktopApi,
  githubApi,
  isTauriRuntime,
  pomodoroApi,
  projectsApi,
  proposalsApi,
  remindersApi,
  routinesApi,
  sessionsApi,
  settingsApi,
  tasksApi,
  updaterApi,
  type Alert,
  type DailyPlan,
  parseDailyPlanNotes,
  serializeDailyPlanNotes,
  type DashboardSummary,
  type GithubIssueLink,
  type IdleStateSnapshot,
  type PlanState,
  type PomodoroSession,
  type Project,
  type ProposalItem,
  type Reminder,
  type Routine,
  type Task,
  type UpdateStateSnapshot,
} from "../../lib/ipc";
import { useAlertsController } from "../../hooks/useAlertsController";
import { usePomodoroController } from "../../hooks/usePomodoroController";
import { useTasksController } from "../../hooks/useTasksController";
import {
  applyTheme,
  loadVisualPrefs,
  saveVisualPrefs,
  type VisualPrefs,
} from "../../lib/theme";
import { asArray } from "../../lib/utils";
import {
  DEFAULT_LAYOUT,
  DashboardPage,
  type DashboardLayoutState,
} from "../../pages/DashboardPage";
import { KanbanPage } from "../../pages/KanbanPage";
import { PomodoroPage } from "../../pages/PomodoroPage";
import { RemindersPage } from "../../pages/RemindersPage";
import { ReportsPage } from "../../pages/ReportsPage";
import { SettingsPage } from "../../pages/SettingsPage";
import type { SettingsSectionKey } from "../../pages/settings/settingsSchema";
import { SessionsCenterPage } from "../../pages/SessionsCenterPage";
import { HindsightPanelPage } from "../../pages/HindsightPanelPage";
import { LightRagExplorerPage } from "../../pages/LightRagExplorerPage";
import { AgentsHubPage } from "../../pages/AgentsHubPage";

import {
  initialTabFromLocation,
  tabToPath,
  type TabKey,
} from "./navigation";
import { SidebarNav, type SidebarMode } from "./SidebarNav";
import { TopContextBar } from "./TopContextBar";

const LAYOUT_STORAGE_KEY = "auradesk_dashboard_layout_v1";
const SIDEBAR_MODE_KEY = "auradesk_sidebar_mode_v2";
const LEGACY_SIDEBAR_MODE_KEY = "auradesk_sidebar_mode";

function loadSidebarMode(): SidebarMode {
  try {
    const v2 = localStorage.getItem(SIDEBAR_MODE_KEY);
    if (v2 === "expanded" || v2 === "compact") return v2;
    const legacy = localStorage.getItem(LEGACY_SIDEBAR_MODE_KEY);
    if (legacy === "icons") return "compact";
  } catch {
    // ignore storage errors
  }
  return "expanded";
}

function loadDashboardLayout(): DashboardLayoutState {
  try {
    const raw = localStorage.getItem(LAYOUT_STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<DashboardLayoutState>;
      if (Array.isArray(parsed.widgets) && parsed.widgets.length > 0) {
        return {
          density: parsed.density === "compact" ? "compact" : "comfortable",
          widgets: parsed.widgets,
        };
      }
    }
  } catch {
    // ignore corrupt layout cache
  }
  return DEFAULT_LAYOUT;
}

function formatClock(secs: number): string {
  const m = String(Math.floor(secs / 60)).padStart(2, "0");
  const s = String(secs % 60).padStart(2, "0");
  return `${m}:${s}`;
}

export function AppShell() {
  const { t, i18n } = useTranslation();
  const [activeTab, setActiveTab] = useState<TabKey>(initialTabFromLocation);
  const [selectedNavTab, setSelectedNavTab] = useState<TabKey>(initialTabFromLocation);
  const mainRef = useRef<HTMLElement | null>(null);
  const [activeSessionId, setActiveSessionId] = useState<string>("default");
  const [activeSessionTitle, setActiveSessionTitle] = useState<string | null>(null);
  const [aiProviderLabel, setAiProviderLabel] = useState<string | null>(null);
  const [liveToggleSeq, setLiveToggleSeq] = useState<number>(0);
  const [galaxyFocusMemory, setGalaxyFocusMemory] = useState<{
    bankId: string;
    memoryId: string;
  } | null>(null);
  const [hindsightInitialBank, setHindsightInitialBank] = useState<string | null>(null);
  const [settingsSectionReq, setSettingsSectionReq] = useState<{
    section: SettingsSectionKey;
    seq: number;
  } | null>(null);
  const [currentLang, setCurrentLang] = useState<string>(i18n.language || "pt-BR");
  const [visualPrefs, setVisualPrefs] = useState<VisualPrefs>(loadVisualPrefs);

  // Domain State
  const [summary, setSummary] = useState<DashboardSummary | null>(null);
  const [dailyPlan, setDailyPlan] = useState<DailyPlan | null>(null);
  const [planNotes, setPlanNotes] = useState<string>("");
  const [tasks, setTasks] = useState<Task[]>([]);
  const [projects, setProjects] = useState<Project[]>([]);
  const [routines, setRoutines] = useState<Routine[]>([]);
  const [proposals, setProposals] = useState<ProposalItem[]>([]);
  const [githubLinks, setGithubLinks] = useState<GithubIssueLink[]>([]);
  const [pomoHistory, setPomoHistory] = useState<PomodoroSession[]>([]);
  const [reminders, setReminders] = useState<Reminder[]>([]);
  const [alerts, setAlerts] = useState<Alert[]>([]);
  const [settingsMap, setSettingsMap] = useState<Record<string, unknown>>({});

  const popupAlert = useMemo(() => alerts[0] ?? null, [alerts]);
  // A normal-severity alert must never take over the whole window: the browser
  // build shows the alert as a full-screen overlay, so a routine "focus
  // completed" notification would replace the entire app. Only an urgent
  // alert, or any alert while the screen lock is on, is allowed to block.
  // The remaining alerts stay visible in the nav badge, the dashboard widget
  // and the reminders page.
  const blockingPopupAlert = useMemo(() => {
    if (!popupAlert) return null;
    const blocking = popupAlert.severity === "urgent" || settingsMap["reminders.block_screen"] === true;
    return blocking ? popupAlert : null;
  }, [popupAlert, settingsMap]);

  const [statusBanner, setStatusBanner] = useState<{
    text: string;
    isError?: boolean;
  } | null>(null);
  const [updateState, setUpdateState] = useState<UpdateStateSnapshot | null>(null);
  const [dismissedUpdateBanner, setDismissedUpdateBanner] = useState(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);

  // Sidebar collapse: "expanded" (240px) | "compact" (64px) + mobile drawer
  const [sidebarMode, setSidebarMode] = useState<SidebarMode>(loadSidebarMode);
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);
  const toggleSidebarMode = useCallback(() => {
    setSidebarMode((prev) => {
      const next: SidebarMode = prev === "expanded" ? "compact" : "expanded";
      try {
        localStorage.setItem(SIDEBAR_MODE_KEY, next);
      } catch {
        // ignore storage errors
      }
      return next;
    });
  }, []);

  // Dashboard Customizer State
  const [customizingLayout, setCustomizingLayout] = useState(false);
  const [layout, setLayout] = useState<DashboardLayoutState>(loadDashboardLayout);

  const loadedPlanKeyRef = useRef<string | null>(null);
  const loadedPlanPayloadRef = useRef<string>("");
  const appliedSavedLocaleRef = useRef<boolean>(false);
  const toastTimeoutRef = useRef<number | null>(null);
  const pomodoroSyncRef = useRef<(pomo: PomodoroSession | null) => void>(() => {});
  const mountedRef = useRef<boolean>(true);
  const sessionBootstrappedRef = useRef<boolean>(false);

  // The app always opens on a fresh conversation. The previous one stays in
  // the history and no message is lost. The conversation is created once per
  // launch — not on every render, and not when the user switches tabs.
  useEffect(() => {
    if (sessionBootstrappedRef.current) return;
    sessionBootstrappedRef.current = true;
    let active = true;
    void (async () => {
      try {
        const list = await sessionsApi.list(null, "active");
        const newest = Array.isArray(list) ? list[0] : null;
        // Reusing an empty conversation is the same as creating a new one,
        // and it keeps the history free of abandoned empty entries.
        if (newest && newest.messageCount === 0) {
          if (active) {
            setActiveSessionId(newest.id);
            const rawTitle = newest.title?.trim();
            setActiveSessionTitle(
              !rawTitle || rawTitle === "sessions.untitledSession"
                ? t("sessions.untitledSession")
                : rawTitle
            );
          }
          return;
        }
        const created = await sessionsApi.create(null);
        if (active && created?.id) {
          setActiveSessionId(created.id);
          const rawTitle = created.title?.trim();
          setActiveSessionTitle(
            !rawTitle || rawTitle === "sessions.untitledSession"
              ? t("sessions.untitledSession")
              : rawTitle
          );
        }
      } catch {
        // The backend is unreachable: keep the default session so the chat
        // still opens.
      }
    })();
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!activeSessionId || activeSessionId === "default") {
      setActiveSessionTitle(null);
      return;
    }
    let active = true;
    void sessionsApi
      .list(null, "active")
      .then((list) => {
        if (!active || !Array.isArray(list)) return;
        const found = list.find((s) => s.id === activeSessionId);
        const rawTitle = found?.title?.trim();
        setActiveSessionTitle(
          !rawTitle || rawTitle === "sessions.untitledSession"
            ? t("sessions.untitledSession")
            : rawTitle
        );
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [activeSessionId]);

  useEffect(() => {
    let active = true;
    const refreshProviderStatus = () => {
      void aiApi
        .providerStatus()
        .then((status) => {
          if (!active || !status) return;
          const provider = status.activeProvider?.trim();
          const model = status.model?.trim();
          if (provider && model) {
            setAiProviderLabel(`${provider} · ${model}`);
          } else if (provider || model) {
            setAiProviderLabel(provider || model || null);
          }
        })
        .catch(() => {});
    };
    refreshProviderStatus();
    window.addEventListener("auradesk:provider-changed", refreshProviderStatus);
    return () => {
      active = false;
      window.removeEventListener("auradesk:provider-changed", refreshProviderStatus);
    };
  }, [activeTab]);

  // Settings-derived Pomodoro durations & alert behavior
  const focusMin = Math.max(1, Number(settingsMap["pomodoro.focus_min"] ?? 25) || 25);
  const shortMin = Math.max(1, Number(settingsMap["pomodoro.short_min"] ?? 5) || 5);
  const longMin = Math.max(1, Number(settingsMap["pomodoro.long_min"] ?? 15) || 15);
  const cyclesToLong = Math.max(
    1,
    Number(settingsMap["pomodoro.cycles_to_long"] ?? 4) || 4
  );
  const refreshSec = Math.max(5, Number(settingsMap["dashboard.refresh_sec"] ?? 30) || 30);
  const soundEnabled = settingsMap["reminders.sound"] !== false;
  const blockScreenEnabled = settingsMap["reminders.block_screen"] === true;
  const dndUntil =
    typeof settingsMap["reminders.paused_until"] === "string"
      ? (settingsMap["reminders.paused_until"] as string)
      : null;

  const selectTab = useCallback((tab: TabKey) => {
    setSelectedNavTab(tab);
    startTransition(() => {
      setActiveTab(tab);
    });
    try {
      const target = tabToPath(tab);
      if (window.location.pathname !== target) {
        window.history.pushState({ tab }, "", target);
      }
    } catch {
      // ignore restricted history environments
    }
  }, []);

  const openSettings = useCallback(
    (section: SettingsSectionKey = "general") => {
      setSettingsSectionReq((prev) => ({ section, seq: (prev?.seq ?? 0) + 1 }));
      selectTab("settings");
    },
    [selectTab]
  );

  useEffect(() => {
    const onPopState = () => {
      const next = initialTabFromLocation();
      setSelectedNavTab(next);
      startTransition(() => {
        setActiveTab(next);
      });
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  useEffect(() => {
    if (typeof mainRef.current?.scrollTo === "function") {
      mainRef.current.scrollTo({ top: 0 });
    }
  }, [activeTab]);

  const notify = useCallback((text: string, isError = false) => {
    setStatusBanner({ text, isError });
    if (toastTimeoutRef.current !== null) {
      window.clearTimeout(toastTimeoutRef.current);
    }
    toastTimeoutRef.current = window.setTimeout(() => {
      setStatusBanner(null);
      toastTimeoutRef.current = null;
    }, 3500);
  }, []);

  useEffect(() => {
    return () => {
      if (toastTimeoutRef.current !== null) {
        window.clearTimeout(toastTimeoutRef.current);
      }
    };
  }, []);

  const updateLayout = (next: DashboardLayoutState) => {
    setLayout(next);
    try {
      localStorage.setItem(LAYOUT_STORAGE_KEY, JSON.stringify(next));
    } catch {
      // ignore storage errors
    }
  };

  const refreshAll = useCallback(async () => {
    try {
      const [
        sum,
        plan,
        allTasks,
        pomo,
        pList,
        rems,
        pendingAlerts,
        entries,
        links,
        allProjects,
        allRoutines,
        pendingProposals,
      ] = await Promise.all([
        dashboardApi.summary(),
        dashboardApi.dailyPlanGet(),
        tasksApi.list(),
        pomodoroApi.active(),
        pomodoroApi.list(20),
        remindersApi.list(),
        alertsApi.listPending(),
        settingsApi.getAll().catch(() => [] as [string, unknown][]),
        githubApi.listIssues().catch(() => [] as GithubIssueLink[]),
        projectsApi.list().catch(() => [] as Project[]),
        routinesApi.list().catch(() => [] as Routine[]),
        proposalsApi.listPending().catch(() => [] as ProposalItem[]),
      ]);

      if (!mountedRef.current) return;

      setSummary(sum);
      setDailyPlan(plan);

      const planKey = plan ? `${plan.id}:${plan.plan_date}` : null;
      const incomingPayload = parseDailyPlanNotes(plan?.payload);
      if (plan && planKey && loadedPlanKeyRef.current !== planKey) {
        loadedPlanKeyRef.current = planKey;
        loadedPlanPayloadRef.current = incomingPayload;
        setPlanNotes(incomingPayload);
      } else if (plan && incomingPayload !== loadedPlanPayloadRef.current) {
        setPlanNotes((cur) =>
          cur === loadedPlanPayloadRef.current ? incomingPayload : cur
        );
        loadedPlanPayloadRef.current = incomingPayload;
      }

      const safeEntries = asArray<[string, unknown]>(entries);
      setTasks(asArray<Task>(allTasks));
      setProjects(asArray<Project>(allProjects));
      setRoutines(asArray<Routine>(allRoutines));
      setProposals(asArray<ProposalItem>(pendingProposals));
      setGithubLinks(asArray<GithubIssueLink>(links));
      pomodoroSyncRef.current(pomo ?? null);
      setPomoHistory(asArray<PomodoroSession>(pList));
      setReminders(asArray<Reminder>(rems));
      setAlerts(asArray<Alert>(pendingAlerts));

      if (safeEntries.length > 0) {
        const nextSettings: Record<string, unknown> = {};
        for (const [k, v] of safeEntries) {
          nextSettings[k] = v;
        }
        setSettingsMap(nextSettings);
        if ("app.theme" in nextSettings) {
          applyTheme(nextSettings["app.theme"]);
        }
        if (
          !appliedSavedLocaleRef.current &&
          typeof nextSettings["app.locale"] === "string" &&
          (nextSettings["app.locale"] === "pt-BR" || nextSettings["app.locale"] === "en")
        ) {
          appliedSavedLocaleRef.current = true;
          if (i18n.language !== nextSettings["app.locale"]) {
            void i18n.changeLanguage(nextSettings["app.locale"] as string);
          }
        }
      }

    } catch {
      // Preserve UI stability during transient startup IPC states
    }
  }, [i18n]);

  const refreshTasksDomain = useCallback(async () => {
    try {
      const [sum, allTasks, links, allProjects] = await Promise.all([
        dashboardApi.summary(),
        tasksApi.list(),
        githubApi.listIssues().catch(() => [] as GithubIssueLink[]),
        projectsApi.list().catch(() => [] as Project[]),
      ]);
      if (!mountedRef.current) return;

      setSummary(sum);
      setTasks(asArray<Task>(allTasks));
      setGithubLinks(asArray<GithubIssueLink>(links));
      setProjects(asArray<Project>(allProjects));
    } catch {
      // Preserve UI stability during transient IPC errors
    }
  }, []);

  const refreshAlertsDomain = useCallback(async () => {
    try {
      const [sum, rems, pendingAlerts] = await Promise.all([
        dashboardApi.summary(),
        remindersApi.list(),
        alertsApi.listPending(),
      ]);
      if (!mountedRef.current) return;

      setSummary(sum);
      setReminders(asArray<Reminder>(rems));
      setAlerts(asArray<Alert>(pendingAlerts));
    } catch {
      // Preserve UI stability during transient IPC errors
    }
  }, []);

  const refreshPomodoroDomain = useCallback(async () => {
    try {
      const [sum, allTasks, pomo, pList] = await Promise.all([
        dashboardApi.summary(),
        tasksApi.list(),
        pomodoroApi.active(),
        pomodoroApi.list(20),
      ]);
      if (!mountedRef.current) return;

      setSummary(sum);
      setTasks(asArray<Task>(allTasks));
      pomodoroSyncRef.current(pomo ?? null);
      setPomoHistory(asArray<PomodoroSession>(pList));
    } catch {
      // Preserve UI stability during transient IPC errors
    }
  }, []);

  const {
    activePomo,
    selectedPomoTaskId,
    setSelectedPomoTaskId,
    timerSecondsLeft,
    timerPaused,
    syncFromRemotePomo,
    handleTogglePause,
    pauseForIdle,
    handleStartPomodoro,
    handleCompletePomodoro,
    handleAbandonPomodoro,
  } = usePomodoroController({
    focusMin,
    soundEnabled,
    refreshAfterMutation: refreshPomodoroDomain,
    notify,
    onSessionStarted: () => selectTab("pomodoro"),
  });

  const pausedByIdleRef = useRef<boolean>(false);
  const pauseForIdleRef = useRef<() => boolean>(() => false);
  pauseForIdleRef.current = pauseForIdle;
  const notifyRef = useRef(notify);
  notifyRef.current = notify;
  pomodoroSyncRef.current = syncFromRemotePomo;

  useEffect(() => {
    void refreshAll();
    const poll = window.setInterval(() => {
      if (typeof document !== "undefined" && document.visibilityState === "hidden") {
        return;
      }
      void refreshAll();
    }, refreshSec * 1000);

    const onVisibilityChange = () => {
      if (document.visibilityState === "visible") {
        void refreshAll();
      }
    };
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibilityChange);
    }

    let unlistenAlerts: (() => void) | undefined;
    let unlistenTasks: (() => void) | undefined;
    let unlistenSettings: (() => void) | undefined;
    let unlistenResume: (() => void) | undefined;
    let unlistenNavigate: (() => void) | undefined;
    let unlistenToggleLive: (() => void) | undefined;
    let unlistenIdle: (() => void) | undefined;
    let unlistenProposals: (() => void) | undefined;
    let unlistenUpdate: (() => void) | undefined;
    void updaterApi
      .getState()
      .then((snap) => {
        if (snap && typeof snap === "object") {
          setUpdateState(snap);
        }
      })
      .catch(() => {});

    if (isTauriRuntime()) {
      void import("@tauri-apps/api/event")
        .then(async ({ listen }) => {
          unlistenAlerts = await listen<Alert[]>("auradesk://alerts-updated", (event) => {
            if (Array.isArray(event.payload)) {
              setAlerts(event.payload);
            } else {
              void refreshAlertsDomain();
            }
          });
          unlistenTasks = await listen("auradesk://tasks-updated", () => {
            void refreshTasksDomain();
          });
          unlistenSettings = await listen("auradesk://settings-updated", () => {
            void refreshAll();
          });
          unlistenResume = await listen("auradesk://system-resumed", () => {
            void refreshAll();
          });
          unlistenProposals = await listen("auradesk://proposals-updated", () => {
            void refreshAlertsDomain();
          });
          unlistenUpdate = await listen<UpdateStateSnapshot>(
            "auradesk://update-status",
            (event) => {
              if (!event.payload) return;
              setUpdateState(event.payload);
              if (
                event.payload.status === "available" ||
                event.payload.status === "downloading" ||
                event.payload.status === "verifying" ||
                event.payload.status === "installing"
              ) {
                setDismissedUpdateBanner(false);
              }
            }
          );
          unlistenNavigate = await listen<string>("auradesk://navigate", (event) => {
            const target = event.payload;
            if (
              target === "dashboard" ||
              target === "kanban" ||
              target === "pomodoro" ||
              target === "reminders" ||
              target === "reports" ||
              target === "hermes" ||
              target === "sessions" ||
              target === "hindsight" ||
              target === "knowledge" ||
              target === "agents" ||
              target === "settings"
            ) {
              selectTab(target);
            }
          });
          unlistenToggleLive = await listen("auradesk://toggle-live-voice", () => {
            selectTab("hermes");
            setLiveToggleSeq((seq) => seq + 1);
          });
          unlistenIdle = await listen<IdleStateSnapshot>("auradesk://idle-state", (event) => {
            const payload = event.payload;
            if (!payload) return;
            if (payload.isIdle && payload.autoPausePomodoro) {
              if (pauseForIdleRef.current()) {
                pausedByIdleRef.current = true;
                notifyRef.current(t("pomodoro.idleAutoPaused"));
              }
            } else if (!payload.isIdle && pausedByIdleRef.current) {
              pausedByIdleRef.current = false;
              notifyRef.current(t("pomodoro.idleReturned"));
            }
          });
        })
        .catch(() => {});
    }

    return () => {
      window.clearInterval(poll);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibilityChange);
      }
      if (unlistenAlerts) unlistenAlerts();
      if (unlistenTasks) unlistenTasks();
      if (unlistenSettings) unlistenSettings();
      if (unlistenResume) unlistenResume();
      if (unlistenProposals) unlistenProposals();
      if (unlistenUpdate) unlistenUpdate();
      if (unlistenNavigate) unlistenNavigate();
      if (unlistenToggleLive) unlistenToggleLive();
      if (unlistenIdle) unlistenIdle();
    };
  }, [refreshAlertsDomain, refreshAll, refreshSec, refreshTasksDomain, selectTab]);

  useEffect(() => {
    const onLang = (lng: string) => setCurrentLang(lng);
    i18n.on("languageChanged", onLang);
    return () => {
      i18n.off("languageChanged", onLang);
    };
  }, [i18n]);

  const handleLanguageChange = async (lng: "pt-BR" | "en") => {
    await i18n.changeLanguage(lng);
    setCurrentLang(lng);
    await settingsApi.set("app.locale", lng).catch(() => {});
  };

  useEffect(() => {
    let gPending = false;
    let gTimer: number | undefined;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCommandPaletteOpen((open) => !open);
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        target?.isContentEditable
      ) {
        return;
      }
      const key = e.key.toLowerCase();
      if (gPending) {
        gPending = false;
        if (gTimer) window.clearTimeout(gTimer);
        const map: Record<string, TabKey> = {
          a: "hermes",
          s: "sessions",
          h: "hindsight",
          l: "knowledge",
          g: "agents",
          d: "dashboard",
          k: "kanban",
          p: "pomodoro",
          r: "reminders",
          m: "reports",
          ",": "settings",
        };
        const dest = map[key];
        if (dest) {
          e.preventDefault();
          selectTab(dest);
        }
        return;
      }
      if (key === "g") {
        gPending = true;
        if (gTimer) window.clearTimeout(gTimer);
        gTimer = window.setTimeout(() => {
          gPending = false;
        }, 900);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      if (gTimer) window.clearTimeout(gTimer);
    };
  }, [selectTab]);

  const handleQuickCreateTaskFromPalette = useCallback(
    async (title: string) => {
      try {
        await tasksApi.create({ title, priority: "normal" });
        await refreshTasksDomain();
        notify(t("dashboard.taskCreated"));
      } catch (err) {
        notify(String(err), true);
      }
    },
    [notify, refreshTasksDomain, t]
  );

  const handleToggleCompactFromPalette = useCallback(async () => {
    try {
      const opened = await desktopApi.toggleCompact();
      if (!isTauriRuntime() && opened) {
        window.location.assign("/compact");
      }
    } catch (err) {
      notify(String(err), true);
    }
  }, [notify]);

  const handleQuickThemeToggle = async () => {
    const current = document.documentElement.dataset.theme === "light" ? "light" : "dark";
    const next = current === "light" ? "dark" : "light";
    if (next === "light" && visualPrefs.preset !== "frosted") {
      setVisualPrefs(saveVisualPrefs({ preset: "frosted" }));
    } else if (next === "dark" && visualPrefs.preset === "frosted") {
      setVisualPrefs(saveVisualPrefs({ preset: "aurora" }));
    }
    applyTheme(next);
    setSettingsMap((prev) => ({ ...prev, "app.theme": next }));
    await settingsApi.set("app.theme", next).catch(() => {});
  };

  const {
    importingGithub,
    newTaskTitle,
    setNewTaskTitle,
    newTaskPriority,
    setNewTaskPriority,
    newTaskEstimate,
    setNewTaskEstimate,
    newTaskTags,
    setNewTaskTags,
    newTaskDueAt,
    setNewTaskDueAt,
    newTaskProjectId,
    setNewTaskProjectId,
    kanbanSearch,
    setKanbanSearch,
    kanbanPriorityFilter,
    setKanbanPriorityFilter,
    kanbanProjectFilter,
    setKanbanProjectFilter,
    handleCreateTask,
    handleCreateProject,
    handleMoveTask,
    handleMoveTaskToIndex,
    handleReorderTask,
    handleSaveTaskEdit,
    handleDeleteTask,
    handleImportGithub,
    handleUnlinkGithub,
  } = useTasksController({
    tasks,
    settingsMap,
    refreshTasksDomain,
    refreshAll,
    notify,
  });

  const {
    newReminderTitle,
    setNewReminderTitle,
    handleCreateReminder,
    handleToggleDnd,
    handleToggleRoutine,
    handleApproveProposal,
    handleRejectProposal,
    handlePopupResolve,
    handlePopupSnooze,
    handlePopupDismiss,
    handleExceptAlert,
    handleSnoozeReminder,
    handleDismissReminder,
    handleDeleteReminder,
    handleUpdateReminder,
  } = useAlertsController({
    dndUntil,
    setSettingsMap,
    refreshAlertsDomain,
    refreshAll,
    notify,
  });

  const isAuraCockpit = activeTab === "hermes";
  const isLightTheme =
    typeof document !== "undefined" && document.documentElement.dataset.theme === "light";

  const activePomodoroClock = activePomo ? formatClock(timerSecondsLeft) : undefined;
  const navBadges: Partial<Record<TabKey, string | number | undefined>> = {
    hermes: proposals.length > 0 ? proposals.length : undefined,
    kanban: tasks.length,
    pomodoro: activePomodoroClock,
    reminders: alerts.length > 0 ? alerts.length : undefined,
  };
  const hasPendingUpdate = Boolean(
    updateState &&
      (updateState.status === "available" ||
        updateState.status === "downloading" ||
        updateState.status === "verifying" ||
        updateState.status === "installing" ||
        updateState.status === "error")
  );
  const recentSidebarProjects = projects.slice(0, 3).map((p) => ({
    id: p.id,
    name: p.name,
  }));

  const renderMainContent = () => (
    <main
      ref={mainRef}
      id="main-content"
      tabIndex={-1}
      className={
        isAuraCockpit
          ? "flex-1 relative min-h-0 flex flex-col overflow-hidden p-0 focus:outline-none"
          : "flex-1 min-h-0 overflow-y-auto overflow-x-hidden focus:outline-none"
      }
    >
      {activeTab === "hermes" ? (
        <div key="hermes" className="aura-panel-enter flex-1 flex flex-col min-h-0">
          <AuraChatPanel
            sessionId={activeSessionId}
            onSessionChange={(nextId) => {
              setActiveSessionId(nextId);
              setActiveSessionTitle(null);
            }}
            liveToggleSeq={liveToggleSeq}
            focusMemory={galaxyFocusMemory}
            onFocusMemoryHandled={() => setGalaxyFocusMemory(null)}
            onOpenSessions={() => selectTab("sessions")}
            onOpenHindsightBank={(bankId) => {
              setHindsightInitialBank(bankId);
              selectTab("hindsight");
            }}
            onProposalApplied={() => void refreshAll()}
            onOpenSettings={() => openSettings("ai")}
          />
        </div>
      ) : (
        <div
          key={activeTab}
          className="aura-panel-enter p-4 sm:p-6 pb-6 max-w-7xl w-full mx-auto space-y-6"
        >
          {activeTab === "dashboard" && (
            <>
              <DashboardPage
                layout={layout}
                customizingLayout={customizingLayout}
                summary={summary}
                dailyPlan={dailyPlan}
                planNotes={planNotes}
                tasks={tasks}
                reminders={reminders}
                alerts={alerts}
                routines={routines}
                proposals={proposals}
                activePomo={activePomo}
                timerSecondsLeft={timerSecondsLeft}
                focusMin={focusMin}
                newTaskTitle={newTaskTitle}
                newTaskPriority={newTaskPriority}
                onChangePlanNotes={setPlanNotes}
                onSavePlanNotes={async () => {
                  if (!dailyPlan) return;
                  try {
                    const serialized = serializeDailyPlanNotes(planNotes);
                    const updated = await dashboardApi.dailyPlanSetPayload(
                      dailyPlan.id,
                      serialized
                    );
                    const parsed = parseDailyPlanNotes(updated.payload ?? serialized);
                    loadedPlanPayloadRef.current = parsed;
                    setPlanNotes(parsed);
                    await refreshAll();
                    notify(t("dashboard.dailyNotesSaved"));
                  } catch (err) {
                    notify(String(err), true);
                  }
                }}
                onSetPlanState={async (state: PlanState) => {
                  if (!dailyPlan) return;
                  try {
                    await dashboardApi.dailyPlanSetState(dailyPlan.id, state);
                    await refreshAll();
                    notify(t("dashboard.planStateUpdated"));
                  } catch (err) {
                    notify(String(err), true);
                  }
                }}
                onChangeNewTaskTitle={setNewTaskTitle}
                onChangeNewTaskPriority={setNewTaskPriority}
                onCreateTask={handleCreateTask}
                onUpdateLayout={updateLayout}
                onNavigateTab={(tab, section) => {
                  if (tab === "settings" && section) {
                    openSettings(section);
                  } else {
                    selectTab(tab);
                  }
                }}
                onStartQuickFocus={(taskId) =>
                  handleStartPomodoro("focus", focusMin, taskId ?? null)
                }
                onMoveTask={handleMoveTask}
                onResolveAlert={handlePopupResolve}
                onToggleRoutine={handleToggleRoutine}
                onApproveProposal={handleApproveProposal}
                onRejectProposal={handleRejectProposal}
              />
              <AuraMonitoringPanel onProposalApplied={() => void refreshAll()} />
            </>
          )}

          {activeTab === "kanban" && (
            <KanbanPage
              tasks={tasks}
              projects={projects}
              githubLinks={githubLinks}
              importingGithub={importingGithub}
              newTaskTitle={newTaskTitle}
              newTaskEstimate={newTaskEstimate}
              newTaskPriority={newTaskPriority}
              newTaskTags={newTaskTags}
              newTaskDueAt={newTaskDueAt}
              newTaskProjectId={newTaskProjectId}
              search={kanbanSearch}
              priorityFilter={kanbanPriorityFilter}
              projectFilter={kanbanProjectFilter}
              onChangeNewTitle={setNewTaskTitle}
              onChangeNewEstimate={setNewTaskEstimate}
              onChangeNewPriority={setNewTaskPriority}
              onChangeNewTags={setNewTaskTags}
              onChangeNewDueAt={setNewTaskDueAt}
              onChangeNewProjectId={setNewTaskProjectId}
              onChangeSearch={setKanbanSearch}
              onChangePriorityFilter={setKanbanPriorityFilter}
              onChangeProjectFilter={setKanbanProjectFilter}
              onCreateProject={handleCreateProject}
              onCreateTask={handleCreateTask}
              onImportGithub={handleImportGithub}
              onUnlinkGithub={handleUnlinkGithub}
              onMoveTask={handleMoveTask}
              onMoveTaskToIndex={handleMoveTaskToIndex}
              onReorderTask={handleReorderTask}
              onUpdateTask={handleSaveTaskEdit}
              onDeleteTask={handleDeleteTask}
              onFocusTask={(task) => handleStartPomodoro("focus", focusMin, task.id)}
            />
          )}

          {activeTab === "pomodoro" && (
            <PomodoroPage
              activePomo={activePomo}
              pomoHistory={pomoHistory}
              tasks={tasks}
              selectedTaskId={selectedPomoTaskId}
              timerSecondsLeft={timerSecondsLeft}
              timerPaused={timerPaused}
              focusMin={focusMin}
              shortMin={shortMin}
              longMin={longMin}
              cyclesToLong={cyclesToLong}
              onSelectTaskId={setSelectedPomoTaskId}
              onTogglePause={handleTogglePause}
              onStart={handleStartPomodoro}
              onComplete={handleCompletePomodoro}
              onAbandon={handleAbandonPomodoro}
            />
          )}

          {activeTab === "reminders" && (
            <RemindersPage
              reminders={reminders}
              alerts={alerts}
              newReminderTitle={newReminderTitle}
              dndUntil={dndUntil}
              onChangeTitle={setNewReminderTitle}
              onCreateReminder={handleCreateReminder}
              onToggleDnd={handleToggleDnd}
              onResolveAlert={handlePopupResolve}
              onSnoozeAlert={handlePopupSnooze}
              onExceptAlert={handleExceptAlert}
              onDismissAlert={handlePopupDismiss}
              onSnoozeReminder={handleSnoozeReminder}
              onDismissReminder={handleDismissReminder}
              onDeleteReminder={handleDeleteReminder}
              onUpdateReminder={handleUpdateReminder}
            />
          )}

          {activeTab === "reports" && <ReportsPage />}

          {activeTab === "sessions" && (
            <SessionsCenterPage
              activeSessionId={activeSessionId}
              onContinueSession={(sid) => {
                setActiveSessionId(sid);
                selectTab("hermes");
              }}
              onActiveSessionDeleted={() => setActiveSessionId("default")}
            />
          )}

          {activeTab === "hindsight" && (
            <HindsightPanelPage
              initialBank={hindsightInitialBank}
              onOpenSettings={() => openSettings("hindsight")}
              onOpenInGalaxy={(bankId, memoryId) => {
                setGalaxyFocusMemory({ bankId, memoryId });
                selectTab("hermes");
              }}
            />
          )}

          {activeTab === "knowledge" && (
            <LightRagExplorerPage onOpenSettings={() => openSettings("raglight")} />
          )}

          {activeTab === "agents" && (
            <AgentsHubPage activeSessionId={activeSessionId} />
          )}

          {activeTab === "settings" && (
            <SettingsPage
              externalTheme={
                typeof settingsMap["app.theme"] === "string" ? settingsMap["app.theme"] : undefined
              }
              externalLocale={currentLang}
              sectionRequest={settingsSectionReq}
              onSettingSaved={(key, value) => {
                setSettingsMap((prev) => ({ ...prev, [key]: value }));
              }}
              onAlertTriggered={() => {
                setVisualPrefs(loadVisualPrefs());
                void refreshAll();
              }}
              onVisualPrefsChange={setVisualPrefs}
            />
          )}
        </div>
      )}
    </main>
  );

  return (
    <div className="aura-bg text-aura-primary flex flex-col relative isolate h-screen overflow-hidden">
      <div
        aria-hidden="true"
        className={`pointer-events-none fixed inset-0 -z-10 transition-opacity duration-300 ease-out ${
          isAuraCockpit ? "opacity-0 invisible" : "opacity-100 visible"
        }`}
      >
        <AuraSpaceBackdrop galaxyDark={false} />
      </div>
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-xl focus:bg-aura-accent focus:px-4 focus:py-2 focus:text-xs focus:font-semibold focus:text-aura-inverse focus:shadow-lg"
      >
        {t("app.skipToContent")}
      </a>

      <div className="flex flex-1 min-h-0">
        <SidebarNav
          activeTab={selectedNavTab}
          onSelectTab={selectTab}
          sidebarMode={sidebarMode}
          onToggleSidebarMode={toggleSidebarMode}
          mobileOpen={mobileMenuOpen}
          onCloseMobile={() => setMobileMenuOpen(false)}
          badges={navBadges}
          hasPendingUpdate={hasPendingUpdate}
          activeSessionTitle={activeSessionTitle ?? undefined}
          recentProjects={recentSidebarProjects}
          currentLang={currentLang}
          onChangeLang={(lang) => void handleLanguageChange(lang)}
          isLightTheme={isLightTheme}
          onToggleTheme={() => void handleQuickThemeToggle()}
        />

        <div className="flex flex-1 flex-col min-w-0 min-h-0">
          <TopContextBar
            activeTab={selectedNavTab}
            onSelectTab={selectTab}
            onOpenMobileMenu={() => setMobileMenuOpen(true)}
            activeSessionTitle={activeSessionTitle}
            activeProviderLabel={aiProviderLabel}
            activePomodoroClock={activePomodoroClock ?? null}
            pendingAlertsCount={alerts.length}
            customizingDashboard={customizingLayout}
            onToggleDashboardCustomizer={() => setCustomizingLayout((v) => !v)}
            onOpenCommandPalette={() => setCommandPaletteOpen(true)}
            onToggleCompact={() => void handleToggleCompactFromPalette()}
          />

          {updateState &&
            !dismissedUpdateBanner &&
            (updateState.status === "available" ||
              updateState.status === "downloading" ||
              updateState.status === "verifying" ||
              updateState.status === "installing" ||
              updateState.status === "error") && (
              <div
                role="status"
                aria-label={t("updater.banner.releaseNotes")}
                className="mx-auto mt-3 flex w-full max-w-6xl flex-wrap items-center justify-between gap-3 rounded-2xl border border-indigo-500/35 bg-indigo-500/10 px-4 py-2.5 text-xs text-slate-100"
              >
                <div className="flex min-w-0 flex-1 items-center gap-2.5">
                  {updateState.status === "downloading" ||
                  updateState.status === "verifying" ||
                  updateState.status === "installing" ? (
                    <RefreshCw className="h-4 w-4 shrink-0 animate-spin text-indigo-300" />
                  ) : (
                    <Download className="h-4 w-4 shrink-0 text-indigo-300" />
                  )}
                  <div className="min-w-0 flex-1 space-y-1">
                    <p className="truncate font-medium">
                      {updateState.status === "available" &&
                        t("updater.banner.available", {
                          version: updateState.latestVersion ?? updateState.currentVersion,
                        })}
                      {updateState.status === "downloading" &&
                        t("updater.banner.downloading", {
                          version: updateState.latestVersion ?? updateState.currentVersion,
                          pct: updateState.progressPct,
                        })}
                      {updateState.status === "verifying" &&
                        t("updater.banner.verifying", {
                          version: updateState.latestVersion ?? updateState.currentVersion,
                        })}
                      {updateState.status === "installing" &&
                        t("updater.banner.installing", {
                          version: updateState.latestVersion ?? updateState.currentVersion,
                        })}
                      {updateState.status === "error" &&
                        t("updater.banner.error", {
                          message: updateState.errorMessage ?? "",
                        })}
                    </p>
                    {updateState.status === "downloading" && (
                      <div className="h-1 w-full overflow-hidden rounded-full bg-slate-800/80">
                        <div
                          className="h-full bg-indigo-400 transition-[width] duration-300"
                          style={{ width: `${Math.max(4, updateState.progressPct)}%` }}
                        />
                      </div>
                    )}
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  {(updateState.status === "available" || updateState.status === "error") && (
                    <Button
                      size="sm"
                      variant="primary"
                      onClick={() => void updaterApi.installNow().catch(() => {})}
                      className="rounded-xl px-3 py-1 text-xs font-semibold"
                    >
                      {updateState.status === "error"
                        ? t("updater.banner.retry")
                        : t("updater.banner.installNow")}
                    </Button>
                  )}
                  <button
                    type="button"
                    aria-label={t("updater.banner.dismiss")}
                    onClick={() => setDismissedUpdateBanner(true)}
                    className="rounded-lg p-1 text-slate-400 transition-colors hover:bg-slate-800/70 hover:text-slate-200"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            )}

          {renderMainContent()}
        </div>
      </div>

      <div className="fixed bottom-5 right-5 z-50 max-w-[calc(100vw-2rem)]">
        <Toast
          open={Boolean(statusBanner)}
          message={statusBanner?.text ?? ""}
          variant={statusBanner?.isError ? "error" : "info"}
          onClose={() => setStatusBanner(null)}
        />
      </div>

      {!isTauriRuntime() && blockingPopupAlert && (
        <ReminderModal
          alert={blockingPopupAlert}
          locked={blockScreenEnabled}
          playSound={soundEnabled}
          onResolve={handlePopupResolve}
          onSnooze={handlePopupSnooze}
          onDismiss={handlePopupDismiss}
        />
      )}

      <CommandPalette
        open={commandPaletteOpen}
        onClose={() => setCommandPaletteOpen(false)}
        tasks={tasks}
        hasActivePomodoro={Boolean(activePomo)}
        pomodoroPaused={timerPaused}
        onSelectTab={selectTab}
        onQuickCreateTask={handleQuickCreateTaskFromPalette}
        onStartPomodoro={(taskId) => handleStartPomodoro("focus", focusMin, taskId ?? null)}
        onTogglePausePomodoro={handleTogglePause}
        onToggleDnd={handleToggleDnd}
        onToggleTheme={handleQuickThemeToggle}
        onToggleCompact={handleToggleCompactFromPalette}
      />
    </div>
  );
}
