import {
  BarChart3,
  Bell,
  BookOpen,
  Bot,
  Brain,
  Cpu,
  Kanban,
  LayoutDashboard,
  MessageSquareText,
  Settings,
  Timer,
  type LucideIcon,
} from "lucide-react";

export type TabKey =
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

export type NavDomainKey = "workspace" | "execution" | "intelligence" | "system";

export interface NavItemConfig {
  key: TabKey;
  domain: NavDomainKey;
  labelKey: string;
  icon: LucideIcon;
  shortcut: string;
}

export const NAV_DOMAINS: ReadonlyArray<{
  key: NavDomainKey;
  labelKey: string;
  collapsible: boolean;
}> = [
  { key: "workspace", labelKey: "nav.groups.workspace", collapsible: true },
  { key: "execution", labelKey: "nav.groups.execution", collapsible: true },
  { key: "intelligence", labelKey: "nav.groups.intelligence", collapsible: true },
  { key: "system", labelKey: "nav.groups.system", collapsible: false },
];

export const NAV_ITEMS: ReadonlyArray<NavItemConfig> = [
  // 1. Workspace
  { key: "hermes", domain: "workspace", labelKey: "nav.hermes", icon: Bot, shortcut: "g a" },
  { key: "dashboard", domain: "workspace", labelKey: "nav.dashboard", icon: LayoutDashboard, shortcut: "g d" },

  // 2. Execução
  { key: "kanban", domain: "execution", labelKey: "nav.kanban", icon: Kanban, shortcut: "g k" },
  { key: "pomodoro", domain: "execution", labelKey: "nav.pomodoro", icon: Timer, shortcut: "g p" },
  { key: "reminders", domain: "execution", labelKey: "nav.reminders", icon: Bell, shortcut: "g r" },
  { key: "reports", domain: "execution", labelKey: "nav.reports", icon: BarChart3, shortcut: "g m" },

  // 3. Inteligência
  { key: "sessions", domain: "intelligence", labelKey: "nav.sessions", icon: MessageSquareText, shortcut: "g s" },
  { key: "hindsight", domain: "intelligence", labelKey: "nav.hindsight", icon: Brain, shortcut: "g h" },
  { key: "knowledge", domain: "intelligence", labelKey: "nav.knowledge", icon: BookOpen, shortcut: "g l" },
  { key: "agents", domain: "intelligence", labelKey: "nav.agents", icon: Cpu, shortcut: "g g" },

  // 4. Sistema
  { key: "settings", domain: "system", labelKey: "nav.settings", icon: Settings, shortcut: "g ," },
];

export function initialTabFromLocation(): TabKey {
  if (typeof window === "undefined") return "hermes";
  const path = window.location.pathname.replace(/^\//, "").toLowerCase();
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

export function tabToPath(tab: TabKey): string {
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

export function getDomainForTab(tab: TabKey): NavDomainKey {
  return NAV_ITEMS.find((item) => item.key === tab)?.domain ?? "workspace";
}
