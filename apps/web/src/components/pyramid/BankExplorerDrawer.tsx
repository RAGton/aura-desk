import { useCallback, useEffect, useMemo, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import {
  Brain,
  Database,
  Eye,
  FileText,
  FolderOpen,
  Globe,
  Layers,
  Orbit,
  RefreshCw,
  Search,
  Sparkles,
  X,
} from "lucide-react";

import { hindsightApi, raglightApi, type HindsightRecallItem } from "../../lib/ipc";
import { Badge, Button } from "../ui";
import {
  classifyMemoryCategory,
  formatMemoryDate,
  formatRagFileName,
  getFallbackMemoryId,
  getMemoryKey,
} from "./galaxyTopology";
import type { BankSourceBucket } from "./pyramidMath";

export interface BankExplorerDrawerProps {
  open: boolean;
  explorerBank: string;
  explorerBanks: string[];
  explorerCategory: "all" | BankSourceBucket;
  combinedMemories: HindsightRecallItem[];
  ragFolders: string[];
  ragEnabled: boolean;
  ragRunning: boolean;
  selectedNodeId: string | null;
  creatingMemoryIds: string[];
  activeMemoryIds: string[];
  fetchTrigger: number;
  onSelectBank: (bank: string) => void;
  onSelectCategory: (category: "all" | BankSourceBucket) => void;
  onFocusNode: (nodeId: string) => void;
  onClose: () => void;
  onNewMemoriesFetched: (rows: HindsightRecallItem[]) => void;
}

export function BankExplorerDrawer({
  open,
  explorerBank,
  explorerBanks,
  explorerCategory,
  combinedMemories,
  ragFolders,
  ragEnabled,
  ragRunning,
  selectedNodeId,
  creatingMemoryIds,
  activeMemoryIds,
  fetchTrigger,
  onSelectBank,
  onSelectCategory,
  onFocusNode,
  onClose,
  onNewMemoriesFetched,
}: BankExplorerDrawerProps) {
  const { t, i18n } = useTranslation();
  const [explorerQuery, setExplorerQuery] = useState("");
  const [bankRagSources, setBankRagSources] = useState<string[]>([]);
  const [bankLoading, setBankLoading] = useState(false);
  const [expandedMemoryIds, setExpandedMemoryIds] = useState<Set<string>>(() => new Set());

  const activeExplorerBank = useMemo(() => {
    if (explorerBank && explorerBanks.includes(explorerBank)) return explorerBank;
    return explorerBanks[0] ?? "";
  }, [explorerBank, explorerBanks]);

  const fetchBankExplorerItems = useCallback(
    async (bank: string | null, query: string, includeRagQuery = false) => {
      const cleanQuery = query.trim();
      setBankLoading(true);
      try {
        const cleanBank = bank && bank.trim().length > 0 ? bank.trim() : null;
        const recallPromise = hindsightApi?.recall
          ? hindsightApi
              .recall(cleanQuery, cleanBank, 60)
              .catch(() => [] as HindsightRecallItem[])
          : Promise.resolve([] as HindsightRecallItem[]);

        const ragPromise =
          includeRagQuery && cleanQuery.length > 0 && raglightApi?.query
            ? raglightApi
                .query(cleanQuery, 8)
                .catch(() => ({ answer: "", sources: [] as string[] }))
            : Promise.resolve(null);

        const [rows, ragRes] = await Promise.all([recallPromise, ragPromise]);

        if (Array.isArray(rows) && rows.length > 0) {
          onNewMemoriesFetched(rows);
        }

        if (ragRes && Array.isArray(ragRes.sources)) {
          setBankRagSources(
            ragRes.sources.filter((s) => typeof s === "string" && s.trim().length > 0)
          );
        }
      } finally {
        setBankLoading(false);
      }
    },
    [onNewMemoriesFetched]
  );

  useEffect(() => {
    if (!open || fetchTrigger === 0) return;
    void fetchBankExplorerItems(
      activeExplorerBank || null,
      explorerQuery,
      explorerCategory === "files"
    );
    // Intentionally trigger on open/fetchTrigger requests from parent pill clicks.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, fetchTrigger]);

  const toggleMemoryExpanded = useCallback((id: string) => {
    setExpandedMemoryIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const handleExplorerSubmit = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    void fetchBankExplorerItems(
      activeExplorerBank || null,
      explorerQuery,
      explorerCategory === "files" || ragEnabled || ragRunning
    );
  };

  const getCategoryLabel = (bucket: "all" | BankSourceBucket): string => {
    const keyMap: Record<"all" | BankSourceBucket, string> = {
      all: "hermes.station.bankCategoryAll",
      experience: "hermes.station.bankCategoryExperience",
      observation: "hermes.station.bankCategoryObservation",
      world: "hermes.station.bankCategoryWorld",
      files: "hermes.station.bankCategoryFiles",
      other: "hermes.station.bankCategoryOther",
    };
    const key = keyMap[bucket];
    if (i18n.exists(key)) return t(key);
    if (bucket === "files") return t("settings.raglight.sourcesLabel");
    return bucket;
  };

  const creatingSet = useMemo(() => new Set(creatingMemoryIds), [creatingMemoryIds]);
  const activeSet = useMemo(() => new Set(activeMemoryIds), [activeMemoryIds]);

  const bankScopedMemories = useMemo(() => {
    if (!activeExplorerBank) return combinedMemories;
    return combinedMemories.filter(
      (m) => (m.bank || activeExplorerBank) === activeExplorerBank
    );
  }, [activeExplorerBank, combinedMemories]);

  const bankBucketCounts = useMemo(() => {
    const counts: Record<BankSourceBucket, number> = {
      experience: 0,
      observation: 0,
      world: 0,
      files: 0,
      other: 0,
    };
    bankScopedMemories.forEach((m) => {
      counts[classifyMemoryCategory(m.source)] += 1;
    });
    return counts;
  }, [bankScopedMemories]);

  const filteredBankMemories = useMemo(() => {
    const q = explorerQuery.trim().toLowerCase();
    return bankScopedMemories.filter((m) => {
      const bucket = classifyMemoryCategory(m.source);
      if (explorerCategory !== "all" && bucket !== explorerCategory) return false;
      if (!q) return true;
      return (
        m.content.toLowerCase().includes(q) ||
        (m.source ?? "").toLowerCase().includes(q) ||
        (m.bank ?? "").toLowerCase().includes(q)
      );
    });
  }, [bankScopedMemories, explorerCategory, explorerQuery]);

  const filteredRagFolders = useMemo(() => {
    const q = explorerQuery.trim().toLowerCase();
    if (!q) return ragFolders;
    return ragFolders.filter((f) => f.toLowerCase().includes(q));
  }, [ragFolders, explorerQuery]);

  const filteredRagSources = useMemo(() => {
    const q = explorerQuery.trim().toLowerCase();
    if (!q) return bankRagSources;
    return bankRagSources.filter((s) => s.toLowerCase().includes(q));
  }, [bankRagSources, explorerQuery]);

  const bankFilesTotalCount =
    bankBucketCounts.files + ragFolders.length + bankRagSources.length;

  if (!open) return null;

  return (
    <div
      data-testid="aura-bank-explorer"
      className="pointer-events-auto flex flex-col min-h-0 w-[min(420px,100%)] flex-1 rounded-aura-md backdrop-blur-xl bg-aura-surface/75 border border-cyan-400/35 shadow-xl overflow-hidden"
    >
      {/* Explorer Header */}
      <div className="flex items-center justify-between gap-2 px-3 py-2 border-b border-aura-border/35 shrink-0">
        <div className="flex items-center gap-1.5 min-w-0">
          <Brain className="h-3.5 w-3.5 text-cyan-300 shrink-0" aria-hidden="true" />
          <span className="text-xs font-semibold text-aura-primary truncate">
            {t("hermes.station.hindsightLabel")}
          </span>
          <Badge variant="info" className="text-[10px] shrink-0">
            {t("settings.hindsight.banksCount", { count: explorerBanks.length })}
          </Badge>
        </div>
        <div className="flex items-center gap-1 shrink-0">
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={bankLoading}
            onClick={() =>
              void fetchBankExplorerItems(
                activeExplorerBank || null,
                explorerQuery,
                explorerCategory === "files" || ragEnabled || ragRunning
              )
            }
            aria-label={t("settings.raglight.refreshButton")}
            className="h-6 w-6 p-0 rounded-full text-aura-secondary hover:text-aura-primary"
          >
            <RefreshCw
              className={`h-3 w-3 ${bankLoading ? "animate-spin" : ""}`}
              aria-hidden="true"
            />
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={onClose}
            aria-label={t("compact.close")}
            className="h-6 w-6 p-0 rounded-full text-aura-secondary hover:text-aura-primary"
          >
            <X className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
        </div>
      </div>

      {/* Bank Tabs Strip */}
      {explorerBanks.length > 0 && (
        <div className="flex items-center gap-1.5 overflow-x-auto px-3 py-1.5 border-b border-aura-border/25 shrink-0">
          {explorerBanks.map((bank) => {
            const active = bank === activeExplorerBank;
            const countForBank = combinedMemories.filter(
              (m) => (m.bank || bank) === bank
            ).length;
            return (
              <button
                key={bank}
                type="button"
                onClick={() => {
                  onSelectBank(bank);
                  onFocusNode(`bank-${bank}`);
                  void fetchBankExplorerItems(bank, explorerQuery, false);
                }}
                className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium whitespace-nowrap transition-colors cursor-pointer border ${
                  active
                    ? "bg-cyan-500/20 border-cyan-400/70 text-cyan-200"
                    : "bg-aura-surface/40 border-aura-border/35 text-aura-secondary hover:text-aura-primary hover:border-cyan-400/45"
                }`}
              >
                <FolderOpen className="h-3 w-3 shrink-0" aria-hidden="true" />
                <span>{bank}</span>
                <span className="opacity-75">{countForBank}</span>
              </button>
            );
          })}
        </div>
      )}

      {/* Recall / Filter Bar + Category Filter Pills */}
      <div className="px-3 py-2 space-y-2 border-b border-aura-border/25 shrink-0">
        <form onSubmit={handleExplorerSubmit} className="flex items-center gap-1.5">
          <div className="relative flex-1 min-w-0">
            <Search
              className="pointer-events-none absolute left-2 top-1/2 -translate-y-1/2 h-3 w-3 text-aura-muted"
              aria-hidden="true"
            />
            <input
              type="search"
              value={explorerQuery}
              onChange={(e) => setExplorerQuery(e.target.value)}
              placeholder={t("settings.hindsight.testRecallPlaceholder")}
              aria-label={t("settings.hindsight.testRecallPlaceholder")}
              className="w-full h-7 rounded-aura-sm bg-aura-surface/60 border border-aura-border/40 pl-7 pr-2 text-[11px] text-aura-primary placeholder:text-aura-muted focus:outline-none focus:border-cyan-400/65"
            />
          </div>
          <Button
            type="submit"
            size="sm"
            variant="secondary"
            disabled={bankLoading}
            className="h-7 px-2 text-[11px] shrink-0"
          >
            {t("settings.raglight.testQueryButton")}
          </Button>
          {(explorerQuery.trim().length > 0 || explorerCategory !== "all") && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => {
                setExplorerQuery("");
                onSelectCategory("all");
              }}
              aria-label={t("kanban.clearFilters")}
              className="h-7 px-1.5 text-[11px] shrink-0 text-aura-secondary hover:text-aura-primary"
            >
              {t("kanban.clearFilters")}
            </Button>
          )}
        </form>

        <div className="flex flex-wrap items-center gap-1">
          <button
            type="button"
            aria-pressed={explorerCategory === "all"}
            aria-label={t("hermes.station.memoriesOrbiting", {
              count: bankScopedMemories.length,
            })}
            onClick={() => onSelectCategory("all")}
            className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-medium border transition-colors cursor-pointer ${
              explorerCategory === "all"
                ? "bg-cyan-500/20 border-cyan-400/70 text-cyan-200"
                : "bg-aura-surface/40 border-aura-border/35 text-aura-secondary hover:text-aura-primary"
            }`}
          >
            <Layers className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
            {i18n.exists("hermes.station.bankCategoryAll") && (
              <span>{t("hermes.station.bankCategoryAll")}</span>
            )}
            <span>{bankScopedMemories.length}</span>
          </button>

          {(
            [
              { key: "experience", Icon: Sparkles },
              { key: "observation", Icon: Eye },
              { key: "world", Icon: Globe },
              { key: "other", Icon: Brain },
            ] as const
          ).map(({ key, Icon }) => (
            <button
              key={key}
              type="button"
              aria-pressed={explorerCategory === key}
              onClick={() => onSelectCategory(key)}
              className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-medium border transition-colors cursor-pointer ${
                explorerCategory === key
                  ? "bg-cyan-500/20 border-cyan-400/70 text-cyan-200"
                  : "bg-aura-surface/40 border-aura-border/35 text-aura-secondary hover:text-aura-primary"
              }`}
            >
              <Icon className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
              <span>{getCategoryLabel(key)}</span>
              <span className="opacity-75">{bankBucketCounts[key]}</span>
            </button>
          ))}

          <button
            type="button"
            aria-pressed={explorerCategory === "files"}
            onClick={() => onSelectCategory("files")}
            className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-medium border transition-colors cursor-pointer ${
              explorerCategory === "files"
                ? "bg-cyan-500/20 border-cyan-400/70 text-cyan-200"
                : "bg-aura-surface/40 border-aura-border/35 text-aura-secondary hover:text-aura-primary"
            }`}
          >
            <FileText className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
            <span>{getCategoryLabel("files")}</span>
            <span className="opacity-75">{bankFilesTotalCount}</span>
          </button>
        </div>
      </div>

      {/* Scrollable List of Bank Memories & Files */}
      <div className="flex-1 min-h-0 overflow-y-auto px-3 py-2 space-y-2">
        {filteredBankMemories.length > 0 && (
          <div className="space-y-1.5">
            {filteredBankMemories.map((m) => {
              const nodeId = getFallbackMemoryId(m);
              const rowKey = getMemoryKey(m);
              const isFocused = selectedNodeId === nodeId;
              const isExpandedRow = expandedMemoryIds.has(rowKey);
              const isCreating = creatingSet.has(nodeId);
              const isUsing = activeSet.has(nodeId);
              const bucket = classifyMemoryCategory(m.source);

              return (
                <div
                  key={rowKey}
                  className={`rounded-aura-sm border px-2.5 py-2 transition-colors ${
                    isFocused
                      ? "bg-cyan-500/15 border-cyan-400/70"
                      : "bg-aura-surface/45 border-aura-border/30 hover:border-cyan-400/45"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2 mb-1">
                    <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                      <span className="inline-flex items-center gap-1 rounded-aura-sm border border-cyan-400/35 bg-cyan-500/10 px-1.5 py-0.5 text-[10px] font-mono text-cyan-200">
                        {bucket === "experience" && (
                          <Sparkles className="h-2.5 w-2.5" aria-hidden="true" />
                        )}
                        {bucket === "observation" && (
                          <Eye className="h-2.5 w-2.5" aria-hidden="true" />
                        )}
                        {bucket === "world" && (
                          <Globe className="h-2.5 w-2.5" aria-hidden="true" />
                        )}
                        {bucket === "files" && (
                          <FileText className="h-2.5 w-2.5" aria-hidden="true" />
                        )}
                        {bucket === "other" && (
                          <Brain className="h-2.5 w-2.5" aria-hidden="true" />
                        )}
                        <span>{m.source || bucket}</span>
                      </span>
                      {(isCreating || isUsing) && (
                        <span
                          aria-label={t("hermes.station.neuralPulseActive")}
                          className="inline-block h-2 w-2 rounded-full bg-cyan-300 animate-pulse"
                        />
                      )}
                      {m.createdAt && (
                        <span className="text-[10px] text-aura-muted">
                          {formatMemoryDate(m.createdAt)}
                        </span>
                      )}
                    </div>
                    <button
                      type="button"
                      onClick={() => onFocusNode(nodeId)}
                      aria-label={t("hermes.station.selectNodeHint")}
                      className="p-1 rounded-full text-aura-muted hover:text-cyan-300 transition-colors cursor-pointer shrink-0"
                    >
                      <Orbit className="h-3 w-3" aria-hidden="true" />
                    </button>
                  </div>

                  <button
                    type="button"
                    onClick={() => {
                      toggleMemoryExpanded(rowKey);
                      onFocusNode(nodeId);
                    }}
                    className="w-full text-left cursor-pointer"
                  >
                    <p
                      className={`text-[11px] text-aura-primary leading-relaxed break-words ${
                        isExpandedRow ? "" : "line-clamp-3"
                      }`}
                    >
                      {m.content}
                    </p>
                  </button>
                </div>
              );
            })}
          </div>
        )}

        {(explorerCategory === "all" || explorerCategory === "files") &&
          (filteredRagFolders.length > 0 || filteredRagSources.length > 0) && (
            <div className="space-y-1.5 pt-1 border-t border-aura-border/25">
              <div className="flex items-center justify-between gap-2 text-[10px] font-medium text-cyan-200/90">
                <span className="inline-flex items-center gap-1 truncate">
                  <Database className="h-3 w-3 shrink-0" aria-hidden="true" />
                  {t("settings.raglight.foldersLabel")}
                </span>
                <span className="shrink-0 opacity-75">
                  {filteredRagFolders.length + filteredRagSources.length}
                </span>
              </div>

              {filteredRagFolders.map((folder, idx) => {
                const folderNodeId = `rag-folder-${idx}-${folder}`;
                const isFocused = selectedNodeId === folderNodeId;
                return (
                  <button
                    key={folderNodeId}
                    type="button"
                    onClick={() => onFocusNode(folderNodeId)}
                    className={`w-full text-left flex items-center justify-between gap-2 rounded-aura-sm border px-2.5 py-1.5 transition-colors cursor-pointer ${
                      isFocused
                        ? "bg-cyan-500/15 border-cyan-400/70"
                        : "bg-aura-surface/40 border-aura-border/30 hover:border-cyan-400/45"
                    }`}
                  >
                    <div className="flex items-center gap-2 min-w-0">
                      <FolderOpen
                        className="h-3.5 w-3.5 text-cyan-300 shrink-0"
                        aria-hidden="true"
                      />
                      <div className="min-w-0">
                        <div className="text-[11px] font-medium text-aura-primary truncate">
                          {formatRagFileName(folder)}
                        </div>
                        <div className="text-[10px] font-mono text-aura-muted truncate">
                          {folder}
                        </div>
                      </div>
                    </div>
                    <Orbit className="h-3 w-3 text-aura-muted shrink-0" aria-hidden="true" />
                  </button>
                );
              })}

              {filteredRagSources.map((sourcePath, idx) => (
                <div
                  key={`${sourcePath}-${idx}`}
                  className="flex items-center gap-2 rounded-aura-sm border border-aura-border/30 bg-aura-surface/40 px-2.5 py-1.5"
                >
                  <FileText
                    className="h-3.5 w-3.5 text-cyan-300 shrink-0"
                    aria-hidden="true"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="text-[11px] font-medium text-aura-primary truncate">
                      {formatRagFileName(sourcePath)}
                    </div>
                    <div className="text-[10px] font-mono text-aura-muted truncate">
                      {sourcePath}
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )}

        {filteredBankMemories.length === 0 &&
          (explorerCategory !== "files" ||
            (filteredRagFolders.length === 0 && filteredRagSources.length === 0)) && (
            <div className="rounded-aura-sm border border-aura-border/25 bg-aura-surface/30 px-3 py-4 text-center text-[11px] text-aura-muted">
              {explorerCategory === "files"
                ? t("settings.raglight.emptyResult")
                : explorerQuery.trim().length > 0 || explorerCategory !== "all"
                  ? t("settings.hindsight.emptyRecall")
                  : t("hermes.station.noMemories")}
            </div>
          )}
      </div>
    </div>
  );
}
