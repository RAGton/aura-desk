import { memo, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Cpu, Database, FolderOpen, Orbit, Triangle } from "lucide-react";

import { Badge } from "../ui";
import { formatMemoryDate } from "./galaxyTopology";
import type { BankSourceBucket, GraphNode, GraphTopology } from "./pyramidMath";

export interface NodePreviewCardProps {
  topology: GraphTopology;
  selectedNodeId: string | null;
  subscribeHover: (listener: (id: string | null) => void) => () => void;
  aiOnline: boolean;
  aiStatusLabel: string;
  liveStateLabel: string;
  hindsightStatusLabel: string;
  raglightStatusLabel: string;
  activeExplorerBank: string;
  orbitMemoryCount: number;
  ragFoldersCount: number;
  hasSideInset: boolean;
  onOpenBankExplorer: (bank?: string | null, category?: "all" | BankSourceBucket) => void;
}

export const NodePreviewCard = memo(function NodePreviewCard({
  topology,
  selectedNodeId,
  subscribeHover,
  aiOnline,
  aiStatusLabel,
  liveStateLabel,
  hindsightStatusLabel,
  raglightStatusLabel,
  activeExplorerBank,
  orbitMemoryCount,
  ragFoldersCount,
  hasSideInset,
  onOpenBankExplorer,
}: NodePreviewCardProps) {
  const { t } = useTranslation();
  const [hoveredNodeId, setHoveredNodeId] = useState<string | null>(null);

  useEffect(() => {
    return subscribeHover(setHoveredNodeId);
  }, [subscribeHover]);

  const activeGraphNode: GraphNode | null = hoveredNodeId
    ? topology.nodeMap.get(hoveredNodeId) ?? null
    : selectedNodeId
      ? topology.nodeMap.get(selectedNodeId) ?? null
      : null;

  if (!activeGraphNode) {
    return (
      <div
        className={`pointer-events-none flex-wrap items-center gap-2 rounded-xl border border-sky-400/15 bg-slate-950/55 backdrop-blur-md px-3 py-1.5 text-[11px] text-slate-300/85 ${
          hasSideInset ? "hidden xl:flex" : "hidden lg:flex"
        }`}
      >
        <Triangle className="h-3 w-3 text-sky-400 shrink-0" aria-hidden="true" />
        <span>{t("hermes.station.dragHint")}</span>
        {orbitMemoryCount > 0 && (
          <span className="inline-flex items-center gap-1 text-sky-200/95">
            <Orbit className="h-3 w-3 text-sky-400" aria-hidden="true" />
            {t("hermes.station.memoriesOrbiting", { count: orbitMemoryCount })}
          </span>
        )}
        {ragFoldersCount > 0 && (
          <span className="inline-flex items-center gap-1 text-cyan-300/90">
            <Database className="h-3 w-3" aria-hidden="true" />
            {t("hermes.station.raglightNodesCount", { count: ragFoldersCount })}
          </span>
        )}
        {orbitMemoryCount > 0 || ragFoldersCount > 0 ? (
          <span>{t("hermes.station.selectNodeHint")}</span>
        ) : (
          <span>{t("hermes.station.noMemories")}</span>
        )}
      </div>
    );
  }

  return (
    <div className="pointer-events-auto max-w-sm rounded-aura-md backdrop-blur-xl bg-aura-surface/65 border border-aura-border/40 px-3.5 py-2.5 shadow-lg space-y-1">
      {activeGraphNode.kind === "apex" && (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <Badge variant={aiOnline ? "info" : "warning"} className="text-[11px]">
              <Cpu className="h-3 w-3" aria-hidden="true" />
              {t("hermes.station.apexLabel")}
            </Badge>
            <span className="text-[11px] text-aura-secondary">{liveStateLabel}</span>
          </div>
          <p className="text-xs text-aura-primary">{aiStatusLabel}</p>
        </>
      )}

      {activeGraphNode.kind === "bank" && (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => onOpenBankExplorer(activeGraphNode.bank, "all")}
              className={`inline-flex items-center gap-1 rounded-aura-sm border px-2 py-0.5 text-[11px] font-medium cursor-pointer hover:border-cyan-400/70 ${activeGraphNode.pillClass}`}
            >
              <FolderOpen className="h-3 w-3 shrink-0" aria-hidden="true" />
              {t("hermes.station.memoryBankTag", { bank: activeGraphNode.bank })}
            </button>
            <span className="text-[11px] text-aura-secondary">
              {activeGraphNode.memoryCount > 0
                ? t("hermes.station.memoriesOrbiting", {
                    count: activeGraphNode.memoryCount,
                  })
                : hindsightStatusLabel}
            </span>
          </div>
          <p className="text-xs text-aura-secondary">
            {activeGraphNode.memoryCount > 0
              ? t("hermes.station.selectNodeHint")
              : t("hermes.station.noMemories")}
          </p>
        </>
      )}

      {activeGraphNode.kind === "memory" && (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => onOpenBankExplorer(activeGraphNode.bank, "all")}
              className={`inline-flex items-center gap-1 rounded-aura-sm border px-2 py-0.5 text-[11px] font-medium cursor-pointer hover:border-cyan-400/70 ${activeGraphNode.pillClass}`}
            >
              <FolderOpen className="h-3 w-3 shrink-0" aria-hidden="true" />
              {t("hermes.station.memoryBankTag", { bank: activeGraphNode.bank })}
            </button>
            {!activeGraphNode.isFallback && activeGraphNode.source && (
              <span className="text-[11px] text-aura-muted truncate">
                {activeGraphNode.source}
              </span>
            )}
            {!activeGraphNode.isFallback && activeGraphNode.createdAt && (
              <span className="text-[10px] text-aura-muted">
                {formatMemoryDate(activeGraphNode.createdAt)}
              </span>
            )}
          </div>
          <p className="text-xs text-aura-primary leading-relaxed line-clamp-3">
            {activeGraphNode.isFallback
              ? t("hermes.station.noMemories")
              : activeGraphNode.content}
          </p>
        </>
      )}

      {activeGraphNode.kind === "raglight-hub" && (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => onOpenBankExplorer(activeExplorerBank, "files")}
              className="cursor-pointer"
            >
              <Badge variant="success" className="text-[11px]">
                <Database className="h-3 w-3" aria-hidden="true" />
                {t("hermes.station.raglightLabel")}
              </Badge>
            </button>
            <span className="text-[11px] text-aura-secondary">
              {t("hermes.station.raglightNodesCount", {
                count: activeGraphNode.folderCount,
              })}
            </span>
          </div>
          <p className="text-xs text-aura-primary">{raglightStatusLabel}</p>
        </>
      )}

      {activeGraphNode.kind === "raglight" && (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => onOpenBankExplorer(activeExplorerBank, "files")}
              className="cursor-pointer"
            >
              <Badge variant="success" className="text-[11px]">
                <Database className="h-3 w-3" aria-hidden="true" />
                {t("hermes.station.raglightLabel")}
              </Badge>
            </button>
            <span className="text-[11px] text-aura-muted truncate">
              {raglightStatusLabel}
            </span>
          </div>
          <p className="text-xs text-aura-primary font-mono truncate">
            {activeGraphNode.isFallback ? raglightStatusLabel : activeGraphNode.folder}
          </p>
        </>
      )}
    </div>
  );
});
