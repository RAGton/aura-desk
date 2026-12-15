import { startTransition, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useLocation, useNavigate } from "react-router-dom";
import {
  BarChart3,
  Bell,
  BookOpen,
  Bot,
  Brain,
  ChevronRight,
  Cpu,
  Download,
  Kanban,
  LayoutDashboard,
  MessageSquareText,
  MoreHorizontal,
  Moon,
  PanelLeft,
  PanelTop,
  PictureInPicture2,
  RefreshCw,
  Search,
  Settings,
  SlidersHorizontal,
  Sun,
  Timer,
  X,
} from "lucide-react";

import { AuraDeskLogo } from "../../components/AuraDeskLogo";
import { AuraSpaceBackdrop } from "../../components/AuraSpaceBackdrop";
import { CommandPalette } from "../../components/CommandPalette";
import { ReminderModal } from "../../components/ReminderModal";
import { Badge, Button, Dialog, Toast } from "../../components/ui";
import { AuraChatPanel } from "../../features/aura-chat/AuraChatPanel";
import { AuraMonitoringPanel } from "../../features/aura-chat/AuraMonitoringPanel";
import {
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
import { localizeError } from "../../lib/errors";
import { useAlertsController } from "../../hooks/useAlertsController";
import { useMediaQuery } from "../../hooks/useMediaQuery";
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

type TabKey =
  | "dashboard"
  | "kanban"
  | "pomodoro"
  | "reminders"
  | "reports"
  | "hermes"
  | "sessions"
  | "hindsight"
  | "knowledge"
  | "agents"
  | "settings";

const LAYOUT_STORAGE_KEY = "auradesk_dashboard_layout_v1";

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

function initialTabFromLocation(pathname: string): TabKey {
  const path = pathname.replace(/^\//, "").toLowerCase();
  if (path === "dashboard") return "dashboard";
  if (path === "tasks" || path === "kanban") return "kanban";
  if (path === "alerts" || path === "reminders") return "reminders";
  if (path === "pomodoro") return "pomodoro";
  if (path === "reports") return "reports";
  if (path === "sessions") return "sessions";
  if (path === "hindsight") return "hindsight";
  if (path === "knowledge") return "knowledge";
  if (path === "agents") return "agents";
  if (path === "settings") return "settings";
  return "hermes";
}

function tabToPath(tab: TabKey): string {
  switch (tab) {
    case "dashboard":
      return "/dashboard";
    case "kanban":
      return "/tasks";
    case "reminders":
      return "/alerts";
    case "pomodoro":
      return "/pomodoro";
    case "reports":
      return "/reports";
    case "sessions":
      return "/sessions";
    case "hindsight":
      return "/hindsight";
    case "knowledge":
      return "/knowledge";
    case "agents":
      return "/agents";
    case "settings":
      return "/settings";
    case "hermes":
    default:
      return "/";
  }
}

function formatClock(secs: number): string {
  const m = String(Math.floor(secs / 60)).padStart(2, "0");
  const s = String(secs % 60).padStart(2, "0");
  return `${m}:${s}`;
}

export function AppShell() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const location = useLocation();
  const [activeTab, setActiveTab] = useState<TabKey>(() =>
    initialTabFromLocation(location.pathname)
  );
  const [selectedNavTab, setSelectedNavTab] = useState<TabKey>(() =>
    initialTabFromLocation(location.pathname)
  );
  const mainRef = useRef<HTMLElement | null>(null);
  const [activeSessionId, setActiveSessionId] = useState<string>("default");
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
  const [inTauri] = useState<boolean>(() => isTauriRuntime());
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

  // Sidebar collapse: "full" | "icons" | "hidden"
  const [sidebarMode, setSidebarMode] = useState<"full" | "icons" | "hidden">(() => {
    try { return (localStorage.getItem("auradesk_sidebar_mode") as "full" | "icons" | "hidden") ?? "full"; } catch { return "full"; }
  });
  const cycleSidebar = useCallback(() => {
    setSidebarMode((prev) => {
      const next = prev === "full" ? "icons" : prev === "icons" ? "hidden" : "full";
      try { localStorage.setItem("auradesk_sidebar_mode", next); } catch {}
      return next;
    });
  }, []);

  // The top navigation can be folded away. The header always keeps a
  // button to bring it back — a navigation that cannot be reached is a
  // navigation that does not exist.
  const [topNavHidden, setTopNavHidden] = useState(false);

  // Core info floating menu
  const [coreMenuOpen, setCoreMenuOpen] = useState(false);
  const coreMenuRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!coreMenuOpen) return;
    const handler = (e: globalThis.MouseEvent) => {
      if (coreMenuRef.current && !coreMenuRef.current.contains(e.target as Node)) {
        setCoreMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", handler);
    return () => document.removeEventListener("mousedown", handler);
  }, [coreMenuOpen]);

  // Mobile navigation sheet: the bottom bar keeps four destinations and the
  // rest live behind "More", so nothing is hidden in a silent scroller.
  const [mobileNavOpen, setMobileNavOpen] = useState(false);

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
          if (active) setActiveSessionId(newest.id);
          return;
        }
        const created = await sessionsApi.create(null);
        if (active && created?.id) setActiveSessionId(created.id);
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

  const selectTab = useCallback(
    (tab: TabKey) => {
      setSelectedNavTab(tab);
      startTransition(() => {
        setActiveTab(tab);
      });
      // The URL is the source of truth: the router owns the history, so the
      // back button and a deep link go through the same path as the menu.
      const target = tabToPath(tab);
      if (location.pathname !== target) {
        navigate(target);
      }
    },
    [navigate, location.pathname]
  );

  const openSettings = useCallback(
    (section: SettingsSectionKey = "general") => {
      setSettingsSectionReq((prev) => ({ section, seq: (prev?.seq ?? 0) + 1 }));
      selectTab("settings");
    },
    [selectTab]
  );

  // The router reports every history change — the back button, a deep link,
  // a forward step — so the shell follows the URL instead of guessing.
  useEffect(() => {
    const next = initialTabFromLocation(location.pathname);
    setSelectedNavTab(next);
    startTransition(() => {
      setActiveTab(next);
    });
  }, [location.pathname]);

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
    // Persisting the choice is what makes it survive a restart: if that
    // fails, the user has to be told, or the next launch silently reverts
    // to the old language.
    try {
      await settingsApi.set("app.locale", lng);
    } catch (err) {
      notify(localizeError(err), true);
    }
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

  const handleToggleNavLayout = () => {
    const nextLayout = visualPrefs.navLayout === "sidebar" ? "top" : "sidebar";
    const updated = saveVisualPrefs({ navLayout: nextLayout });
    setVisualPrefs(updated);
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
    newTaskTitleError,
    newTaskEstimateError,
    newTaskDueAtError,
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

  const isPt = currentLang.startsWith("pt");
  const isSidebar = visualPrefs.navLayout === "sidebar";
  const isAuraCockpit = activeTab === "hermes";
  const isLightTheme =
    typeof document !== "undefined" && document.documentElement.dataset.theme === "light";

  const navItems = [
    {
      key: "hermes" as const,
      group: "intelligence" as const,
      label: t("nav.hermes"),
      shortLabel: t("nav.short.hermes"),
      icon: Bot,
      badge: proposals.length > 0 ? proposals.length : undefined,
    },
    {
      key: "sessions" as const,
      group: "intelligence" as const,
      label: t("nav.sessions"),
      shortLabel: t("nav.short.sessions"),
      icon: MessageSquareText,
      badge: undefined,
    },
    {
      key: "hindsight" as const,
      group: "intelligence" as const,
      label: t("nav.hindsight"),
      shortLabel: t("nav.short.hindsight"),
      icon: Brain,
      badge: undefined,
    },
    {
      key: "knowledge" as const,
      group: "intelligence" as const,
      label: t("nav.knowledge"),
      shortLabel: t("nav.short.knowledge"),
      icon: BookOpen,
      badge: undefined,
    },
    {
      key: "agents" as const,
      group: "intelligence" as const,
      label: t("nav.agents"),
      shortLabel: t("nav.short.agents"),
      icon: Cpu,
      badge: undefined,
    },
    {
      key: "dashboard" as const,
      group: "productivity" as const,
      label: t("nav.dashboard"),
      shortLabel: t("nav.short.dashboard"),
      icon: LayoutDashboard,
      badge: undefined,
    },
    {
      key: "kanban" as const,
      group: "productivity" as const,
      label: t("nav.kanban"),
      shortLabel: t("nav.short.kanban"),
      icon: Kanban,
      badge: tasks.length,
    },
    {
      key: "pomodoro" as const,
      group: "productivity" as const,
      label: t("nav.pomodoro"),
      shortLabel: t("nav.short.pomodoro"),
      icon: Timer,
      badge: activePomo ? formatClock(timerSecondsLeft) : undefined,
    },
    {
      key: "reminders" as const,
      group: "productivity" as const,
      label: t("nav.reminders"),
      shortLabel: t("nav.short.reminders"),
      icon: Bell,
      badge: alerts.length > 0 ? alerts.length : undefined,
    },
    {
      key: "reports" as const,
      group: "productivity" as const,
      label: t("nav.reports"),
      shortLabel: t("nav.short.reports"),
      icon: BarChart3,
      badge: undefined,
    },
    {
      key: "settings" as const,
      group: "system" as const,
      label: t("nav.settings"),
      shortLabel: t("nav.short.settings"),
      icon: Settings,
      badge: undefined,
    },
  ];

  // The bottom bar on narrow screens keeps four destinations; the rest live
  // behind "More". A silent horizontal scroller used to hide eight of the
  // eleven destinations with no affordance that they existed.
  const MOBILE_PRIMARY_KEYS = new Set(["hermes", "dashboard", "kanban", "pomodoro"]);
  const isCompactViewport = useMediaQuery("(max-width: 767px)");
  const mobileMoreItems = navItems.filter((item) => !MOBILE_PRIMARY_KEYS.has(item.key));

  const renderMobileMoreButton = () => (
    <button
      type="button"
      onClick={() => setMobileNavOpen(true)}
      aria-haspopup="dialog"
      aria-expanded={mobileNavOpen}
      className="relative hidden max-md:flex flex-1 flex-col items-center justify-center gap-0.5 rounded-aura-sm px-1 py-2 text-aura-2xs font-semibold text-slate-400 transition-colors duration-200 ease-out active:scale-[0.98] cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus hover:text-slate-200"
    >
      <MoreHorizontal className="aura-icon-md shrink-0" aria-hidden="true" />
      <span className="truncate max-w-[64px]">{t("nav.more")}</span>
    </button>
  );

  const renderNavSection = () => {
    if (!isSidebar) {
      // Top nav — the mode of the sidebar does not apply here: the top
      // navigation is folded away by its own switch, not by the mode of a
      // sidebar that does not exist.
      if (topNavHidden) return null;
      return (
        <nav
          aria-label={t("app.title")}
          className="aura-shell-bar border-b border-slate-800/40 px-6 flex items-center justify-between gap-2 overflow-x-auto max-md:fixed max-md:bottom-0 max-md:inset-x-0 max-md:z-40 max-md:border-t max-md:border-b-0 max-md:border-aura-border/40 max-md:bg-aura-canvas/95 max-md:backdrop-blur-xl max-md:px-1.5 max-md:py-1.5"
        >
          <div className="flex items-center gap-1 max-md:flex max-md:w-full">
            {navItems.map(({ key, label, shortLabel, icon: Icon, badge }) => {
              const active = selectedNavTab === key;
              const isMobilePrimary = MOBILE_PRIMARY_KEYS.has(key);
              return (
                <button
                  key={key}
                  type="button"
                  onClick={() => selectTab(key)}
                  aria-current={active ? "page" : undefined}
                  className={`relative flex items-center justify-between gap-2 text-xs font-semibold transition-[background-color,color,box-shadow,border-color,transform] duration-200 ease-out active:scale-[0.98] cursor-pointer touch-manipulation whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus max-md:min-w-0 max-md:flex-1 max-md:flex-col max-md:justify-center max-md:gap-0.5 max-md:rounded-aura-sm max-md:px-0.5 max-md:py-2 max-md:text-aura-2xs px-4 py-3 border-b-2 max-md:border-b-0 ${
                    isMobilePrimary ? "" : "max-md:hidden"
                  } ${
                    active
                      ? "border-aura-accent text-aura-accent bg-aura-accent/10 max-md:bg-aura-accent/15"
                      : "border-transparent text-slate-400 hover:text-slate-200 hover:border-slate-700"
                  }`}
                >
                  <span className="flex items-center gap-2 max-md:min-w-0 max-md:w-full max-md:flex-col max-md:gap-0.5">
                    <Icon className="aura-icon-md shrink-0" aria-hidden="true" />
                    <span className="truncate max-md:max-w-full max-md:text-center">
                      {isCompactViewport ? shortLabel : label}
                    </span>
                  </span>
                  {badge !== undefined && (
                    <Badge variant="info" className="ml-1 rounded-full px-2 py-0.5 text-aura-xs tabular-nums max-md:hidden">
                      {badge}
                    </Badge>
                  )}
                </button>
              );
            })}
            {renderMobileMoreButton()}
          </div>
          {activeTab === "dashboard" && (
            <button
              type="button"
              onClick={() => setCustomizingLayout((v) => !v)}
              className={`inline-flex items-center justify-center gap-1.5 rounded-aura-sm px-3 py-1.5 text-xs font-semibold transition-colors touch-manipulation cursor-pointer shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus ${
                customizingLayout ? "bg-aura-accent text-aura-inverse" : "aura-glass-pill text-slate-300 hover:text-aura-accent"
              }`}
            >
              <SlidersHorizontal className="aura-icon-sm" aria-hidden="true" />
              {customizingLayout ? t("dashboard.closeCustomizer") : t("dashboard.customizeLayout")}
            </button>
          )}
        </nav>
      );
    }

    if (sidebarMode === "hidden") return null;

    // Sidebar mode – icons-only or full
    const iconsOnly = sidebarMode === "icons";
    return (
      <nav
        aria-label={t("app.title")}
        className={`aura-shell-bar border-b md:border-b-0 md:border-r border-slate-800/40 p-3 flex md:flex-col justify-between gap-2 shrink-0 md:overflow-y-auto transition-[width] duration-200 max-md:fixed max-md:bottom-0 max-md:inset-x-0 max-md:z-40 max-md:border-t max-md:border-b-0 max-md:border-aura-border/40 max-md:bg-aura-canvas/95 max-md:backdrop-blur-xl max-md:px-1.5 max-md:py-1.5 ${
          iconsOnly ? "md:w-16" : "md:w-60"
        }`}
      >
        <div className="flex md:flex-col gap-1 max-md:flex max-md:w-full">
          {navItems.map(({ key, group, label, shortLabel, icon: Icon, badge }, idx) => {
            const active = selectedNavTab === key;
            const isMobilePrimary = MOBILE_PRIMARY_KEYS.has(key);
            const showGroupHeader =
              !iconsOnly && (idx === 0 || navItems[idx - 1].group !== group);
            return (
              <div
                key={key}
                className={`contents md:block ${isMobilePrimary ? "" : "max-md:hidden"}`}
              >
                {showGroupHeader && (
                  <div
                    className={`hidden md:block px-3 text-aura-2xs font-semibold uppercase tracking-wider text-slate-500 ${
                      idx === 0 ? "pt-0.5 pb-1" : "pt-3 pb-1 border-t border-slate-800/35 mt-2"
                    }`}
                  >
                    {t(`nav.groups.${group}`)}
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => selectTab(key)}
                  aria-label={iconsOnly ? label : undefined}
                  title={iconsOnly ? label : undefined}
                  aria-current={active ? "page" : undefined}
                  className={`relative flex items-center gap-2 text-xs font-semibold transition-[background-color,color,box-shadow,border-color,transform] duration-200 ease-out active:scale-[0.98] cursor-pointer touch-manipulation whitespace-nowrap focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus rounded-aura-md py-2.5 ${
                    iconsOnly ? "justify-center px-2 w-full" : "justify-between px-3.5 w-full"
                  } max-md:flex-1 max-md:min-w-0 max-md:flex-col max-md:justify-center max-md:gap-0.5 max-md:rounded-aura-sm max-md:px-0.5 max-md:py-2 max-md:text-aura-2xs ${
                    active
                      ? "bg-aura-accent/15 text-aura-accent ring-1 ring-aura-accent/35"
                      : "text-slate-400 hover:text-slate-200 hover:bg-slate-800/40"
                  }`}
                >
                  <span className="flex items-center gap-2 max-md:min-w-0 max-md:w-full max-md:flex-col max-md:gap-0.5">
                    <Icon className="aura-icon-md shrink-0" aria-hidden="true" />
                    <span
                      className={
                        iconsOnly
                          ? "hidden truncate max-md:block max-md:max-w-full max-md:text-center"
                          : "truncate max-md:max-w-full max-md:text-center"
                      }
                    >
                      {isCompactViewport ? shortLabel : label}
                    </span>
                  </span>
                  {badge !== undefined && !iconsOnly && (
                    <Badge variant="info" className="ml-1 rounded-full px-2 py-0.5 text-aura-xs tabular-nums max-md:hidden">
                      {badge}
                    </Badge>
                  )}
                  {badge !== undefined && iconsOnly && (
                    <span className="absolute top-1 right-1 h-2 w-2 rounded-full bg-sky-400" />
                  )}
                </button>
              </div>
            );
          })}
          {renderMobileMoreButton()}
        </div>

        {activeTab === "dashboard" && !iconsOnly && (
          <button
            type="button"
            onClick={() => setCustomizingLayout((v) => !v)}
            className={`inline-flex items-center justify-center gap-1.5 rounded-aura-sm px-3 py-1.5 text-xs font-semibold transition-colors touch-manipulation cursor-pointer shrink-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus ${
              customizingLayout ? "bg-aura-accent text-aura-inverse" : "aura-glass-pill text-slate-300 hover:text-aura-accent"
            }`}
          >
            <SlidersHorizontal className="aura-icon-sm" aria-hidden="true" />
            {customizingLayout ? t("dashboard.closeCustomizer") : t("dashboard.customizeLayout")}
          </button>
        )}
      </nav>
    );
  };

  const renderMainContent = () => (
    <main
      ref={mainRef}
      id="main-content"
      tabIndex={-1}
      className={
        isAuraCockpit
          ? "flex-1 relative min-h-0 flex flex-col overflow-hidden p-0 max-md:pb-16 focus:outline-none"
          : "flex-1 min-h-0 overflow-y-auto overflow-x-hidden focus:outline-none max-md:pb-16"
      }
    >
      {activeTab === "hermes" ? (
        <div key="hermes" className="aura-panel-enter flex-1 flex flex-col min-h-0">
          <AuraChatPanel
            sessionId={activeSessionId}
            onSessionChange={setActiveSessionId}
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
          className="aura-panel-enter p-4 sm:p-6 pb-24 md:pb-6 max-w-7xl w-full mx-auto space-y-6"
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
              newTaskTitleError={newTaskTitleError}
              newTaskEstimateError={newTaskEstimateError}
              newTaskDueAtError={newTaskDueAtError}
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
    <div className="aura-bg text-slate-100 flex flex-col relative isolate h-screen overflow-hidden">
      <div
        aria-hidden="true"
        className={`aura-space-canvas pointer-events-none fixed inset-0 -z-10 transition-opacity duration-300 ease-out ${
          isAuraCockpit ? "opacity-0 invisible" : "opacity-100 visible"
        }`}
      >
        <AuraSpaceBackdrop galaxyDark={false} />
      </div>
      <a
        href="#main-content"
        className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-50 focus:rounded-aura-md focus:bg-aura-accent focus:px-4 focus:py-2 focus:text-xs focus:font-semibold focus:text-aura-inverse focus:shadow-lg"
      >
        {t("app.skipToContent")}
      </a>

      {/* Top Header with Winged Notebook Logo + Quick Controls + Language Switcher */}
      {/* The brand wordmark is hidden on narrow screens: at 390px it used to
          overlap the control cluster. The logo carries the identity there. */}
      <header className="aura-shell-bar relative z-30 border-b border-slate-800/40 px-4 sm:px-6 h-14 flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-3 min-w-0 shrink">
          {/* Logo clicável – na barra lateral cicla o modo; na navegação
              superior dobra e desdobra a própria navegação. */}
          <button
            type="button"
            onClick={() => {
              if (isSidebar) {
                cycleSidebar();
                return;
              }
              setTopNavHidden((hidden) => !hidden);
            }}
              title={
                isSidebar
                  ? sidebarMode === "full"
                  ? t("app.collapseSidebar")
                  : sidebarMode === "icons"
                    ? t("app.hideSidebar")
                    : t("app.showSidebar")
                : topNavHidden
                  ? t("app.showNavigation")
                  : t("app.hideNavigation")
            }
            aria-label={
              isSidebar
                ? t("app.toggleSidebar")
                : topNavHidden
                  ? t("app.showNavigation")
                  : t("app.hideNavigation")
            }
            className="inline-flex items-center justify-center rounded-aura-md shrink-0 cursor-pointer transition-opacity hover:opacity-90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            <AuraDeskLogo size={34} animated={false} />
          </button>
          {/* The way back to a folded navigation. */}
          {!isSidebar && topNavHidden && (
            <button
              type="button"
              onClick={() => setTopNavHidden(false)}
              aria-label={t("app.showNavigation")}
              title={t("app.showNavigation")}
              data-testid="app-shell-show-nav"
              className="inline-flex h-9 w-9 items-center justify-center rounded-aura-md aura-glass-pill text-slate-300 hover:text-aura-accent cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
            >
              <PanelTop className="aura-icon-md" aria-hidden="true" />
            </button>
          )}
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2.5">
              <h1
                translate="no"
                className="hidden md:block text-base font-extrabold tracking-tight aura-brand-gradient bg-clip-text text-transparent"
              >
                {t("app.title")}
              </h1>
              {/* Floating core info menu */}
              <div className="relative" ref={coreMenuRef}>
                <button
                  type="button"
                  onClick={() => setCoreMenuOpen((v) => !v)}
                  aria-label={t("app.aiCoreInfo")}
                  title={t("app.aiCoreInfo")}
                  className="inline-flex h-5 w-5 items-center justify-center rounded-full bg-slate-800/70 text-slate-400 hover:text-sky-300 hover:bg-slate-700/70 transition-colors cursor-pointer"
                >
                  <ChevronRight className={`aura-icon-xs transition-transform duration-200 ${coreMenuOpen ? "rotate-90" : ""}`} aria-hidden="true" />
                </button>
                {coreMenuOpen && (
                  <div className="absolute top-7 left-0 z-50 min-w-[220px] rounded-aura-md border border-slate-700/60 bg-slate-950/90 backdrop-blur-xl shadow-2xl p-3 flex flex-col gap-2">
                    <Badge variant="success" className="rounded-full px-2.5 py-0.5 text-aura-xs w-fit">
                      <span aria-hidden="true" className="h-1.5 w-1.5 rounded-full bg-emerald-400 animate-pulse" />
                      {inTauri ? t("app.connectedTauri") : t("app.connectedBrowser")}
                    </Badge>
                    {!isAuraCockpit && (
                      <p className="text-xs text-slate-400">{t("app.subtitle")}</p>
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          <button
            type="button"
            onClick={() => setCommandPaletteOpen(true)}
            aria-label={t("commandPalette.title")}
            title={t("commandPalette.title")}
            className="inline-flex h-9 items-center gap-2 rounded-aura-md aura-glass-pill px-3 text-xs font-medium text-slate-300 hover:text-aura-accent cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            <Search className="aura-icon-sm" aria-hidden="true" />
            <span className="hidden sm:inline">{t("commandPalette.button")}</span>
            <kbd className="hidden sm:inline rounded bg-slate-800/80 px-1.5 py-0.5 font-mono text-aura-2xs text-slate-400">
              {t("commandPalette.shortcut")}
            </kbd>
          </button>
          <button
            type="button"
            onClick={() => void handleToggleCompactFromPalette()}
            aria-label={t("app.compactMode")}
            title={t("app.compactMode")}
            className="inline-flex h-9 w-9 items-center justify-center rounded-aura-md aura-glass-pill text-slate-300 hover:text-aura-accent cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            <PictureInPicture2 className="aura-icon-md" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={() => void handleQuickThemeToggle()}
            aria-label={t("app.toggleTheme")}
            title={t("app.toggleTheme")}
            className="inline-flex h-9 w-9 items-center justify-center rounded-aura-md aura-glass-pill text-slate-300 hover:text-aura-accent cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            {isLightTheme ? (
              <Moon className="aura-icon-md" aria-hidden="true" />
            ) : (
              <Sun className="aura-icon-md" aria-hidden="true" />
            )}
          </button>
          <button
            type="button"
            onClick={handleToggleNavLayout}
            aria-label={isSidebar ? t("app.navTop") : t("app.navSidebar")}
            title={isSidebar ? t("app.navTop") : t("app.navSidebar")}
            data-testid="app-shell-toggle-nav-layout"
            className="inline-flex h-9 w-9 items-center justify-center rounded-aura-md aura-glass-pill text-slate-300 hover:text-aura-accent cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            {isSidebar ? (
              <PanelTop className="aura-icon-md" aria-hidden="true" />
            ) : (
              <PanelLeft className="aura-icon-md" aria-hidden="true" />
            )}
          </button>
          <div className="inline-flex rounded-aura-md aura-glass-pill p-1">
            <button
              type="button"
              onClick={() => void handleLanguageChange("pt-BR")}
              className={`px-3 py-1 rounded-aura-sm text-xs font-semibold transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus ${
                isPt
                  ? "bg-aura-accent text-aura-inverse shadow-sm"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              pt-BR
            </button>
            <button
              type="button"
              onClick={() => void handleLanguageChange("en")}
              className={`px-3 py-1 rounded-aura-sm text-xs font-semibold transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus ${
                !isPt
                  ? "bg-aura-accent text-aura-inverse shadow-sm"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              en
            </button>
          </div>
        </div>
      </header>

      <div className="fixed bottom-20 md:bottom-6 right-4 z-50 max-w-[calc(100vw-2rem)]">
        <Toast
          open={Boolean(statusBanner)}
          message={statusBanner?.text ?? ""}
          variant={statusBanner?.isError ? "error" : "info"}
          onClose={() => setStatusBanner(null)}
        />
      </div>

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
            className="mx-auto mt-3 flex w-full max-w-6xl flex-wrap items-center justify-between gap-3 rounded-aura-lg border border-indigo-500/35 bg-indigo-500/10 px-4 py-2.5 text-xs text-slate-100"
          >
            <div className="flex min-w-0 flex-1 items-center gap-2.5">
              {updateState.status === "downloading" ||
              updateState.status === "verifying" ||
              updateState.status === "installing" ? (
                <RefreshCw className="aura-icon-md shrink-0 animate-spin text-indigo-300" />
              ) : (
                <Download className="aura-icon-md shrink-0 text-indigo-300" />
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
                  className="rounded-aura-md px-3 py-1 text-xs font-semibold"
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
                className="rounded-aura-sm p-1 text-slate-400 transition-colors hover:bg-slate-800/70 hover:text-slate-200"
              >
                <X className="aura-icon-sm" />
              </button>
            </div>
          </div>
        )}

      {isSidebar ? (
        <div className="flex flex-1 flex-col md:flex-row min-h-0">
          {renderNavSection()}
          {renderMainContent()}
        </div>
      ) : (
        <>
          {renderNavSection()}
          {renderMainContent()}
        </>
      )}

      <Dialog
        open={mobileNavOpen}
        onClose={() => setMobileNavOpen(false)}
        title={t("nav.moreTitle")}
        className="max-w-sm"
      >
        <div className="flex flex-col gap-5">
          {(["intelligence", "productivity", "system"] as const).map((group) => {
            const items = mobileMoreItems.filter((item) => item.group === group);
            if (items.length === 0) return null;
            return (
              <div key={group} className="flex flex-col gap-1">
                <div className="px-1 text-aura-2xs font-semibold uppercase tracking-wider text-aura-text-muted">
                  {t(`nav.groups.${group}`)}
                </div>
                {items.map(({ key, label, icon: Icon, badge }) => (
                  <button
                    key={key}
                    type="button"
                    onClick={() => {
                      selectTab(key);
                      setMobileNavOpen(false);
                    }}
                    aria-current={selectedNavTab === key ? "page" : undefined}
                    className={`flex items-center gap-3 rounded-aura-md px-3 py-2.5 text-sm font-medium transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus ${
                      selectedNavTab === key
                        ? "bg-aura-accent/15 text-aura-accent"
                        : "text-aura-secondary hover:bg-aura-muted/40 hover:text-aura-primary"
                    }`}
                  >
                    <Icon className="aura-icon-md shrink-0" aria-hidden="true" />
                    <span className="truncate">{label}</span>
                    {badge !== undefined && (
                      <Badge variant="info" className="ml-auto rounded-full px-2 py-0.5 text-aura-xs tabular-nums">
                        {badge}
                      </Badge>
                    )}
                  </button>
                ))}
              </div>
            );
          })}
        </div>
      </Dialog>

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
