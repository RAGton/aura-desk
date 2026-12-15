import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Sun,
  X,
} from "lucide-react";

import { AuraDeskLogo } from "../../components/AuraDeskLogo";
import { Badge } from "../../components/ui";
import { cn } from "../../lib/utils";
import {
  NAV_DOMAINS,
  NAV_ITEMS,
  type NavDomainKey,
  type TabKey,
} from "./navigation";

export type SidebarMode = "expanded" | "compact";

export interface SidebarProjectSummary {
  id: string;
  name: string;
  bankId?: string | null;
}

export interface SidebarNavProps {
  activeTab: TabKey;
  onSelectTab: (tab: TabKey) => void;
  sidebarMode: SidebarMode;
  onToggleSidebarMode: () => void;
  mobileOpen: boolean;
  onCloseMobile: () => void;
  badges: Partial<Record<TabKey, string | number | undefined>>;
  hasPendingUpdate?: boolean;
  activeSessionTitle?: string;
  activeProjectName?: string | null;
  recentProjects?: SidebarProjectSummary[];
  currentLang: string;
  onChangeLang: (lang: "pt-BR" | "en") => void;
  isLightTheme: boolean;
  onToggleTheme: () => void;
}

const COLLAPSED_GROUPS_KEY = "auradesk_sidebar_collapsed_groups_v1";

function loadCollapsedGroups(): Record<string, boolean> {
  if (typeof localStorage === "undefined") return {};
  try {
    const raw = localStorage.getItem(COLLAPSED_GROUPS_KEY);
    return raw ? (JSON.parse(raw) as Record<string, boolean>) : {};
  } catch {
    return {};
  }
}

export function SidebarNav({
  activeTab,
  onSelectTab,
  sidebarMode,
  onToggleSidebarMode,
  mobileOpen,
  onCloseMobile,
  badges,
  hasPendingUpdate = false,
  activeSessionTitle,
  activeProjectName,
  recentProjects = [],
  currentLang,
  onChangeLang,
  isLightTheme,
  onToggleTheme,
}: SidebarNavProps) {
  const { t } = useTranslation();
  const [collapsedGroups, setCollapsedGroups] =
    useState<Record<string, boolean>>(loadCollapsedGroups);

  const isCompact = sidebarMode === "compact" && !mobileOpen;
  const isPt = currentLang.startsWith("pt");

  useEffect(() => {
    if (!mobileOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onCloseMobile();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [mobileOpen, onCloseMobile]);

  const toggleGroup = (domain: NavDomainKey) => {
    setCollapsedGroups((prev) => {
      const next = { ...prev, [domain]: !prev[domain] };
      try {
        localStorage.setItem(COLLAPSED_GROUPS_KEY, JSON.stringify(next));
      } catch {
        // ignore storage write errors
      }
      return next;
    });
  };

  const handleItemClick = (tab: TabKey) => {
    onSelectTab(tab);
    if (mobileOpen) {
      onCloseMobile();
    }
  };

  const primaryDomains = NAV_DOMAINS.filter((d) => d.key !== "system");
  const systemItems = NAV_ITEMS.filter((i) => i.domain === "system");

  const sidebarContent = (
    <div className="flex h-full flex-col justify-between min-h-0">
      {/* Brand Header */}
      <div
        className={cn(
          "flex h-12 shrink-0 items-center border-b border-aura-border/15 px-3",
          isCompact ? "justify-center" : "justify-between gap-2",
        )}
      >
        <button
          type="button"
          onClick={() => handleItemClick("hermes")}
          title={t("app.title")}
          aria-label={t("app.title")}
          className="inline-flex items-center gap-2.5 min-w-0 rounded-aura-md p-1 transition-opacity hover:opacity-90 cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
        >
          <AuraDeskLogo size={26} animated={false} />
          {!isCompact && (
            <span
              translate="no"
              className="text-sm font-bold tracking-tight text-aura-primary truncate"
            >
              {t("app.title")}
            </span>
          )}
        </button>

        {mobileOpen ? (
          <button
            type="button"
            onClick={onCloseMobile}
            aria-label={t("nav.closeMenu")}
            data-testid="mobile-drawer-close"
            className="inline-flex h-8 w-8 items-center justify-center rounded-aura-md text-aura-secondary hover:bg-aura-muted/50 hover:text-aura-primary cursor-pointer md:hidden focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        ) : (
          !isCompact && (
            <button
              type="button"
              onClick={onToggleSidebarMode}
              aria-label={t("nav.collapseSidebar")}
              title={t("nav.collapseSidebar")}
              data-testid="sidebar-collapse-btn"
              className="hidden md:inline-flex h-7 w-7 items-center justify-center rounded-aura-sm text-aura-text-muted hover:bg-aura-muted/50 hover:text-aura-primary cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
            >
              <PanelLeftClose className="h-4 w-4" aria-hidden="true" />
            </button>
          )
        )}
      </div>

      {/* Scrollable Navigation Domains */}
      <div className="flex-1 min-h-0 overflow-y-auto aura-scrollbar px-2.5 py-3 space-y-4">
        {isCompact && (
          <div className="hidden md:flex justify-center pb-1">
            <button
              type="button"
              onClick={onToggleSidebarMode}
              aria-label={t("nav.expandSidebar")}
              title={t("nav.expandSidebar")}
              data-testid="sidebar-expand-btn"
              className="inline-flex h-8 w-8 items-center justify-center rounded-aura-md text-aura-text-muted hover:bg-aura-muted/50 hover:text-aura-primary cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
            >
              <PanelLeftOpen className="h-4 w-4" aria-hidden="true" />
            </button>
          </div>
        )}

        {primaryDomains.map((domain) => {
          const items = NAV_ITEMS.filter((item) => item.domain === domain.key);
          const isGroupCollapsed = !isCompact && Boolean(collapsedGroups[domain.key]);

          return (
            <div key={domain.key} className="space-y-1">
              {!isCompact ? (
                <button
                  type="button"
                  onClick={() => toggleGroup(domain.key)}
                  aria-expanded={!isGroupCollapsed}
                  data-testid={`nav-group-toggle-${domain.key}`}
                  className="flex w-full items-center justify-between px-2 py-1 text-[10px] font-semibold uppercase tracking-wider text-aura-text-muted hover:text-aura-secondary cursor-pointer rounded-aura-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
                >
                  <span>{t(domain.labelKey)}</span>
                  {isGroupCollapsed ? (
                    <ChevronRight className="h-3 w-3" aria-hidden="true" />
                  ) : (
                    <ChevronDown className="h-3 w-3" aria-hidden="true" />
                  )}
                </button>
              ) : (
                <div className="mx-2 my-1.5 border-t border-aura-border/15" aria-hidden="true" />
              )}

              {!isGroupCollapsed && (
                <div className="space-y-0.5">
                  {items.map((item) => {
                    const Icon = item.icon;
                    const active = activeTab === item.key;
                    const badge = badges[item.key];
                    const label = t(item.labelKey);

                    return (
                      <button
                        key={item.key}
                        type="button"
                        onClick={() => handleItemClick(item.key)}
                        aria-current={active ? "page" : undefined}
                        aria-label={isCompact ? label : undefined}
                        title={isCompact ? `${label} (${item.shortcut})` : undefined}
                        data-testid={`nav-item-${item.key}`}
                        className={cn(
                          "group relative flex w-full items-center rounded-aura-md text-xs font-medium transition-colors duration-150 cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus",
                          isCompact
                            ? "justify-center h-10 px-0"
                            : "justify-between gap-2 px-2.5 py-2",
                          active
                            ? "bg-aura-accent/15 text-aura-accent ring-1 ring-aura-accent/30 font-semibold"
                            : "text-aura-secondary hover:bg-aura-muted/50 hover:text-aura-primary",
                        )}
                      >
                        <span className="flex items-center gap-2.5 min-w-0">
                          <Icon className="h-4 w-4 shrink-0" aria-hidden="true" />
                          {!isCompact && <span className="truncate">{label}</span>}
                        </span>

                        {badge !== undefined && !isCompact && (
                          <Badge
                            variant={active ? "default" : "neutral"}
                            className="rounded-full px-2 py-0 text-[10px] tabular-nums shrink-0"
                          >
                            {badge}
                          </Badge>
                        )}

                        {badge !== undefined && isCompact && (
                          <span
                            aria-hidden="true"
                            className="absolute top-1.5 right-1.5 h-2 w-2 rounded-full bg-aura-accent"
                          />
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          );
        })}

        {/* Contextual Active Workspace Strip (expanded only, bounded to max 3 projects) */}
        {!isCompact && (activeProjectName || activeSessionTitle || recentProjects.length > 0) && (
          <div
            data-testid="sidebar-context-strip"
            className="mt-3 rounded-aura-md border border-aura-border/15 bg-aura-elevated/60 p-2.5 space-y-2"
          >
            <div className="text-[10px] font-semibold uppercase tracking-wider text-aura-text-muted">
              {t("nav.activeContext")}
            </div>
            <button
              type="button"
              onClick={() => handleItemClick("hermes")}
              className="flex w-full items-center gap-2 rounded-aura-sm px-1.5 py-1 text-left text-[11px] text-aura-primary hover:bg-aura-muted/40 transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
            >
              <FolderOpen className="h-3.5 w-3.5 text-aura-accent shrink-0" aria-hidden="true" />
              <span className="truncate font-medium">
                {activeProjectName || activeSessionTitle || t("nav.generalContext")}
              </span>
            </button>
            {recentProjects.length > 0 && (
              <div className="flex flex-wrap gap-1 pt-0.5">
                {recentProjects.slice(0, 3).map((proj) => (
                  <button
                    key={proj.id}
                    type="button"
                    onClick={() => handleItemClick("kanban")}
                    className="max-w-full truncate rounded-aura-sm border border-aura-border/20 bg-aura-surface px-1.5 py-0.5 text-[10px] text-aura-secondary hover:border-aura-accent/40 hover:text-aura-primary cursor-pointer"
                  >
                    {proj.name}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
      </div>

      {/* System Footer: Settings + Compact Theme/Language Controls */}
      <div className="shrink-0 border-t border-aura-border/15 p-2.5 space-y-2">
        {systemItems.map((item) => {
          const Icon = item.icon;
          const active = activeTab === item.key;
          const label = t(item.labelKey);
          return (
            <button
              key={item.key}
              type="button"
              onClick={() => handleItemClick(item.key)}
              aria-current={active ? "page" : undefined}
              aria-label={isCompact ? label : undefined}
              title={isCompact ? `${label} (${item.shortcut})` : undefined}
              data-testid={`nav-item-${item.key}`}
              className={cn(
                "relative flex w-full items-center rounded-aura-md text-xs font-medium transition-colors duration-150 cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus",
                isCompact
                  ? "justify-center h-10 px-0"
                  : "justify-between gap-2 px-2.5 py-2",
                active
                  ? "bg-aura-accent/15 text-aura-accent ring-1 ring-aura-accent/30 font-semibold"
                  : "text-aura-secondary hover:bg-aura-muted/50 hover:text-aura-primary",
              )}
            >
              <span className="flex items-center gap-2.5 min-w-0">
                <Icon className="h-4 w-4 shrink-0" aria-hidden="true" />
                {!isCompact && <span className="truncate">{label}</span>}
              </span>
              {hasPendingUpdate && (
                <span
                  aria-hidden="true"
                  className="h-2 w-2 shrink-0 rounded-full bg-aura-accent-secondary animate-pulse"
                />
              )}
            </button>
          );
        })}

        <div
          className={cn(
            "flex items-center gap-1.5 pt-1",
            isCompact ? "flex-col" : "justify-between",
          )}
        >
          <button
            type="button"
            onClick={onToggleTheme}
            aria-label={t("app.toggleTheme")}
            title={t("app.toggleTheme")}
            className="inline-flex h-8 w-8 items-center justify-center rounded-aura-md border border-aura-border/20 bg-aura-elevated/60 text-aura-secondary hover:text-aura-primary hover:border-aura-border-strong/40 transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            {isLightTheme ? (
              <Moon className="h-3.5 w-3.5" aria-hidden="true" />
            ) : (
              <Sun className="h-3.5 w-3.5" aria-hidden="true" />
            )}
          </button>

          {!isCompact && (
            <div className="inline-flex rounded-aura-md border border-aura-border/20 bg-aura-elevated/60 p-0.5">
              <button
                type="button"
                onClick={() => onChangeLang("pt-BR")}
                className={cn(
                  "px-2 py-1 rounded-aura-sm text-[11px] font-semibold transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus",
                  isPt
                    ? "bg-aura-accent text-aura-inverse shadow-sm"
                    : "text-aura-text-muted hover:text-aura-primary",
                )}
              >
                pt-BR
              </button>
              <button
                type="button"
                onClick={() => onChangeLang("en")}
                className={cn(
                  "px-2 py-1 rounded-aura-sm text-[11px] font-semibold transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus",
                  !isPt
                    ? "bg-aura-accent text-aura-inverse shadow-sm"
                    : "text-aura-text-muted hover:text-aura-primary",
                )}
              >
                en
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );

  return (
    <>
      {/* Desktop & Tablet persistent sidebar */}
      <nav
        aria-label={t("app.title")}
        data-testid="app-sidebar"
        data-sidebar-mode={sidebarMode}
        className={cn(
          "hidden md:flex flex-col shrink-0 border-r border-aura-border/15 bg-aura-surface transition-[width] duration-200",
          isCompact ? "w-16" : "w-60",
        )}
      >
        {sidebarContent}
      </nav>

      {/* Mobile Drawer Overlay (< 768px) */}
      {mobileOpen && (
        <div
          className="fixed inset-0 z-50 flex md:hidden bg-aura-overlay/75 backdrop-blur-sm"
          onClick={(e) => {
            if (e.target === e.currentTarget) onCloseMobile();
          }}
        >
          <nav
            aria-label={t("app.title")}
            data-testid="app-sidebar-mobile-drawer"
            className="flex h-full w-[280px] max-w-[85vw] flex-col border-r border-aura-border/25 bg-aura-surface shadow-aura-elevated"
          >
            {sidebarContent}
          </nav>
        </div>
      )}
    </>
  );
}
