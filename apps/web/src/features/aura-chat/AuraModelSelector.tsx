import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, ChevronDown, Cpu, Loader2, Lock, Settings2 } from "lucide-react";

import type { AiProviderStatus, ChatSession, ProviderRecord } from "../../lib/ipc";
import { Badge, Button, Popover } from "../../components/ui";

export interface AvailableModelOption {
  providerId: string | null;
  providerName: string;
  providerKind: string;
  model: string;
}

export interface AvailableModelGroup {
  providerId: string | null;
  providerName: string;
  providerKind: string;
  status: string;
  options: AvailableModelOption[];
}

/**
 * Builds the real, configured model catalog grouped by provider.
 * Never fabricates providers or models: only enabled registered providers
 * with configured models plus any real active `aiStatus` / `activeSession`
 * model not already listed are included.
 */
export function buildAvailableModelGroups(
  providers: ProviderRecord[],
  aiStatus: AiProviderStatus | null,
  activeSession: ChatSession | null
): AvailableModelGroup[] {
  const groups: AvailableModelGroup[] = [];
  const coveredKeys = new Set<string>();

  const enabledProviders = [...providers]
    .filter((p) => p.enabled)
    .sort((a, b) => a.priority - b.priority);

  for (const p of enabledProviders) {
    const rawModels = [p.defaultModel, ...(p.models ?? [])];
    const seenModels = new Set<string>();
    const options: AvailableModelOption[] = [];

    for (const candidate of rawModels) {
      const m = (candidate ?? "").trim();
      if (!m || seenModels.has(m)) continue;
      seenModels.add(m);
      coveredKeys.add(`${p.kind}::${m}`);
      options.push({
        providerId: p.id,
        providerName: p.name,
        providerKind: p.kind,
        model: m,
      });
    }

    if (options.length > 0) {
      groups.push({
        providerId: p.id,
        providerName: p.name,
        providerKind: p.kind,
        status: p.status,
        options,
      });
    }
  }

  const ensureStandaloneOption = (providerKind: string, model: string) => {
    const kind = providerKind.trim();
    const cleanModel = model.trim();
    if (!kind || !cleanModel) return;
    const key = `${kind}::${cleanModel}`;
    if (coveredKeys.has(key)) return;
    coveredKeys.add(key);

    const existingGroup = groups.find((g) => g.providerKind === kind);
    const opt: AvailableModelOption = {
      providerId: existingGroup?.providerId ?? null,
      providerName: existingGroup?.providerName ?? kind,
      providerKind: kind,
      model: cleanModel,
    };
    if (existingGroup) {
      existingGroup.options.push(opt);
    } else {
      groups.push({
        providerId: null,
        providerName: kind,
        providerKind: kind,
        status: "unknown",
        options: [opt],
      });
    }
  };

  if (aiStatus?.activeProvider && aiStatus?.model) {
    ensureStandaloneOption(aiStatus.activeProvider, aiStatus.model);
  }
  if (activeSession?.model) {
    ensureStandaloneOption(
      activeSession.provider || aiStatus?.activeProvider || "session",
      activeSession.model
    );
  }

  return groups;
}

export type ReasoningEffortLevel = "low" | "medium" | "high" | "extra_high";

const REASONING_EFFORT_OPTIONS: Array<{ value: ReasoningEffortLevel; label: string }> = [
  { value: "low", label: "Low" },
  { value: "medium", label: "Medium" },
  { value: "high", label: "High" },
  { value: "extra_high", label: "Extra High" },
];

export function supportsReasoningEffort(providerKind: string, model: string): boolean {
  const kind = providerKind.trim().toLowerCase();
  const m = model.trim().toLowerCase();
  if (!m || m === "offline" || kind === "offline") return false;
  if (kind === "minimax") return m.includes("m3.1") || m.includes("m3");
  if (kind === "openai" || kind === "openrouter" || kind === "codex") {
    return /^o[134]\b|gpt-5|reasoning|deepseek-r1/.test(m);
  }
  return false;
}

export interface AuraModelSelectorProps {
  groups: AvailableModelGroup[];
  activeProvider: string;
  activeModel: string;
  compact?: boolean;
  disabled?: boolean;
  switching?: boolean;
  feedback?: string | null;
  error?: string | null;
  popoverSide?: "top" | "bottom";
  popoverAlign?: "start" | "end";
  onSelectModel: (option: AvailableModelOption) => Promise<void> | void;
  reasoningEffort?: ReasoningEffortLevel;
  onSelectReasoningEffort?: (level: ReasoningEffortLevel) => void;
  onOpenSettings?: () => void;
}

export function AuraModelSelector({
  groups,
  activeProvider,
  activeModel,
  compact = false,
  disabled = false,
  switching = false,
  feedback = null,
  error = null,
  popoverSide = "bottom",
  popoverAlign = "end",
  onSelectModel,
  reasoningEffort = "medium",
  onSelectReasoningEffort,
  onOpenSettings,
}: AuraModelSelectorProps) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);

  const displayModel = activeModel.trim() || t("hermes.modelSelector.unknownModel");
  const displayProvider = activeProvider.trim();
  const isModelMissingFromCatalog =
    Boolean(activeModel.trim()) &&
    activeModel.trim().toLowerCase() !== "offline" &&
    groups.length > 0 &&
    !groups.some((g) => g.options.some((o) => o.model === activeModel.trim()));
  const fullLabel = displayProvider
    ? t("hermes.modelSelector.activeLabel", {
        provider: displayProvider,
        model: displayModel,
      })
    : displayModel;

  return (
    <Popover
      open={open}
      onOpenChange={setOpen}
      side={popoverSide}
      align={popoverAlign}
      panelTestId="aura-model-selector-popover"
      ariaLabel={t("hermes.modelSelector.label")}
      panelClassName="w-72 border-aura-border bg-aura-surface/95 flex flex-col gap-2"
      trigger={
        <Button
          type="button"
          size="sm"
          variant="ghost"
          data-testid="aura-model-selector-btn"
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
          aria-haspopup="listbox"
          aria-label={`${t("hermes.modelSelector.label")}: ${fullLabel}`}
          title={fullLabel}
          className={`h-7 shrink-0 rounded-full border border-aura-border/60 bg-aura-surface/60 text-[11px] text-aura-text-primary hover:border-aura-accent/60 hover:text-aura-text-primary focus-visible:ring-2 focus-visible:ring-aura-focus [@media(pointer:coarse)]:min-h-11 ${
            compact ? "w-7 p-0 justify-center" : "px-2 gap-1 max-w-[148px]"
          } ${disabled ? "opacity-80" : ""}`}
        >
          {switching ? (
            <Loader2 className="h-3.5 w-3.5 text-aura-accent animate-spin shrink-0" aria-hidden="true" />
          ) : (
            <Cpu className="h-3.5 w-3.5 text-aura-accent shrink-0" aria-hidden="true" />
          )}
          {!compact && (
            <>
              <span className="truncate font-medium">{displayModel}</span>
              <ChevronDown className="h-3 w-3 text-aura-text-muted shrink-0" aria-hidden="true" />
            </>
          )}
        </Button>
      }
    >
      {/* Active Model Summary & Switch Feedback */}
      <div className="space-y-1 border-b border-aura-border/60 pb-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[10px] font-semibold uppercase tracking-wide text-aura-text-muted">
            {t("hermes.modelSelector.label")}
          </span>
          {displayProvider && (
            <Badge variant="info" className="text-[10px] shrink-0">
              {displayProvider}
            </Badge>
          )}
        </div>
        <div className="text-xs font-medium text-aura-text-primary truncate">{displayModel}</div>

        {(switching || feedback || error) && (
          <div
            role="status"
            aria-live="polite"
            className={`text-[11px] ${
              error
                ? "text-aura-danger"
                : switching
                  ? "text-aura-text-secondary"
                  : "text-aura-success"
            }`}
          >
            {error
              ? error
              : switching
                ? t("hermes.modelSelector.switching")
                : feedback}
          </div>
        )}
      </div>

      {/* Execution Lock Notice */}
      {isModelMissingFromCatalog && (
        <div
          data-testid="aura-model-selector-missing-notice"
          className="rounded-aura-sm border border-aura-warning/40 bg-aura-warning/10 px-2.5 py-1.5 text-[11px] text-aura-warning"
        >
          O modelo selecionado ({displayModel}) não está mais disponível na lista atual do provider.
        </div>
      )}
      {disabled && (
        <div
          data-testid="aura-model-selector-busy-notice"
          className="flex items-start gap-1.5 rounded-aura-sm border border-aura-warning/40 bg-aura-warning/10 px-2.5 py-1.5 text-[11px] text-aura-warning"
        >
          <Lock className="h-3.5 w-3.5 shrink-0 mt-0.5" aria-hidden="true" />
          <span>{t("hermes.modelSelector.busyWarning")}</span>
        </div>
      )}

      {/* Provider-grouped Model List */}
      {groups.length === 0 ? (
        <div className="rounded-aura-sm border border-aura-border/60 bg-aura-surface-elevated/50 px-3 py-3 text-center space-y-1">
          <p className="text-xs font-medium text-aura-text-primary">
            {t("hermes.modelSelector.emptyTitle")}
          </p>
          <p className="text-[11px] text-aura-text-muted">
            {t("hermes.modelSelector.emptyHint")}
          </p>
        </div>
      ) : (
        <div
          role="listbox"
          aria-label={t("hermes.modelSelector.label")}
          className="max-h-60 overflow-y-auto space-y-2 pr-0.5"
        >
          {groups.map((group) => (
            <div key={group.providerId ?? group.providerKind} className="space-y-1">
              <div className="flex items-center justify-between px-1 text-[10px] font-semibold uppercase tracking-wide text-aura-text-muted">
                <span className="truncate">{group.providerName}</span>
                <span className="font-mono lowercase opacity-80">{group.providerKind}</span>
              </div>
              <div className="space-y-0.5">
                {group.options.map((opt) => {
                  const isActive =
                    opt.model === activeModel &&
                    (!activeProvider || opt.providerKind === activeProvider || activeProvider === "session");
                  return (
                    <button
                      key={`${opt.providerKind}::${opt.model}`}
                      type="button"
                      role="option"
                      aria-selected={isActive}
                      disabled={disabled || switching}
                      data-testid={`aura-model-option-${opt.providerKind}-${opt.model}`}
                      onClick={async () => {
                        if (disabled || switching) return;
                        await onSelectModel(opt);
                        setOpen(false);
                      }}
                      className={`flex w-full items-center justify-between gap-2 rounded-aura-sm border px-2 py-1.5 text-left text-[11px] transition-colors ${
                        isActive
                          ? "border-aura-accent/60 bg-aura-accent/15 text-aura-text-primary"
                          : "border-transparent text-aura-text-secondary hover:bg-aura-surface-hover hover:text-aura-text-primary"
                      } ${disabled || switching ? "opacity-55 cursor-not-allowed" : "cursor-pointer"}`}
                    >
                      <span className="truncate font-medium">{opt.model}</span>
                      {isActive && (
                        <span className="inline-flex items-center gap-1 shrink-0 text-[10px] text-aura-accent">
                          <Check className="h-3 w-3" aria-hidden="true" />
                          <span>{t("hermes.modelSelector.currentBadge")}</span>
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          ))}
        </div>
      )}

      {/* Reasoning Effort Selector */}
      {onSelectReasoningEffort && (
        <div
          data-testid="aura-reasoning-effort-section"
          className="border-t border-aura-border/60 pt-2 space-y-1.5"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="text-[10px] font-semibold uppercase tracking-wide text-aura-text-muted">
              Esforço de raciocínio
            </span>
            {supportsReasoningEffort(displayProvider, displayModel) ? (
              <Badge variant="info" className="text-[10px]">
                {REASONING_EFFORT_OPTIONS.find((o) => o.value === reasoningEffort)?.label ?? "Medium"}
              </Badge>
            ) : (
              <span className="text-[10px] text-aura-text-muted">Não suportado</span>
            )}
          </div>
          {supportsReasoningEffort(displayProvider, displayModel) ? (
            <div className="grid grid-cols-4 gap-1" role="radiogroup" aria-label="Esforço de raciocínio">
              {REASONING_EFFORT_OPTIONS.map((opt) => {
                const active = reasoningEffort === opt.value;
                return (
                  <button
                    key={opt.value}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    disabled={disabled}
                    data-testid={`aura-reasoning-effort-${opt.value}`}
                    onClick={() => onSelectReasoningEffort(opt.value)}
                    className={`rounded-aura-sm border px-1.5 py-1 text-[10px] font-medium transition-colors ${
                      active
                        ? "border-aura-accent/70 bg-aura-accent/15 text-aura-text-primary"
                        : "border-aura-border/40 text-aura-text-secondary hover:bg-aura-surface-hover"
                    } ${disabled ? "opacity-55 cursor-not-allowed" : "cursor-pointer"}`}
                  >
                    {opt.label}
                  </button>
                );
              })}
            </div>
          ) : (
            <p className="text-[10px] text-aura-text-muted">
              O modelo atual não oferece controle de esforço de raciocínio.
            </p>
          )}
        </div>
      )}

      {/* Settings Link Footer */}
      {onOpenSettings && (
        <div className="border-t border-aura-border/60 pt-1.5">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => {
              setOpen(false);
              onOpenSettings();
            }}
            className="w-full h-7 justify-start px-2 text-[11px] text-aura-text-secondary hover:text-aura-text-primary"
          >
            <Settings2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>{t("hermes.modelSelector.configureProviders")}</span>
          </Button>
        </div>
      )}
    </Popover>
  );
}
