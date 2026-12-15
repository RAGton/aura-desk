import { useTranslation } from "react-i18next";
import {
  Bell,
  Cpu,
  Menu,
  PictureInPicture2,
  Search,
  SlidersHorizontal,
  Timer,
} from "lucide-react";

import { Badge } from "../../components/ui";
import { cn } from "../../lib/utils";
import { getDomainForTab, NAV_DOMAINS, NAV_ITEMS, type TabKey } from "./navigation";

export interface TopContextBarProps {
  activeTab: TabKey;
  onSelectTab: (tab: TabKey) => void;
  onOpenMobileMenu: () => void;
  activeSessionTitle?: string | null;
  activeProviderLabel?: string | null;
  activePomodoroClock?: string | null;
  pendingAlertsCount?: number;
  customizingDashboard?: boolean;
  onToggleDashboardCustomizer?: () => void;
  onOpenCommandPalette: () => void;
  onToggleCompact: () => void;
}

export function TopContextBar({
  activeTab,
  onSelectTab,
  onOpenMobileMenu,
  activeSessionTitle,
  activeProviderLabel,
  activePomodoroClock,
  pendingAlertsCount = 0,
  customizingDashboard = false,
  onToggleDashboardCustomizer,
  onOpenCommandPalette,
  onToggleCompact,
}: TopContextBarProps) {
  const { t } = useTranslation();

  const domainKey = getDomainForTab(activeTab);
  const domainDef = NAV_DOMAINS.find((d) => d.key === domainKey);
  const itemDef = NAV_ITEMS.find((i) => i.key === activeTab);

  return (
    <header
      data-testid="top-context-bar"
      className="relative z-30 flex h-12 shrink-0 items-center justify-between gap-3 border-b border-aura-border/15 bg-aura-surface/90 px-3 sm:px-5 backdrop-blur-md"
    >
      {/* Left: Mobile drawer trigger + Breadcrumb + Active context */}
      <div className="flex min-w-0 flex-1 items-center gap-2.5">
        <button
          type="button"
          onClick={onOpenMobileMenu}
          aria-label={t("nav.openMenu")}
          data-testid="mobile-menu-btn"
          className="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-aura-md border border-aura-border/20 bg-aura-elevated/60 text-aura-secondary hover:text-aura-primary md:hidden cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
        >
          <Menu className="h-4 w-4" aria-hidden="true" />
        </button>

        <div className="flex min-w-0 items-center gap-1.5 text-xs">
          {domainDef && (
            <span className="hidden sm:inline text-aura-text-muted font-medium truncate">
              {t(domainDef.labelKey)}
            </span>
          )}
          {domainDef && itemDef && (
            <span className="hidden sm:inline text-aura-text-muted/60" aria-hidden="true">
              /
            </span>
          )}
          {itemDef && (
            <span className="font-semibold text-aura-primary truncate">
              {t(itemDef.labelKey)}
            </span>
          )}
        </div>

        {activeSessionTitle && activeTab === "hermes" && (
          <Badge
            variant="neutral"
            className="hidden lg:inline-flex max-w-[180px] truncate rounded-full px-2 py-0.5 text-[11px]"
          >
            {activeSessionTitle}
          </Badge>
        )}

        {activeProviderLabel && (
          <Badge
            variant="default"
            data-testid="top-bar-provider-badge"
            className="hidden xl:inline-flex max-w-[200px] truncate rounded-full px-2 py-0.5 text-[11px]"
          >
            <Cpu className="h-3 w-3 shrink-0" aria-hidden="true" />
            <span className="truncate">{activeProviderLabel}</span>
          </Badge>
        )}
      </div>

      {/* Right: Live status pills + contextual actions + Command Palette + Compact */}
      <div className="flex shrink-0 items-center gap-1.5">
        {activePomodoroClock && activeTab !== "pomodoro" && (
          <button
            type="button"
            onClick={() => onSelectTab("pomodoro")}
            className="inline-flex h-8 items-center gap-1.5 rounded-aura-md border border-aura-warning/35 bg-aura-warning/10 px-2.5 text-xs font-semibold text-aura-warning tabular-nums hover:bg-aura-warning/20 cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            <Timer className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{activePomodoroClock}</span>
          </button>
        )}

        {pendingAlertsCount > 0 && activeTab !== "reminders" && (
          <button
            type="button"
            onClick={() => onSelectTab("reminders")}
            aria-label={t("nav.reminders")}
            className="inline-flex h-8 items-center gap-1 rounded-aura-md border border-aura-danger/35 bg-aura-danger/10 px-2 text-xs font-semibold text-aura-danger tabular-nums hover:bg-aura-danger/20 cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
          >
            <Bell className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{pendingAlertsCount}</span>
          </button>
        )}

        {activeTab === "dashboard" && onToggleDashboardCustomizer && (
          <button
            type="button"
            onClick={onToggleDashboardCustomizer}
            className={cn(
              "inline-flex h-8 items-center gap-1.5 rounded-aura-md border px-2.5 text-xs font-semibold transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus",
              customizingDashboard
                ? "border-transparent bg-aura-accent text-aura-inverse"
                : "border-aura-border/25 bg-aura-elevated/60 text-aura-secondary hover:text-aura-primary",
            )}
          >
            <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
            <span className="hidden sm:inline">
              {customizingDashboard
                ? t("dashboard.closeCustomizer")
                : t("dashboard.customizeLayout")}
            </span>
          </button>
        )}

        <button
          type="button"
          onClick={onOpenCommandPalette}
          aria-label={t("commandPalette.title")}
          title={t("commandPalette.title")}
          data-testid="top-bar-command-palette"
          className="inline-flex h-8 items-center gap-2 rounded-aura-md border border-aura-border/25 bg-aura-elevated/60 px-2.5 text-xs font-medium text-aura-secondary hover:border-aura-border-strong/50 hover:text-aura-primary transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
        >
          <Search className="h-3.5 w-3.5" aria-hidden="true" />
          <span className="hidden sm:inline">{t("commandPalette.button")}</span>
          <kbd className="hidden sm:inline rounded-aura-sm bg-aura-surface px-1.5 py-0.5 font-mono text-[10px] text-aura-text-muted">
            {t("commandPalette.shortcut")}
          </kbd>
        </button>

        <button
          type="button"
          onClick={onToggleCompact}
          aria-label={t("app.compactMode")}
          title={t("app.compactMode")}
          className="inline-flex h-8 w-8 items-center justify-center rounded-aura-md border border-aura-border/25 bg-aura-elevated/60 text-aura-secondary hover:border-aura-border-strong/50 hover:text-aura-primary transition-colors cursor-pointer touch-manipulation focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
        >
          <PictureInPicture2 className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
    </header>
  );
}
