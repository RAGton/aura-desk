import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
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
  type ProviderCandidate,
  type ProviderRecord,
} from "@/lib/ipc";

const PROVIDER_KINDS = [
  "openai",
  "anthropic",
  "gemini",
  "openrouter",
  "groq",
  "minimax",
  "ollama",
  "custom",
];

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
  const [credentialFor, setCredentialFor] = useState<string | null>(null);
  const [credentialLabel, setCredentialLabel] = useState("");
  const [credentialSecret, setCredentialSecret] = useState("");
  const [credentialPriority, setCredentialPriority] = useState("100");
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await providersApi.list();
      setProviders(list);
      const order = await providersApi.resolve();
      setCandidates(order);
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

  const saveProvider = async () => {
    if (!draft) return;
    const name = draft.name.trim();
    if (!name) {
      setError(t("settings.providers.errors.nameRequired"));
      return;
    }
    setBusyId(draft.id ?? "new");
    try {
      await providersApi.upsert({
        id: draft.id,
        name,
        kind: draft.kind,
        baseUrl: draft.baseUrl.trim() || null,
        defaultModel: draft.defaultModel.trim() || null,
        priority: Number.parseInt(draft.priority, 10) || 100,
        supportsTools: draft.supportsTools,
        supportsVision: draft.supportsVision,
      });
      setDraft(null);
      await load();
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
      showToast(t("settings.providers.activated"));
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
            className="h-8 rounded-aura-md text-xs"
          >
            <RefreshCw className="aura-icon-sm" aria-hidden="true" />
            {t("settings.providers.refresh")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="primary"
            onClick={() => setDraft({ ...EMPTY_DRAFT })}
            className="h-8 rounded-aura-md text-xs font-semibold"
          >
            <Plus className="aura-icon-sm" aria-hidden="true" />
            {t("settings.providers.addProvider")}
          </Button>
        </div>
      </div>

      {error && (
        <div
          role="alert"
          className="rounded-aura-md border border-rose-400/40 bg-slate-950/70 px-3 py-2 text-xs text-rose-300"
        >
          {error}
        </div>
      )}

      {draft && (
        <div className="rounded-aura-lg aura-glass p-4 space-y-3">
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
                className="h-9 rounded-aura-md border border-aura-border/60 bg-slate-950/60 px-2.5 text-xs text-aura-primary"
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
              className="h-8 rounded-aura-md text-xs font-semibold"
            >
              {t("settings.providers.save")}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => setDraft(null)}
              className="h-8 rounded-aura-md text-xs"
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
              className="rounded-aura-lg aura-glass p-4 space-y-3"
            >
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex min-w-0 items-center gap-2">
                  <ShieldCheck
                    className="aura-icon-md shrink-0 text-aura-accent"
                    aria-hidden="true"
                  />
                  <div className="min-w-0">
                    <p className="truncate text-sm font-semibold text-aura-primary">
                      {provider.name}
                    </p>
                    <p className="truncate text-aura-xs text-aura-text-muted">
                      {provider.kind}
                      {provider.baseUrl ? ` · ${provider.baseUrl}` : ""}
                      {provider.defaultModel ? ` · ${provider.defaultModel}` : ""}
                    </p>
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  <Badge
                    variant={STATUS_VARIANT[provider.status] ?? "neutral"}
                    className="rounded-full px-2 py-0.5 text-aura-xs"
                  >
                    {provider.status}
                  </Badge>
                  <Badge variant="neutral" className="rounded-full px-2 py-0.5 text-aura-xs">
                    {t("settings.providers.priorityLabel", { priority: provider.priority })}
                  </Badge>
                  {activeProviderId === provider.id && (
                    <Badge variant="success" className="rounded-full px-2 py-0.5 text-aura-xs">
                      {t("settings.providers.activeBadge")}
                    </Badge>
                  )}
                  <Button
                    type="button"
                    size="sm"
                    variant="secondary"
                    disabled={busyId === provider.id}
                    onClick={() => void toggleProvider(provider)}
                    className="h-7 rounded-full px-2.5 text-aura-xs"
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
                        priority: String(provider.priority),
                        supportsTools: provider.supportsTools,
                        supportsVision: provider.supportsVision,
                      })
                    }
                    className="h-7 w-7 rounded-full p-0"
                    aria-label={t("settings.providers.editProvider")}
                  >
                    <Pencil className="aura-icon-xs" aria-hidden="true" />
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
                    <Trash2 className="aura-icon-xs" aria-hidden="true" />
                  </Button>
                </div>
              </div>

              {pendingDelete === provider.id && (
                <p className="rounded-aura-md border border-rose-400/40 bg-rose-500/10 px-3 py-2 text-aura-xs text-rose-200">
                  {t("settings.providers.confirmRemove")}
                </p>
              )}

              {provider.lastError && (
                <p className="flex items-center gap-1.5 text-aura-xs text-amber-300">
                  <AlertTriangle className="aura-icon-xs" aria-hidden="true" />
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
                  className="h-7 rounded-full px-2.5 text-aura-xs"
                >
                  <Activity className="aura-icon-xs" aria-hidden="true" />
                  {t("settings.providers.test.connection")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  disabled={busyId === provider.id}
                  onClick={() => void activate(provider.id)}
                  className="h-7 rounded-full px-2.5 text-aura-xs"
                >
                  <CheckCircle2 className="aura-icon-xs" aria-hidden="true" />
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
                  className="h-7 rounded-full px-2.5 text-aura-xs"
                >
                  <Plus className="aura-icon-xs" aria-hidden="true" />
                  {t("settings.providers.credential.add")}
                </Button>
              </div>

              {credentialFor === provider.id && (
                <div className="grid gap-2 rounded-aura-md border border-aura-border/50 p-3 sm:grid-cols-3">
                  <label className="flex flex-col gap-1 text-aura-xs text-aura-text-muted">
                    {t("settings.providers.credential.label")}
                    <Input
                      value={credentialLabel}
                      onChange={(e) => setCredentialLabel(e.target.value)}
                      placeholder={t("settings.providers.credential.defaultLabel")}
                    />
                  </label>
                  <label className="flex flex-col gap-1 text-aura-xs text-aura-text-muted">
                    {t("settings.providers.credential.secret")}
                    <Input
                      type="password"
                      value={credentialSecret}
                      onChange={(e) => setCredentialSecret(e.target.value)}
                      placeholder="sk-..."
                      autoComplete="off"
                    />
                  </label>
                  <label className="flex flex-col gap-1 text-aura-xs text-aura-text-muted">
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
                      className="h-7 rounded-full px-3 text-aura-xs font-semibold"
                    >
                      {t("settings.providers.credential.save")}
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      onClick={() => setCredentialFor(null)}
                      className="h-7 rounded-full px-3 text-aura-xs"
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
                      className="flex flex-wrap items-center justify-between gap-2 rounded-aura-md border border-aura-border/40 px-3 py-2"
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <KeyRound
                          className="aura-icon-sm shrink-0 text-aura-text-muted"
                          aria-hidden="true"
                        />
                        <div className="min-w-0">
                          <p className="truncate text-xs text-aura-primary">
                            {credential.label}
                          </p>
                          <p className="truncate font-mono text-aura-2xs text-aura-text-muted">
                            {credential.secretHint || "••••"}
                          </p>
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge
                          variant={STATUS_VARIANT[credential.status] ?? "neutral"}
                          className="rounded-full px-2 py-0.5 text-aura-2xs"
                        >
                          {credential.status}
                        </Badge>
                        <span className="text-aura-2xs text-aura-text-muted">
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
                          className="h-6 rounded-full px-2 text-aura-2xs"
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
                          className="h-6 rounded-full px-2 text-aura-2xs"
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
                          <Trash2 className="aura-icon-xs" aria-hidden="true" />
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
        <div className="rounded-aura-lg aura-glass p-4 space-y-2">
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
