import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Eye,
  EyeOff,
  KeyRound,
  Pencil,
  Plus,
  RefreshCw,
  ShieldCheck,
  Trash2,
} from "lucide-react";

import { Badge, Button, EmptyState, Input, Toast } from "@/components/ui";
import {
  providersApi,
  type CredentialRecord,
  type ModelDiscoveryResult,
  type ProviderCandidate,
  type ProviderRecord,
} from "@/lib/ipc";

const PROVIDER_KINDS = [
  "openai",
  "codex",
  "anthropic",
  "gemini",
  "openrouter",
  "groq",
  "minimax",
  "ollama",
  "custom",
  "hermes-cli",
  "offline",
];

function getAuthMethodBadge(kind: string): { label: string; requiresKey: boolean } {
  if (kind === "ollama" || kind === "offline") {
    return { label: "Serviço local (sem API Key)", requiresKey: false };
  }
  if (kind === "codex" || kind === "hermes-cli") {
    return { label: "CLI / Variável de ambiente", requiresKey: false };
  }
  return { label: "API Key (SecretStore)", requiresKey: true };
}

const STATUS_VARIANT: Record<string, "success" | "warning" | "danger" | "neutral"> = {
  ok: "success",
  degraded: "warning",
  error: "danger",
  unknown: "neutral",
};

interface DraftProvider {
  id: string | null;
  name: string;
  kind: string;
  baseUrl: string;
  defaultModel: string;
  models: string;
  initialApiKey: string;
  priority: string;
  supportsTools: boolean;
  supportsVision: boolean;
}

const EMPTY_DRAFT: DraftProvider = {
  id: null,
  name: "",
  kind: "openai",
  baseUrl: "",
  defaultModel: "",
  models: "",
  initialApiKey: "",
  priority: "100",
  supportsTools: true,
  supportsVision: false,
};

export function ProvidersSection() {
  const { t } = useTranslation();
  const [providers, setProviders] = useState<ProviderRecord[]>([]);
  const [candidates, setCandidates] = useState<ProviderCandidate[]>([]);
  const [activeProviderId, setActiveProviderId] = useState<string>("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const [draft, setDraft] = useState<DraftProvider | null>(null);
  const [showDraftSecret, setShowDraftSecret] = useState(false);
  const [credentialFor, setCredentialFor] = useState<string | null>(null);
  const [credentialLabel, setCredentialLabel] = useState("");
  const [credentialSecret, setCredentialSecret] = useState("");
  const [credentialPriority, setCredentialPriority] = useState("100");
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [discoveringId, setDiscoveringId] = useState<string | null>(null);
  const [discoveryByProvider, setDiscoveryByProvider] = useState<
    Record<string, ModelDiscoveryResult>
  >({});
  const [discoveryErrorByProvider, setDiscoveryErrorByProvider] = useState<
    Record<string, string>
  >({});

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await providersApi.list();
      setProviders(Array.isArray(list) ? list : []);
      const order = await providersApi.resolve();
      setCandidates(Array.isArray(order) ? order : []);
      const active = await providersApi.active();
      setActiveProviderId(active ?? "");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const showToast = (message: string) => {
    setToast(message);
    window.setTimeout(() => setToast(null), 3200);
  };

  const notifyProviderChanged = () => {
    window.dispatchEvent(new CustomEvent("auradesk:provider-changed"));
  };

  const saveProvider = async () => {
    if (!draft) return;
    const name = draft.name.trim();
    if (!name) {
      setError(t("settings.providers.errors.nameRequired"));
      return;
    }
    setBusyId(draft.id ?? "new");
    try {
      const parsedModels = draft.models
        .split(",")
        .map((m) => m.trim())
        .filter(Boolean);
      const defaultModel = draft.defaultModel.trim() || null;
      if (defaultModel && !parsedModels.includes(defaultModel)) {
        parsedModels.unshift(defaultModel);
      }
      const saved = await providersApi.upsert({
        id: draft.id,
        name,
        kind: draft.kind,
        baseUrl: draft.baseUrl.trim() || null,
        defaultModel,
        models: parsedModels,
        priority: Number.parseInt(draft.priority, 10) || 100,
        supportsTools: draft.supportsTools,
        supportsVision: draft.supportsVision,
      });
      if (!draft.id && draft.initialApiKey.trim()) {
        await providersApi.addCredential(saved.id, "default", draft.initialApiKey.trim());
      }
      setDraft(null);
      setShowDraftSecret(false);
      await load();
      notifyProviderChanged();
      showToast(t("settings.providers.saved"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const toggleProvider = async (provider: ProviderRecord) => {
    setBusyId(provider.id);
    try {
      await providersApi.upsert({
        id: provider.id,
        name: provider.name,
        kind: provider.kind,
        baseUrl: provider.baseUrl,
        defaultModel: provider.defaultModel,
        models: provider.models,
        priority: provider.priority,
        enabled: !provider.enabled,
        supportsTools: provider.supportsTools,
        supportsVision: provider.supportsVision,
      });
      await load();
      notifyProviderChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const activate = async (providerId: string) => {
    setBusyId(providerId);
    try {
      await providersApi.setActive(providerId);
      setActiveProviderId(providerId);
      await load();
      notifyProviderChanged();
      showToast(t("settings.providers.activated"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const discoverModels = async (provider: ProviderRecord) => {
    setDiscoveringId(provider.id);
    setDiscoveryErrorByProvider((prev) => {
      const next = { ...prev };
      delete next[provider.id];
      return next;
    });
    try {
      const result = await providersApi.listModels(provider.id);
      setDiscoveryByProvider((prev) => ({ ...prev, [provider.id]: result }));
      await load();
      showToast(
        `${result.models.length} modelo(s) ${result.manualOnly ? "configurados" : "descobertos"} para ${provider.name}`
      );
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setDiscoveryErrorByProvider((prev) => ({ ...prev, [provider.id]: msg }));
    } finally {
      setDiscoveringId(null);
    }
  };

  const setDefaultModelForProvider = async (provider: ProviderRecord, modelId: string) => {
    setBusyId(provider.id);
    try {
      const mergedModels = Array.from(new Set([modelId, ...(provider.models ?? [])]));
      await providersApi.upsert({
        id: provider.id,
        name: provider.name,
        kind: provider.kind,
        baseUrl: provider.baseUrl,
        defaultModel: modelId,
        models: mergedModels,
        priority: provider.priority,
        enabled: provider.enabled,
        supportsTools: provider.supportsTools,
        supportsVision: provider.supportsVision,
      });
      await load();
      notifyProviderChanged();
      showToast(`Modelo padrão definido: ${modelId}`);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const removeProvider = async (providerId: string) => {
    if (pendingDelete !== providerId) {
      setPendingDelete(providerId);
      window.setTimeout(() => setPendingDelete((current) => (current === providerId ? null : current)), 4000);
      return;
    }
    setBusyId(providerId);
    try {
      await providersApi.remove(providerId);
      setPendingDelete(null);
      await load();
      notifyProviderChanged();
      showToast(t("settings.providers.removed"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const addCredential = async () => {
    if (!credentialFor) return;
    const secret = credentialSecret.trim();
    if (!secret) {
      setError(t("settings.providers.errors.secretRequired"));
      return;
    }
    setBusyId(credentialFor);
    try {
      await providersApi.addCredential(
        credentialFor,
        credentialLabel.trim() || t("settings.providers.credential.defaultLabel"),
        secret,
        Number.parseInt(credentialPriority, 10) || 100
      );
      setCredentialFor(null);
      setCredentialLabel("");
      setCredentialSecret("");
      setCredentialPriority("100");
      await load();
      notifyProviderChanged();
      showToast(t("settings.providers.credential.added"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const updateCredential = async (
    credential: CredentialRecord,
    patch: { enabled?: boolean; priority?: number }
  ) => {
    setBusyId(credential.id);
    try {
      await providersApi.updateCredential(credential.id, {
        enabled: patch.enabled ?? null,
        priority: patch.priority ?? null,
      });
      await load();
      notifyProviderChanged();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const removeCredential = async (credentialId: string) => {
    setBusyId(credentialId);
    try {
      await providersApi.removeCredential(credentialId);
      await load();
      notifyProviderChanged();
      showToast(t("settings.providers.credential.removed"));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const testCredential = async (providerId: string, credentialId?: string) => {
    setBusyId(credentialId ?? providerId);
    try {
      const result = await providersApi.test(providerId, credentialId ?? null);
      if (result.ok) {
        showToast(t("settings.providers.test.ok", { model: result.model ?? "" }));
      } else {
        setError(
          t("settings.providers.test.failed", {
            kind: result.kind ?? "unknown",
            message: result.message,
          })
        );
      }
      await load();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusyId(null);
    }
  };

  const orderedCandidates = useMemo(
    () =>
      candidates.map((candidate, index) => ({
        ...candidate,
        position: index + 1,
      })),
    [candidates]
  );

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="text-sm font-semibold text-aura-primary">
            {t("settings.providers.title")}
          </h3>
          <p className="mt-1 text-xs text-aura-text-muted">
            {t("settings.providers.subtitle")}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => void load()}
            className="h-8 rounded-xl text-xs"
          >
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            {t("settings.providers.refresh")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="primary"
            onClick={() => setDraft({ ...EMPTY_DRAFT })}
            className="h-8 rounded-xl text-xs font-semibold"
          >
            <Plus className="h-3.5 w-3.5" aria-hidden="true" />
            {t("settings.providers.addProvider")}
          </Button>
        </div>
      </div>

      {error && (
        <div
          role="alert"
          className="rounded-xl border border-rose-400/40 bg-slate-950/70 px-3 py-2 text-xs text-rose-300"
        >
          {error}
        </div>
      )}

      {draft && (
        <div className="rounded-2xl aura-glass p-4 space-y-3">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-aura-text-muted">
            {draft.id ? t("settings.providers.editProvider") : t("settings.providers.addProvider")}
          </h4>
          <div className="grid gap-3 sm:grid-cols-2">
            <label className="flex flex-col gap-1 text-xs text-aura-text-muted">
              {t("settings.providers.fields.name")}
              <Input
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                placeholder={t("settings.providers.fields.namePlaceholder")}
              />
            </label>
            <label className="flex flex-col gap-1 text-xs text-aura-text-muted">
              {t("settings.providers.fields.kind")}
              <select
                value={draft.kind}
                onChange={(e) => setDraft({ ...draft, kind: e.target.value })}
                className="h-9 rounded-aura-md border border-aura-border/40 bg-aura-surface px-2.5 text-xs text-aura-primary"
              >
                {PROVIDER_KINDS.map((kind) => (
                  <option key={kind} value={kind}>
                    {kind}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex flex-col gap-1 text-xs text-aura-text-muted">
              {t("settings.providers.fields.baseUrl")}
              <Input
                value={draft.baseUrl}
                onChange={(e) => setDraft({ ...draft, baseUrl: e.target.value })}
                placeholder="https://api.example.com/v1"
              />
            </label>
            <label className="flex flex-col gap-1 text-xs text-aura-text-muted">
              {t("settings.providers.fields.defaultModel")}
              <Input
                value={draft.defaultModel}
                onChange={(e) => setDraft({ ...draft, defaultModel: e.target.value })}
                placeholder="gpt-4.1-mini"
              />
            </label>
            <label className="flex flex-col gap-1 text-xs text-aura-text-muted">
              {t("settings.providers.fields.priority")}
              <Input
                type="number"
                inputMode="numeric"
                value={draft.priority}
                onChange={(e) => setDraft({ ...draft, priority: e.target.value })}
              />
            </label>
            <label className="flex flex-col gap-1 text-xs text-aura-text-muted sm:col-span-2">
              Modelos disponíveis (separados por vírgula)
              <Input
                value={draft.models}
                onChange={(e) => setDraft({ ...draft, models: e.target.value })}
                placeholder="gpt-4.1-mini, gpt-4o"
              />
            </label>
            {!draft.id && getAuthMethodBadge(draft.kind).requiresKey && (
              <label className="flex flex-col gap-1 text-xs text-aura-text-muted sm:col-span-2">
                API Key inicial (opcional — armazenada apenas no SecretStore)
                <div className="flex items-center gap-1.5">
                  <Input
                    type={showDraftSecret ? "text" : "password"}
                    value={draft.initialApiKey}
                    onChange={(e) => setDraft({ ...draft, initialApiKey: e.target.value })}
                    placeholder="sk-..."
                    autoComplete="off"
                  />
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    onClick={() => setShowDraftSecret((v) => !v)}
                    aria-label={showDraftSecret ? "Ocultar credencial" : "Mostrar credencial"}
                    className="h-9 w-9 shrink-0 p-0"
                  >
                    {showDraftSecret ? (
                      <EyeOff className="h-4 w-4" aria-hidden="true" />
                    ) : (
                      <Eye className="h-4 w-4" aria-hidden="true" />
                    )}
                  </Button>
                </div>
              </label>
            )}
          </div>
          <div className="flex flex-wrap gap-4">
            <label className="flex items-center gap-2 text-xs text-aura-text-muted">
              <input
                type="checkbox"
                checked={draft.supportsTools}
                onChange={(e) => setDraft({ ...draft, supportsTools: e.target.checked })}
              />
              {t("settings.providers.fields.supportsTools")}
            </label>
            <label className="flex items-center gap-2 text-xs text-aura-text-muted">
              <input
                type="checkbox"
                checked={draft.supportsVision}
                onChange={(e) => setDraft({ ...draft, supportsVision: e.target.checked })}
              />
              {t("settings.providers.fields.supportsVision")}
            </label>
          </div>
          <div className="flex items-center gap-2">
            <Button
              type="button"
              size="sm"
              variant="primary"
              disabled={busyId === (draft.id ?? "new")}
              onClick={() => void saveProvider()}
              className="h-8 rounded-xl text-xs font-semibold"
            >
              {t("settings.providers.save")}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => setDraft(null)}
              className="h-8 rounded-xl text-xs"
            >
              {t("settings.providers.cancel")}
            </Button>
          </div>
        </div>
      )}

      {providers.length === 0 && !loading ? (
        <EmptyState title={t("settings.providers.empty")} className="py-8" />
      ) : (
        <div className="space-y-3">
          {providers.map((provider) => (
            <div
              key={provider.id}
              className="rounded-2xl aura-glass p-4 space-y-3"
            >
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex min-w-0 items-center gap-2">
                  <ShieldCheck
                    className="h-4 w-4 shrink-0 text-aura-accent"
                    aria-hidden="true"
                  />
                  <div className="min-w-0">
                    <p className="truncate text-sm font-semibold text-aura-primary">
                      {provider.name}
                    </p>
                    <p className="truncate text-[11px] text-aura-text-muted">
                      {provider.kind}
                      {provider.baseUrl ? ` · ${provider.baseUrl}` : ""}
                      {provider.defaultModel ? ` · ${provider.defaultModel}` : ""}
                    </p>
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <Badge
                    variant={STATUS_VARIANT[provider.status] ?? "neutral"}
                    className="rounded-full px-2 py-0.5 text-[11px]"
                  >
                    {provider.status}
                  </Badge>
                  <Badge variant="neutral" className="rounded-full px-2 py-0.5 text-[11px]">
                    {t("settings.providers.priorityLabel", { priority: provider.priority })}
                  </Badge>
                  {activeProviderId === provider.id && (
                    <Badge variant="success" className="rounded-full px-2 py-0.5 text-[11px]">
                      {t("settings.providers.activeBadge")}
                    </Badge>
                  )}
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    disabled={discoveringId === provider.id || busyId === provider.id}
                    onClick={() => void discoverModels(provider)}
                    data-testid={`provider-discover-models-${provider.id}`}
                    className="h-7 rounded-full px-2.5 text-[11px]"
                  >
                    <RefreshCw
                      className={`h-3 w-3 ${discoveringId === provider.id ? "animate-spin" : ""}`}
                      aria-hidden="true"
                    />
                    Atualizar modelos
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    disabled={busyId === provider.id}
                    onClick={() => void toggleProvider(provider)}
                    className="h-7 rounded-full px-2.5 text-[11px]"
                  >
                    {provider.enabled
                      ? t("settings.providers.disable")
                      : t("settings.providers.enable")}
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={busyId === provider.id}
                    onClick={() =>
                      setDraft({
                        id: provider.id,
                        name: provider.name,
                        kind: provider.kind,
                        baseUrl: provider.baseUrl ?? "",
                        defaultModel: provider.defaultModel ?? "",
                        models: (provider.models ?? []).join(", "),
                        initialApiKey: "",
                        priority: String(provider.priority),
                        supportsTools: provider.supportsTools,
                        supportsVision: provider.supportsVision,
                      })
                    }
                    className="h-7 w-7 rounded-full p-0"
                    aria-label={t("settings.providers.editProvider")}
                  >
                    <Pencil className="h-3 w-3" aria-hidden="true" />
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={busyId === provider.id}
                    onClick={() => void removeProvider(provider.id)}
                    className="h-7 w-7 rounded-full p-0 text-rose-300"
                    aria-label={t("settings.providers.removeProvider")}
                  >
                    <Trash2 className="h-3 w-3" aria-hidden="true" />
                  </Button>
                </div>
              </div>

              {pendingDelete === provider.id && (
                <p className="rounded-xl border border-rose-400/40 bg-rose-500/10 px-3 py-2 text-[11px] text-rose-200">
                  {t("settings.providers.confirmRemove")}
                </p>
              )}

              {discoveryErrorByProvider[provider.id] && (
                <p
                  role="alert"
                  data-testid={`provider-discovery-error-${provider.id}`}
                  className="rounded-xl border border-amber-400/40 bg-amber-500/10 px-3 py-2 text-[11px] text-amber-200"
                >
                  Erro na descoberta de modelos: {discoveryErrorByProvider[provider.id]}
                </p>
              )}

              {discoveryByProvider[provider.id] && (
                <div
                  data-testid={`provider-discovered-models-${provider.id}`}
                  className="rounded-xl border border-aura-border/35 bg-aura-surface/40 p-3 space-y-2"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-aura-text-muted">
                    <span>
                      Modelos descobertos ({discoveryByProvider[provider.id].models.length})
                    </span>
                    <span>
                      Atualizado em{" "}
                      {new Date(discoveryByProvider[provider.id].fetchedAt).toLocaleString()}
                    </span>
                  </div>
                  {discoveryByProvider[provider.id].note && (
                    <p className="text-[11px] text-aura-text-muted">
                      {discoveryByProvider[provider.id].note}
                    </p>
                  )}
                  <div className="flex flex-wrap gap-1.5">
                    {discoveryByProvider[provider.id].models.map((m) => {
                      const isDefault = provider.defaultModel === m.modelId;
                      return (
                        <button
                          key={m.modelId}
                          type="button"
                          onClick={() => void setDefaultModelForProvider(provider, m.modelId)}
                          className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] transition-colors ${
                            isDefault
                              ? "border-aura-accent/70 bg-aura-accent/15 text-aura-primary"
                              : "border-aura-border/40 bg-aura-surface/60 text-aura-secondary hover:border-aura-accent/50"
                          }`}
                        >
                          <span className="font-medium">{m.displayName}</span>
                          {m.supportsReasoning === true && (
                            <span className="text-[9px] uppercase text-sky-300">Reasoning</span>
                          )}
                          {m.supportsTools === true && (
                            <span className="text-[9px] uppercase text-emerald-300">Tools</span>
                          )}
                          {m.supportsVision === true && (
                            <span className="text-[9px] uppercase text-violet-300">Vision</span>
                          )}
                          {m.contextWindow && (
                            <span className="text-[9px] text-aura-text-muted">
                              {Math.round(m.contextWindow / 1000)}k
                            </span>
                          )}
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}

              {provider.lastError && (
                <p className="flex items-center gap-1.5 text-[11px] text-amber-300">
                  <AlertTriangle className="h-3 w-3" aria-hidden="true" />
                  {provider.lastError}
                </p>
              )}

              <div className="flex flex-wrap items-center gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={busyId === provider.id}
                  onClick={() => void testCredential(provider.id)}
                  className="h-7 rounded-full px-2.5 text-[11px]"
                >
                  <Activity className="h-3 w-3" aria-hidden="true" />
                  {t("settings.providers.test.connection")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={busyId === provider.id}
                  onClick={() => void activate(provider.id)}
                  className="h-7 rounded-full px-2.5 text-[11px]"
                >
                  <CheckCircle2 className="h-3 w-3" aria-hidden="true" />
                  {t("settings.providers.activate")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onClick={() => {
                    setCredentialFor(provider.id);
                    setCredentialLabel("");
                    setCredentialSecret("");
                    setCredentialPriority("100");
                  }}
                  className="h-7 rounded-full px-2.5 text-[11px]"
                >
                  <Plus className="h-3 w-3" aria-hidden="true" />
                  {t("settings.providers.credential.add")}
                </Button>
              </div>

              {credentialFor === provider.id && (
                <div className="grid gap-2 rounded-xl border border-aura-border/50 p-3 sm:grid-cols-3">
                  <label className="flex flex-col gap-1 text-[11px] text-aura-text-muted">
                    {t("settings.providers.credential.label")}
                    <Input
                      value={credentialLabel}
                      onChange={(e) => setCredentialLabel(e.target.value)}
                      placeholder={t("settings.providers.credential.defaultLabel")}
                    />
                  </label>
                  <label className="flex flex-col gap-1 text-[11px] text-aura-text-muted">
                    {t("settings.providers.credential.secret")}
                    <Input
                      type="password"
                      value={credentialSecret}
                      onChange={(e) => setCredentialSecret(e.target.value)}
                      placeholder="sk-..."
                      autoComplete="off"
                    />
                  </label>
                  <label className="flex flex-col gap-1 text-[11px] text-aura-text-muted">
                    {t("settings.providers.fields.priority")}
                    <Input
                      type="number"
                      inputMode="numeric"
                      value={credentialPriority}
                      onChange={(e) => setCredentialPriority(e.target.value)}
                    />
                  </label>
                  <div className="flex items-center gap-2 sm:col-span-3">
                    <Button
                      type="button"
                      size="sm"
                      variant="primary"
                      disabled={busyId === provider.id}
                      onClick={() => void addCredential()}
                      className="h-7 rounded-full px-3 text-[11px] font-semibold"
                    >
                      {t("settings.providers.credential.save")}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      onClick={() => setCredentialFor(null)}
                      className="h-7 rounded-full px-3 text-[11px]"
                    >
                      {t("settings.providers.cancel")}
                    </Button>
                  </div>
                </div>
              )}

              {provider.credentials.length > 0 && (
                <ul className="space-y-1.5">
                  {provider.credentials.map((credential) => (
                    <li
                      key={credential.id}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-aura-border/40 px-3 py-2"
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <KeyRound
                          className="h-3.5 w-3.5 shrink-0 text-aura-text-muted"
                          aria-hidden="true"
                        />
                        <div className="min-w-0">
                          <p className="truncate text-xs text-aura-primary">
                            {credential.label}
                          </p>
                          <p className="truncate font-mono text-[10px] text-aura-text-muted">
                            {credential.secretHint || "••••"}
                          </p>
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge
                          variant={STATUS_VARIANT[credential.status] ?? "neutral"}
                          className="rounded-full px-2 py-0.5 text-[10px]"
                        >
                          {credential.status}
                        </Badge>
                        <span className="text-[10px] text-aura-text-muted">
                          {t("settings.providers.priorityLabel", {
                            priority: credential.priority,
                          })}
                        </span>
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          disabled={busyId === credential.id}
                          onClick={() =>
                            void updateCredential(credential, { enabled: !credential.enabled })
                          }
                          className="h-6 rounded-full px-2 text-[10px]"
                        >
                          {credential.enabled
                            ? t("settings.providers.disable")
                            : t("settings.providers.enable")}
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          disabled={busyId === credential.id}
                          onClick={() => void testCredential(provider.id, credential.id)}
                          className="h-6 rounded-full px-2 text-[10px]"
                        >
                          {t("settings.providers.test.action")}
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="ghost"
                          disabled={busyId === credential.id}
                          onClick={() => void removeCredential(credential.id)}
                          className="h-6 w-6 rounded-full p-0 text-rose-300"
                          aria-label={t("settings.providers.credential.remove")}
                        >
                          <Trash2 className="h-3 w-3" aria-hidden="true" />
                        </Button>
                      </div>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ))}
        </div>
      )}

      {orderedCandidates.length > 0 && (
        <div className="rounded-2xl aura-glass p-4 space-y-2">
          <h4 className="text-xs font-semibold uppercase tracking-wider text-aura-text-muted">
            {t("settings.providers.orderTitle")}
          </h4>
          <ol className="space-y-1">
            {orderedCandidates.map((candidate) => (
              <li
                key={`${candidate.providerId}-${candidate.credentialId ?? "none"}`}
                className="flex items-center justify-between gap-2 text-xs text-aura-text-muted"
              >
                <span className="truncate">
                  {candidate.position}. {candidate.providerName}
                  {candidate.credentialLabel ? ` · ${candidate.credentialLabel}` : ""}
                  {candidate.model ? ` · ${candidate.model}` : ""}
                </span>
              </li>
            ))}
          </ol>
        </div>
      )}

      <Toast open={Boolean(toast)} message={toast ?? ""} onClose={() => setToast(null)} />
    </div>
  );
}
