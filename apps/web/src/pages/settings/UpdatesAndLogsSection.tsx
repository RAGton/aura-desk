import { useTranslation } from "react-i18next";
import { Download, FolderOpen, RefreshCw, Terminal } from "lucide-react";

import { Badge, Button } from "@/components/ui";
import type { UpdateStateSnapshot } from "@/lib/ipc";
import { cn } from "@/lib/utils";

export interface UpdatesAndLogsSectionProps {
  updateState: UpdateStateSnapshot | null;
  appVersion: string;
  autoUpdateEnabled: boolean;
  checkingUpdate: boolean;
  logsTail: string[] | null;
  logsOpenedPath: string | null;
  onCheckUpdates: () => void;
  onInstallUpdate: () => void;
  onOpenLogsDir: () => void;
  onRefreshDiagnostics: () => void;
  className?: string;
}

export function formatUpdateStatusMessage(
  t: (key: string, opts?: Record<string, unknown>) => string,
  state: UpdateStateSnapshot | null
): string {
  if (!state || state.status === "idle" || state.status === "up_to_date") {
    return t("settings.updates.upToDate", {
      version: state?.currentVersion ?? "0.2.2",
    });
  }
  const version = state.latestVersion ?? state.currentVersion;
  switch (state.status) {
    case "checking":
      return t("settings.updates.checking");
    case "available":
      return t("settings.updates.available", { version });
    case "downloading":
      return t("settings.updates.downloading", {
        version,
        pct: state.progressPct,
      });
    case "verifying":
      return t("settings.updates.verifying", { version });
    case "installing":
      return t("settings.updates.installing", { version });
    case "error":
      return t("settings.updates.error", {
        message: state.errorMessage
          ? t(state.errorMessage, { defaultValue: state.errorMessage })
          : "",
      });
  }
}

export function UpdatesAndLogsSection({
  updateState,
  appVersion,
  autoUpdateEnabled,
  checkingUpdate,
  logsTail,
  logsOpenedPath,
  onCheckUpdates,
  onInstallUpdate,
  onOpenLogsDir,
  onRefreshDiagnostics,
  className,
}: UpdatesAndLogsSectionProps) {
  const { t } = useTranslation();

  return (
    <section
      aria-label={t("settings.updates.title")}
      className={cn("lg:col-span-2 rounded-aura-lg aura-glass p-5 space-y-4", className)}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h3 className="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-indigo-400">
          <span className="rounded-aura-sm bg-indigo-500/15 p-1.5">
            <RefreshCw className="aura-icon-sm text-indigo-400" />
          </span>
          {t("settings.updates.title")}
        </h3>
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant="default" className="rounded-full px-2.5 py-0.5 font-mono text-aura-xs">
            {t("settings.updates.currentVersion")}: v
            {updateState?.currentVersion ?? appVersion}
          </Badge>
          <Badge
            variant={autoUpdateEnabled ? "success" : "warning"}
            className="rounded-full px-2.5 py-0.5 text-aura-xs"
          >
            {autoUpdateEnabled
              ? t("settings.updates.autoUpdateEnabled")
              : t("settings.updates.autoUpdateDisabled")}
          </Badge>
        </div>
      </div>

      <p className="text-xs text-aura-text-muted">{t("settings.updates.description")}</p>

      <div className="flex flex-wrap items-center justify-between gap-3 rounded-aura-md border border-aura-border/40 bg-aura-surface/70 px-4 py-3">
        <div className="min-w-0 flex-1 space-y-1.5">
          <p className="text-xs font-medium text-aura-primary">
            {formatUpdateStatusMessage(t, updateState)}
          </p>
          {updateState?.status === "downloading" && (
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-aura-muted/60">
              <div
                className="h-full bg-indigo-500 transition-all duration-300"
                style={{ width: `${Math.max(4, updateState.progressPct)}%` }}
              />
            </div>
          )}
          <p className="text-aura-xs text-aura-text-muted">
            {updateState?.lastCheckedAt
              ? t("settings.updates.lastChecked", {
                  time: new Date(updateState.lastCheckedAt).toLocaleString(),
                })
              : t("settings.updates.neverChecked")}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            disabled={checkingUpdate}
            onClick={onCheckUpdates}
            className="rounded-aura-md text-xs font-semibold"
          >
            <RefreshCw
              className={`aura-icon-sm ${checkingUpdate ? "animate-spin" : ""}`}
            />
            {checkingUpdate
              ? t("settings.updates.checking")
              : t("settings.updates.checkButton")}
          </Button>

          {(updateState?.status === "available" ||
            (updateState?.status === "error" && Boolean(updateState.latestVersion))) && (
            <Button
              size="sm"
              variant="primary"
              disabled={checkingUpdate}
              onClick={onInstallUpdate}
              className="rounded-aura-md text-xs font-semibold"
            >
              <Download className="aura-icon-sm" />
              {updateState.status === "error"
                ? t("settings.updates.retryButton")
                : t("settings.updates.installButton")}
            </Button>
          )}

          <Button
            size="sm"
            variant="secondary"
            onClick={onOpenLogsDir}
            className="rounded-aura-md text-xs font-semibold"
          >
            <FolderOpen className="aura-icon-sm" />
            {t("settings.updates.openLogs")}
          </Button>
        </div>
      </div>

      {logsOpenedPath && (
        <p className="text-aura-xs text-emerald-400">
          {t("settings.updates.openedLogs", { path: logsOpenedPath })}
        </p>
      )}

      <div className="space-y-2">
        <div className="flex items-center justify-between">
          <span className="flex items-center gap-1.5 text-xs font-medium text-aura-secondary">
            <Terminal className="aura-icon-sm text-aura-text-muted" />
            {t("settings.updates.logsTitle")}
          </span>
          <Button
            size="sm"
            variant="secondary"
            onClick={onRefreshDiagnostics}
            className="rounded-aura-sm px-2.5 py-1 text-aura-xs"
          >
            {t("settings.updates.refreshLogs")}
          </Button>
        </div>
        <pre className="max-h-40 overflow-auto rounded-aura-md border border-aura-border/40 bg-aura-surface/75 p-3 font-mono text-aura-xs leading-relaxed text-aura-secondary">
          {logsTail && logsTail.length > 0
            ? logsTail.join("\n")
            : t("settings.updates.logsEmpty")}
        </pre>
      </div>
    </section>
  );
}
