import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AlertTriangle,
  CheckCircle,
  Download,
  Eye,
  GitBranch,
  Key,
  Layers,
  Lock,
  Play,
  Plus,
  RefreshCw,
  Shield,
  Trash2,
  XCircle,
} from "lucide-react";

import { Badge, Button, Toast } from "@/components/ui";
import { localizeError } from "@/lib/errors";
import {
  ipc,
  type PrivatePluginAuditEntry,
  type PrivatePluginManifest,
  type PrivatePluginRecord,
} from "@/lib/ipc";

export function PluginsSection() {
  const { t } = useTranslation();
  const [plugins, setPlugins] = useState<PrivatePluginRecord[]>([]);
  const [discoverable, setDiscoverable] = useState<PrivatePluginManifest[]>([]);
  const [audits, setAudits] = useState<PrivatePluginAuditEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [gitUrlInput, setGitUrlInput] = useState("");
  const [installingGit, setInstallingGit] = useState(false);
  const [secretInput, setSecretInput] = useState<{ [pluginId: string]: string }>({});
  const [hasSecretMap, setHasSecretMap] = useState<{ [pluginId: string]: boolean }>({});
  const [toast, setToast] = useState<{ text: string; isError: boolean } | null>(null);
  // A plugin can carry a secret and its own permissions: the removal asks
  // for a second click.
  const [pendingUninstallId, setPendingUninstallId] = useState<string | null>(null);

  const loadData = async () => {
    setLoading(true);
    try {
      const [list, disc, aud] = await Promise.all([
        ipc.plugins.list(),
        ipc.plugins.discover(),
        ipc.plugins.auditLog(undefined, 30),
      ]);
      setPlugins(list);
      setDiscoverable(disc);
      setAudits(aud);

      // Check secrets status
      const secretChecks: { [pid: string]: boolean } = {};
      for (const p of list) {
        try {
          secretChecks[p.id] = await ipc.plugins.hasSecret(p.id, "credentials");
        } catch {
          secretChecks[p.id] = false;
        }
      }
      setHasSecretMap(secretChecks);
    } catch (e) {
      console.error("Failed to load plugins data", e);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    loadData();
  }, []);

  const handleInstall = async (manifest: PrivatePluginManifest) => {
    try {
      // The id of the manifest — the backend knows the directory the
      // plugins live in, so the interface does not have to guess a path.
      await ipc.plugins.install(manifest.id);
      setToast({ text: t("settings.plugins.toast.installed", { name: manifest.name }), isError: false });
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.installError", { message: localizeError(e) }), isError: true });
    }
  };

  const handleInstallGit = async () => {
    const url = gitUrlInput.trim();
    if (!url) return;
    setInstallingGit(true);
    try {
      const record = await ipc.plugins.installGit(url);
      setToast({ text: t("settings.plugins.toast.gitInstalled", { name: record.name }), isError: false });
      setGitUrlInput("");
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.gitError", { message: localizeError(e) }), isError: true });
    } finally {
      setInstallingGit(false);
    }
  };

  const handleToggle = async (plugin: PrivatePluginRecord) => {
    try {
      await ipc.plugins.setEnabled(plugin.id, !plugin.enabled);
      setToast({
        text: plugin.enabled
          ? t("settings.plugins.toast.disabled", { name: plugin.name })
          : t("settings.plugins.toast.enabled", { name: plugin.name }),
        isError: false,
      });
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.toggleError", { message: localizeError(e) }), isError: true });
    }
  };

  const handlePermissionToggle = async (
    pluginId: string,
    permission: string,
    currentGranted: boolean
  ) => {
    try {
      await ipc.plugins.setPermission(pluginId, permission, !currentGranted);
      setToast({ text: t("settings.plugins.toast.permissionUpdated", { permission }), isError: false });
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.permissionError", { message: localizeError(e) }), isError: true });
    }
  };

  const handleSaveSecret = async (pluginId: string) => {
    const val = secretInput[pluginId]?.trim();
    if (!val) return;
    try {
      await ipc.plugins.setSecret(pluginId, "credentials", val);
      setSecretInput((prev) => ({ ...prev, [pluginId]: "" }));
      setToast({ text: t("settings.plugins.toast.secretSaved"), isError: false });
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.secretError", { message: localizeError(e) }), isError: true });
    }
  };

  const handleExecuteAction = async (pluginId: string, actionName: string) => {
    try {
      await ipc.plugins.executeAction({
        plugin_id: pluginId,
        action: actionName,
        params: { test: true },
        confirmed_by_user: true,
      });
      setToast({ text: t("settings.plugins.toast.actionExecuted", { action: actionName }), isError: false });
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.actionFailed", { message: localizeError(e) }), isError: true });
      loadData();
    }
  };

  const handleUninstall = async (pluginId: string) => {
    try {
      await ipc.plugins.uninstall(pluginId);
      setToast({ text: t("settings.plugins.toast.uninstalled", { id: pluginId }), isError: false });
      setPendingUninstallId(null);
      loadData();
    } catch (e) {
      setToast({ text: t("settings.plugins.toast.uninstallError", { message: localizeError(e) }), isError: true });
    }
  };

  return (
    <div className="space-y-6 text-sm">
      <div className="flex items-center justify-between pb-3 border-b border-border/40">
        <div>
          <h3 className="text-base font-medium text-foreground flex items-center gap-2">
            <Layers className="w-5 h-5 text-indigo-400" aria-hidden="true" />
            {t("settings.plugins.title")}
          </h3>
          <p className="text-xs text-muted-foreground mt-0.5">
            {t("settings.plugins.subtitle")}
          </p>
        </div>
        <Button variant="outline" size="sm" onClick={loadData} disabled={loading}>
          <RefreshCw className={`w-3.5 h-3.5 mr-1 ${loading ? "animate-spin" : ""}`} aria-hidden="true" />
          {t("settings.plugins.refresh")}
        </Button>
      </div>

      {/* Install from GitHub / Git Repository */}
      <div className="rounded-aura-sm border border-border/40 bg-card/50 p-4 space-y-3">
        <h4 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground flex items-center gap-1.5">
          <GitBranch className="w-3.5 h-3.5 text-indigo-400" aria-hidden="true" />
          {t("settings.plugins.gitTitle")}
        </h4>
        <div className="flex items-center gap-2">
          <input
            type="text"
            aria-label={t("settings.plugins.gitUrlLabel")}
            placeholder={t("settings.plugins.gitUrlPlaceholder")}
            value={gitUrlInput}
            onChange={(e) => setGitUrlInput(e.target.value)}
            className="px-3 py-1.5 text-xs rounded bg-background border border-border/50 text-foreground flex-1 focus:outline-none focus:border-indigo-500"
          />
          <Button
            size="sm"
            variant="primary"
            onClick={handleInstallGit}
            disabled={installingGit || !gitUrlInput.trim()}
          >
            <Download className={`w-3.5 h-3.5 mr-1 ${installingGit ? "animate-spin" : ""}`} aria-hidden="true" />
            {installingGit
              ? t("settings.plugins.cloning")
              : t("settings.plugins.installFromGithub")}
          </Button>
        </div>
        <p className="text-aura-xs text-muted-foreground">
          {t("settings.plugins.gitHint")}
        </p>
      </div>

      {/* Discover Local Plugins */}
      {discoverable.length > 0 && (
        <div className="rounded-aura-sm border border-border/40 bg-card/50 p-4 space-y-3">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
            {t("settings.plugins.localTitle")}
          </h4>
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            {discoverable.map((d) => {
              const installed = plugins.some((p) => p.id === d.id);
              return (
                <div
                  key={d.id}
                  className="flex items-center justify-between p-3 rounded border border-border/30 bg-background/50"
                >
                  <div>
                    <div className="font-medium text-foreground flex items-center gap-2">
                      {d.name}
                      <Badge variant="neutral" className="text-aura-2xs">
                        v{d.version}
                      </Badge>
                      <Badge variant="neutral" className="text-aura-2xs">
                        {t("settings.plugins.contractLabel")} {d.contract_version}
                      </Badge>
                    </div>
                    <p className="text-xs text-muted-foreground mt-0.5">
                      {d.description}
                    </p>
                  </div>
                  {!installed ? (
                    <Button
                      size="sm"
                      variant="primary"
                      onClick={() => handleInstall(d)}
                    >
                      <Plus className="w-3.5 h-3.5 mr-1" aria-hidden="true" />
                      {t("settings.plugins.install")}
                    </Button>
                  ) : (
                    <Badge variant="success" className="text-emerald-400 border-emerald-500/30">
                      {t("settings.plugins.installedBadge")}
                    </Badge>
                  )}
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Installed Plugins */}
      <div className="space-y-4">
        <h4 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground">
          {t("settings.plugins.installedTitle")}
        </h4>
        {plugins.length === 0 ? (
          <div className="text-center p-6 rounded-aura-sm border border-dashed border-border/50 text-muted-foreground">
            {t("settings.plugins.empty")}
          </div>
        ) : (
          plugins.map((plugin) => (
            <div
              key={plugin.id}
              className="rounded-aura-sm border border-border/40 bg-card/30 p-4 space-y-4"
            >
              <div className="flex items-start justify-between">
                <div>
                  <div className="flex items-center gap-2">
                    <span className="font-semibold text-foreground text-sm">
                      {plugin.name}
                    </span>
                    <Badge variant={plugin.enabled ? "success" : "neutral"}>
                      {plugin.enabled
                        ? t("settings.plugins.active")
                        : t("settings.plugins.disabled")}
                    </Badge>
                    <span className="text-xs text-muted-foreground">
                      v{plugin.version} ({t("settings.plugins.contractLabel")}{" "}
                      {plugin.contract_version})
                    </span>
                  </div>
                  <p className="text-xs text-muted-foreground mt-1">
                    {plugin.description}
                  </p>
                </div>

                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant={plugin.enabled ? "secondary" : "primary"}
                    onClick={() => handleToggle(plugin)}
                  >
                    {plugin.enabled
                      ? t("settings.plugins.deactivate")
                      : t("settings.plugins.activate")}
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    className="text-red-400 hover:text-red-300"
                    aria-label={t("settings.plugins.uninstall")}
                    title={
                      pendingUninstallId === plugin.id
                        ? t("settings.plugins.uninstallConfirm")
                        : t("settings.plugins.uninstall")
                    }
                    data-testid={`plugin-uninstall-${plugin.id}`}
                    onClick={() => {
                      if (pendingUninstallId === plugin.id) {
                        void handleUninstall(plugin.id);
                        return;
                      }
                      setPendingUninstallId(plugin.id);
                      window.setTimeout(
                        () =>
                          setPendingUninstallId((current) =>
                            current === plugin.id ? null : current
                          ),
                        4000
                      );
                    }}
                  >
                    <Trash2 className="w-4 h-4" aria-hidden="true" />
                    {pendingUninstallId === plugin.id && (
                      <span className="text-aura-2xs">
                        {t("settings.plugins.uninstallConfirm")}
                      </span>
                    )}
                  </Button>
                </div>
              </div>

              {/* Permissions */}
              <div className="pt-2 border-t border-border/30">
                <h5 className="text-xs font-medium text-foreground mb-2 flex items-center gap-1.5">
                  <Shield className="w-3.5 h-3.5 text-amber-400" aria-hidden="true" />
                  {t("settings.plugins.permissionsTitle")}
                </h5>
                <div className="flex flex-wrap gap-2">
                  {plugin.permissions.map((p) => (
                    <button
                      key={p.permission}
                      type="button"
                      onClick={() =>
                        handlePermissionToggle(plugin.id, p.permission, p.granted)
                      }
                      className={`text-xs px-2.5 py-1 rounded border transition-colors flex items-center gap-1.5 ${
                        p.granted
                          ? "bg-emerald-500/10 border-emerald-500/40 text-emerald-300 hover:bg-emerald-500/20"
                          : "bg-muted/30 border-border/40 text-muted-foreground hover:bg-muted/50"
                      }`}
                    >
                      {p.granted ? (
                        <CheckCircle className="w-3 h-3 text-emerald-400" aria-hidden="true" />
                      ) : (
                        <XCircle className="w-3 h-3 text-muted-foreground" aria-hidden="true" />
                      )}
                      <span>{p.permission}</span>
                    </button>
                  ))}
                </div>
              </div>

              {/* Secret Store */}
              <div className="pt-2 border-t border-border/30">
                <h5 className="text-xs font-medium text-foreground mb-2 flex items-center gap-1.5">
                  <Key className="w-3.5 h-3.5 text-blue-400" aria-hidden="true" />
                  {t("settings.plugins.vaultTitle")}
                </h5>
                <div className="flex items-center gap-3">
                  <div className="flex items-center gap-1.5 text-xs">
                    <span className="text-muted-foreground">
                      {t("settings.plugins.secretState")}:
                    </span>
                    {hasSecretMap[plugin.id] ? (
                      <span className="text-emerald-400 flex items-center gap-1">
                        <Lock className="w-3 h-3" aria-hidden="true" />{" "}
                        {t("settings.plugins.storedInVault")}
                      </span>
                    ) : (
                      <span className="text-amber-400 flex items-center gap-1">
                        <AlertTriangle className="w-3 h-3" aria-hidden="true" />{" "}
                        {t("settings.plugins.notConfigured")}
                      </span>
                    )}
                  </div>
                  <div className="flex items-center gap-2 flex-1 max-w-sm">
                    <input
                      type="password"
                      aria-label={t("settings.plugins.secretLabel")}
                      placeholder={t("settings.plugins.secretPlaceholder")}
                      value={secretInput[plugin.id] ?? ""}
                      onChange={(e) =>
                        setSecretInput({ ...secretInput, [plugin.id]: e.target.value })
                      }
                      className="px-2.5 py-1 text-xs rounded bg-background border border-border/50 text-foreground w-full focus:outline-none focus:border-indigo-500"
                    />
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={() => handleSaveSecret(plugin.id)}
                    >
                      {t("settings.plugins.save")}
                    </Button>
                  </div>
                </div>
              </div>

              {/* Actions & Human Confirmation demo */}
              <div className="pt-2 border-t border-border/30 flex items-center justify-between">
                <span className="text-xs text-muted-foreground">
                  {t("settings.plugins.actionsLabel")}
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={!plugin.enabled}
                    onClick={() => handleExecuteAction(plugin.id, "fetch_tickets")}
                  >
                    <Play className="w-3 h-3 mr-1" aria-hidden="true" />
                    {t("settings.plugins.readAction")}
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={!plugin.enabled}
                    onClick={() => handleExecuteAction(plugin.id, "add_comment")}
                  >
                    <CheckCircle className="w-3 h-3 mr-1 text-amber-400" aria-hidden="true" />
                    {t("settings.plugins.writeAction")}
                  </Button>
                </div>
              </div>
            </div>
          ))
        )}
      </div>

      {/* Audit Log */}
      <div className="rounded-aura-sm border border-border/40 bg-card/30 p-4 space-y-3">
        <h4 className="text-xs font-semibold uppercase tracking-wider text-muted-foreground flex items-center gap-2">
          <Eye className="w-4 h-4 text-purple-400" aria-hidden="true" />
          {t("settings.plugins.auditTitle")}
        </h4>
        {audits.length === 0 ? (
          <p className="text-xs text-muted-foreground">
            {t("settings.plugins.auditEmpty")}
          </p>
        ) : (
          <div className="max-h-48 overflow-y-auto space-y-1.5 pr-2">
            {audits.map((a) => (
              <div
                key={a.id}
                className="text-xs flex items-center justify-between p-2 rounded bg-background/40 border border-border/20"
              >
                <div className="flex items-center gap-2">
                  <Badge
                    variant={a.status.startsWith("denied") ? "danger" : "success"}
                    className="text-aura-2xs"
                  >
                    {a.status}
                  </Badge>
                  <span className="font-semibold text-foreground">{a.plugin_id}</span>
                  <span className="text-muted-foreground">&rarr;</span>
                  <span className="text-foreground">{a.action}</span>
                  {a.user_confirmed && (
                    <Badge variant="neutral" className="text-aura-3xs">
                      {t("settings.plugins.userApproved")}
                    </Badge>
                  )}
                </div>
                <span className="text-aura-2xs text-muted-foreground">
                  {new Date(a.created_at).toLocaleTimeString()}
                </span>
              </div>
            ))}
          </div>
        )}
      </div>

      <Toast
        open={Boolean(toast)}
        message={toast?.text ?? ""}
        variant={toast?.isError ? "error" : "info"}
        onClose={() => setToast(null)}
      />
    </div>
  );
}
