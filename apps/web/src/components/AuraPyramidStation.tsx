import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { useTranslation } from "react-i18next";
import {
  Activity,
  Box,
  Brain,
  Cpu,
  Database,
  Maximize2,
  Minimize2,
  RotateCcw,
  Search,
  SlidersHorizontal,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";

import {
  type AiProviderStatus,
  type HindsightGalaxyGlobe,
  type HindsightGalaxySnapshot,
  type HindsightRecallItem,
  type HindsightStatus,
  type RaglightStatus,
} from "../lib/ipc";
import { AuraSpaceBackdrop } from "./AuraSpaceBackdrop";
import { MemoryGlobeInspector, type ConnectedGalaxyGlobe } from "./MemoryGlobeInspector";
import { Badge, Button } from "./ui";
import { BankExplorerDrawer } from "./pyramid/BankExplorerDrawer";
import { NodePreviewCard } from "./pyramid/NodePreviewCard";
import {
  buildGraphTopology,
  getFallbackMemoryId,
  getMemoryKey,
} from "./pyramid/galaxyTopology";
import {
  CAM_DIST,
  CYAN_RGB,
  DEFAULT_PITCH,
  DEFAULT_YAW,
  DEFAULT_ZOOM,
  HINDSIGHT_RINGS,
  ICE_RGB,
  MAX_ACTIVE_PULSES,
  MAX_ACTIVE_SHOCKWAVES,
  MAX_ORBIT_MEMORIES,
  MAX_PITCH,
  MAX_ZOOM,
  MIN_PITCH,
  MIN_ZOOM,
  RAGLIGHT_RING,
  clamp,
  computePyramidDilation,
  computeVoiceHarmonic,
  lerp,
  lerpVec3,
  projectView,
  ringPointToWorld,
  rotateView,
  smoothstep,
  type ActiveModelNodeDescriptor,
  type BankSourceBucket,
  type EnergyPulse,
  type ExplosionEffect,
  type GraphNode,
  type GraphTopology,
  type MemorySignalMode,
  type PreparedNode,
  type PreparedPyramidAuraShell,
  type Rgb,
  type SceneSnapshot,
  type Shockwave,
  type Vec3,
} from "./pyramid/pyramidMath";
import {
  createRenderScratch,
  drawActiveModelNodesPass,
  drawBackgroundStars,
  drawBloomingPyramid,
  drawClusterNodeLabels,
  drawClusterSectors,
  drawEnergyPulsesAndShockwaves,
  drawGraphEdges,
  drawIntelligenceCorePass,
  drawListeningRipples,
  drawNodesPass,
  drawOpeningExplosion,
  drawOrbitRingsPass,
  drawPyramidalVoiceAuraPass,
  drawVoiceAuraBloom,
  preparePyramidalAuraShell,
} from "./pyramid/pyramidRenderer";

export type { ActiveModelNodeDescriptor };

export interface AuraPyramidStationProps {
  aiStatus: AiProviderStatus | null;
  hindsightStatus: HindsightStatus | null;
  raglightStatus: RaglightStatus | null;
  memories?: HindsightRecallItem[];
  galaxySnapshot?: HindsightGalaxySnapshot | null;
  focusedMemoryId?: string | null;
  onFocusedMemoryHandled?: () => void;
  onOpenHindsightBank?: (bankId: string) => void;
  creatingMemoryIds?: string[];
  activeMemoryIds?: string[];
  activePulseTick?: number;
  speaking?: boolean;
  thinking?: boolean;
  listening?: boolean;
  processing?: boolean;
  toolActive?: boolean;
  hasError?: boolean;
  getAudioAmplitude?: () => number;
  activeModels?: ActiveModelNodeDescriptor[];
  expanded?: boolean;
  onExpandedChange?: (expanded: boolean) => void;
  onOpenSettings?: () => void;
  hudInsetLeftPx?: number;
  hudInsetRightPx?: number;
}

interface HitEntry {
  id: string;
  sx: number;
  sy: number;
  radiusPx: number;
}

export function AuraPyramidStation({
  aiStatus,
  hindsightStatus,
  raglightStatus,
  memories = [],
  galaxySnapshot = null,
  focusedMemoryId = null,
  onFocusedMemoryHandled,
  onOpenHindsightBank,
  creatingMemoryIds = [],
  activeMemoryIds = [],
  activePulseTick = 0,
  speaking = false,
  thinking = false,
  listening = false,
  processing = false,
  toolActive = false,
  hasError = false,
  getAudioAmplitude,
  activeModels = [],
  expanded: expandedProp,
  onExpandedChange,
  onOpenSettings,
  hudInsetLeftPx = 0,
  hudInsetRightPx = 0,
}: AuraPyramidStationProps) {
  const { t } = useTranslation();
  const [internalExpanded, setInternalExpanded] = useState(false);
  const isExpanded = expandedProp !== undefined ? expandedProp : internalExpanded;

  const setExpandedState = useCallback(
    (next: boolean | ((prev: boolean) => boolean)) => {
      const resolved = typeof next === "function" ? next(isExpanded) : next;
      if (expandedProp === undefined) {
        setInternalExpanded(resolved);
      }
      onExpandedChange?.(resolved);
    },
    [expandedProp, isExpanded, onExpandedChange]
  );

  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [galaxySearch, setGalaxySearch] = useState("");
  const [enable4d, setEnable4d] = useState(true);
  const [pulseLit, setPulseLit] = useState(false);

  // Isolated hover state (never triggers full AuraPyramidStation re-renders)
  const hoveredNodeIdRef = useRef<string | null>(null);
  const hoverListenersRef = useRef<Set<(id: string | null) => void>>(new Set());
  const subscribeHover = useCallback((listener: (id: string | null) => void) => {
    hoverListenersRef.current.add(listener);
    listener(hoveredNodeIdRef.current);
    return () => {
      hoverListenersRef.current.delete(listener);
    };
  }, []);
  const setHoveredNode = useCallback((nextId: string | null) => {
    if (hoveredNodeIdRef.current === nextId) return;
    hoveredNodeIdRef.current = nextId;
    hoverListenersRef.current.forEach((fn) => fn(nextId));
  }, []);

  // Bank Explorer drawer controls
  const [bankExplorerOpen, setBankExplorerOpen] = useState(false);
  const [explorerBank, setExplorerBank] = useState<string>("");
  const [explorerCategory, setExplorerCategory] = useState<"all" | BankSourceBucket>("all");
  const [bankQueriedMemories, setBankQueriedMemories] = useState<HindsightRecallItem[]>([]);
  const [explorerFetchTrigger, setExplorerFetchTrigger] = useState(0);

  useEffect(() => {
    if (activePulseTick <= 0) return;
    setPulseLit(true);
    const id = setTimeout(() => setPulseLit(false), 1400);
    return () => clearTimeout(id);
  }, [activePulseTick]);

  const aiOnline = Boolean(aiStatus?.ready);
  const aiModel = aiStatus?.model?.trim();
  const aiStatusLabel = aiOnline
    ? aiModel || aiStatus?.activeProvider || t("hermes.station.aiReady")
    : t("hermes.station.aiOffline");

  const hindsightOnline = Boolean(hindsightStatus?.online || galaxySnapshot?.online);
  const hindsightBanks = useMemo(() => {
    const names = new Set<string>(hindsightStatus?.banks ?? []);
    (galaxySnapshot?.banks ?? []).forEach((b) => {
      if (b.id) names.add(b.id);
    });
    return Array.from(names);
  }, [hindsightStatus?.banks, galaxySnapshot?.banks]);
  const hindsightTotalCount = useMemo(() => {
    if (typeof galaxySnapshot?.totalRealNodes === "number" && galaxySnapshot.totalRealNodes > 0) {
      return galaxySnapshot.totalRealNodes;
    }
    if (memories.length > 0) return memories.length;
    return hindsightStatus?.localCount ?? 0;
  }, [galaxySnapshot?.totalRealNodes, memories.length, hindsightStatus?.localCount]);

  const hindsightStatusLabel = hindsightOnline
    ? t("hermes.station.hindsightOnline", {
        banks: hindsightBanks.length || 1,
        count: hindsightTotalCount,
      })
    : t("hermes.station.hindsightLocal", { count: hindsightTotalCount });

  const ragEnabled = Boolean(raglightStatus?.enabled);
  const ragRunning = Boolean(raglightStatus?.running);
  const ragReady = Boolean(raglightStatus?.installed);
  const ragFolders = useMemo(() => raglightStatus?.folders ?? [], [raglightStatus?.folders]);
  const ragFoldersCount = ragFolders.length;
  const raglightStatusLabel = ragRunning
    ? t("hermes.station.raglightOnline", { folders: ragFoldersCount })
    : ragReady
      ? t("hermes.station.raglightReady", { folders: ragFoldersCount })
      : t("hermes.station.raglightIdle");

  const globeMetaMap = useMemo(() => {
    const map = new Map<string, HindsightGalaxyGlobe>();
    for (const g of galaxySnapshot?.globes ?? []) {
      if (g.id) map.set(g.id, g);
    }
    return map;
  }, [galaxySnapshot?.globes]);

  const combinedMemories = useMemo(() => {
    const merged: HindsightRecallItem[] = [];
    const seen = new Set<string>();
    const appendUnique = (items: HindsightRecallItem[]) => {
      for (let i = 0; i < items.length; i += 1) {
        const item = items[i];
        const key = getMemoryKey(item);
        if (!seen.has(key)) {
          seen.add(key);
          merged.push(item);
        }
      }
    };
    const snapshotRecall: HindsightRecallItem[] = (galaxySnapshot?.globes ?? []).map((g) => ({
      id: g.id,
      bank: g.bankId,
      content: g.content,
      source: g.factType || "hindsight_http",
      createdAt: g.date ?? null,
    }));
    appendUnique(snapshotRecall);
    appendUnique(memories);
    appendUnique(bankQueriedMemories);
    return merged;
  }, [galaxySnapshot?.globes, memories, bankQueriedMemories]);

  const handleNewMemoriesFetched = useCallback((rows: HindsightRecallItem[]) => {
    setBankQueriedMemories((prev) => {
      const seen = new Set<string>();
      const merged: HindsightRecallItem[] = [];
      for (const item of [...rows, ...prev]) {
        const key = getMemoryKey(item);
        if (!seen.has(key)) {
          seen.add(key);
          merged.push(item);
        }
      }
      return merged.slice(0, 120);
    });
  }, []);

  const explorerBanks = useMemo(() => {
    const set = new Set<string>();
    if (hindsightStatus?.defaultBank?.trim()) set.add(hindsightStatus.defaultBank.trim());
    hindsightBanks.forEach((b) => {
      if (b.trim()) set.add(b.trim());
    });
    combinedMemories.forEach((m) => {
      if (m.bank?.trim()) set.add(m.bank.trim());
    });
    return Array.from(set);
  }, [hindsightStatus?.defaultBank, hindsightBanks, combinedMemories]);

  const activeExplorerBank = useMemo(() => {
    if (explorerBank && explorerBanks.includes(explorerBank)) return explorerBank;
    return explorerBanks[0] ?? "";
  }, [explorerBank, explorerBanks]);

  const topology = useMemo(
    () =>
      buildGraphTopology(
        combinedMemories,
        hindsightBanks,
        ragFolders,
        ragEnabled,
        ragRunning,
        globeMetaMap,
        galaxySnapshot?.links
      ),
    [
      combinedMemories,
      hindsightBanks,
      ragFolders,
      ragEnabled,
      ragRunning,
      globeMetaMap,
      galaxySnapshot?.links,
    ]
  );

  const orbitMemoryCount = Math.min(combinedMemories.length, MAX_ORBIT_MEMORIES);
  const selectedGraphNode = useMemo(
    () => (selectedNodeId ? topology.nodeMap.get(selectedNodeId) ?? null : null),
    [topology, selectedNodeId]
  );

  // Refs for 60fps animation loop without React re-renders
  const viewportRef = useRef<HTMLElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const scratchRef = useRef(createRenderScratch());
  const sizeRef = useRef({ width: 760, height: 520, dpr: 1 });
  const yawRef = useRef(DEFAULT_YAW);
  const pitchRef = useRef(DEFAULT_PITCH);
  const lookYawRef = useRef(0);
  const lookPitchRef = useRef(0);
  const lastEmittedCamRef = useRef({ yaw: 0, pitch: 0, zoom: DEFAULT_ZOOM });
  const velYawRef = useRef(0);
  const velPitchRef = useRef(0);
  const zoomRef = useRef(DEFAULT_ZOOM);
  const targetZoomRef = useRef(DEFAULT_ZOOM);
  const expandProgressRef = useRef(isExpanded ? 1 : 0);
  const wAngleRef = useRef(0.35);
  const timeRef = useRef(0);
  const speakLevelRef = useRef(0);
  const thinkLevelRef = useRef(0);
  const listenLevelRef = useRef(0);
  const processLevelRef = useRef(0);
  const toolLevelRef = useRef(0);
  const errorLevelRef = useRef(0);
  const voiceAmpRef = useRef(0);
  const getAudioAmplitudeRef = useRef(getAudioAmplitude);
  getAudioAmplitudeRef.current = getAudioAmplitude;

  const resettingRef = useRef(false);
  const flyTargetRef = useRef<{ yaw: number; pitch: number; zoom: number } | null>(null);
  const draggingRef = useRef(false);
  const activePointerIdRef = useRef<number | null>(null);
  const didDragRef = useRef(false);
  const pointerLastRef = useRef({ x: 0, y: 0 });
  const reducedMotionRef = useRef(false);
  const projectedHitsRef = useRef<HitEntry[]>([]);
  const pyramidCenterHitRef = useRef<{ sx: number; sy: number; radius: number } | null>(null);

  const pulsesRef = useRef<EnergyPulse[]>([]);
  const shockwavesRef = useRef<Shockwave[]>([]);
  const lastPulseTickRef = useRef(activePulseTick);
  const pulseTimerRef = useRef(0);
  const seenMemoryIdsRef = useRef<Set<string>>(new Set());
  const hasBootMemoriesRef = useRef(false);
  const prevSignalTickRef = useRef(activePulseTick);
  const prevSpeakingSignalRef = useRef(speaking);
  const memorySignalMapRef = useRef<
    Map<string, { mode: MemorySignalMode; expiresAt: number }>
  >(new Map());
  const explosionRef = useRef<ExplosionEffect>({
    active: false,
    progress: 0,
    sparks: [],
  });
  const wasExpandedOpenRef = useRef(isExpanded);
  const scrollExpandSyncRef = useRef<(next: boolean) => void>(() => {});
  scrollExpandSyncRef.current = (next: boolean) => {
    if (next !== isExpanded) {
      setExpandedState(next);
    }
  };

  const activeNodeIdForCanvas = selectedNodeId;
  const snapshotRef = useRef<SceneSnapshot>({
    aiOnline,
    hindsightOnline,
    ragRunning,
    ragReady,
    speaking,
    thinking,
    listening,
    processing,
    toolActive,
    hasError,
    activeModels,
    expanded: isExpanded,
    enable4d,
    activePulseTick,
    activeNodeId: activeNodeIdForCanvas,
    topology,
    hudInsetLeftPx,
    hudInsetRightPx,
  });

  snapshotRef.current = {
    aiOnline,
    hindsightOnline,
    ragRunning,
    ragReady,
    speaking,
    thinking,
    listening,
    processing,
    toolActive,
    hasError,
    activeModels,
    expanded: isExpanded,
    enable4d,
    activePulseTick,
    activeNodeId: hoveredNodeIdRef.current ?? selectedNodeId,
    topology,
    hudInsetLeftPx,
    hudInsetRightPx,
  };

  const emitCameraOrbit = useCallback((force = false) => {
    if (typeof window === "undefined") return;
    const yaw = lookYawRef.current;
    const pitch = lookPitchRef.current;
    const zoom = zoomRef.current;
    const lastCam = lastEmittedCamRef.current;
    if (
      force ||
      Math.abs(yaw - lastCam.yaw) > 0.0005 ||
      Math.abs(pitch - lastCam.pitch) > 0.0005 ||
      Math.abs(zoom - lastCam.zoom) > 0.001
    ) {
      lastCam.yaw = yaw;
      lastCam.pitch = pitch;
      lastCam.zoom = zoom;
      window.dispatchEvent(
        new CustomEvent("auradesk://camera-orbit", { detail: { yaw, pitch, zoom } })
      );
    }
  }, []);

  const spawnShockwave = useCallback((nodeId: string, rgb: Rgb) => {
    if (shockwavesRef.current.length >= MAX_ACTIVE_SHOCKWAVES) {
      shockwavesRef.current.shift();
    }
    shockwavesRef.current.push({ nodeId, progress: 0, rgb });
  }, []);

  const spawnPulseCascade = useCallback(
    (topo: GraphTopology, burst: boolean) => {
      const hubEdges = topo.edges.filter((e) => e.kind === "apex-hub");
      if (hubEdges.length === 0) return;

      const count = burst ? Math.min(hubEdges.length, 4) : 1;
      const offset = Math.floor(Math.random() * hubEdges.length);
      for (let i = 0; i < count; i += 1) {
        if (pulsesRef.current.length >= MAX_ACTIVE_PULSES) {
          pulsesRef.current.shift();
        }
        const edge = hubEdges[(offset + i) % hubEdges.length];
        pulsesRef.current.push({
          edgeKey: edge.key,
          fromId: edge.fromId,
          toId: edge.toId,
          progress: 0,
          speed: 0.95 + Math.random() * 0.45,
          rgb: edge.rgb,
          hop: 0,
        });
      }
      if (burst) {
        spawnShockwave("apex-core", CYAN_RGB);
      }
    },
    [spawnShockwave]
  );

  const spawnNodeBurst = useCallback(
    (topo: GraphTopology, node: GraphNode) => {
      spawnShockwave(node.id, node.rgb);
      const connected = topo.adjacency.get(node.id) ?? [];
      for (let i = 0; i < Math.min(connected.length, 4); i += 1) {
        if (pulsesRef.current.length >= MAX_ACTIVE_PULSES) {
          pulsesRef.current.shift();
        }
        const edge = connected[i];
        const targetId = edge.fromId === node.id ? edge.toId : edge.fromId;
        pulsesRef.current.push({
          edgeKey: edge.key,
          fromId: node.id,
          toId: targetId,
          progress: 0,
          speed: 1.15,
          rgb: node.rgb,
          hop: 2,
        });
      }
    },
    [spawnShockwave]
  );

  const spawnOpeningExplosion = useCallback(
    (topo: GraphTopology) => {
      if (reducedMotionRef.current) return;
      const sparks: Array<{ dir: Vec3; speed: number; size: number }> = [];
      const sparkCount = 28;
      for (let i = 0; i < sparkCount; i += 1) {
        const y = 1 - ((i + 0.5) / sparkCount) * 2;
        const r = Math.sqrt(Math.max(0, 1 - y * y));
        const phi = i * Math.PI * (3 - Math.sqrt(5));
        sparks.push({
          dir: { x: Math.cos(phi) * r, y, z: Math.sin(phi) * r },
          speed: 1.75 + (i % 5) * 0.34,
          size: 1.4 + (i % 3) * 0.65,
        });
      }
      explosionRef.current = { active: true, progress: 0, sparks };

      spawnShockwave("apex-core", ICE_RGB);
      for (let i = 0; i < topo.edges.length; i += 1) {
        if (pulsesRef.current.length >= MAX_ACTIVE_PULSES) break;
        const edge = topo.edges[i];
        if (edge.kind === "apex-hub" || edge.kind === "rag-bridge" || i % 2 === 0) {
          pulsesRef.current.push({
            edgeKey: edge.key,
            fromId: edge.fromId,
            toId: edge.toId,
            progress: 0,
            speed: 1.15 + (i % 4) * 0.18,
            rgb: edge.kind === "rag-bridge" ? ICE_RGB : edge.rgb,
            hop: edge.kind === "apex-hub" ? 0 : 2,
          });
        }
      }
    },
    [spawnShockwave]
  );

  // Deterministic memory signal detection (never depends on array index)
  useEffect(() => {
    const nowT = timeRef.current;
    const nowWall = Date.now();
    const sigMap = memorySignalMapRef.current;

    if (!hasBootMemoriesRef.current) {
      if (memories.length > 0) {
        memories.forEach((m) => {
          const id = getFallbackMemoryId(m);
          seenMemoryIdsRef.current.add(id);
          if (m.createdAt) {
            const age = nowWall - new Date(m.createdAt).getTime();
            if (!Number.isNaN(age) && age >= 0 && age < 12000) {
              sigMap.set(id, { mode: "creating", expiresAt: nowT + 6.0 });
            }
          }
        });
        hasBootMemoriesRef.current = true;
      } else if (activePulseTick > 0) {
        hasBootMemoriesRef.current = true;
      }
    } else {
      memories.forEach((m) => {
        const id = getFallbackMemoryId(m);
        if (!seenMemoryIdsRef.current.has(id)) {
          seenMemoryIdsRef.current.add(id);
          sigMap.set(id, { mode: "creating", expiresAt: nowT + 6.5 });
          const node = topology.nodeMap.get(id);
          if (node) spawnNodeBurst(topology, node);
        }
      });
    }

    const pulseIncreased = activePulseTick > prevSignalTickRef.current;
    const startedSpeaking = speaking && !prevSpeakingSignalRef.current;
    prevSignalTickRef.current = activePulseTick;
    prevSpeakingSignalRef.current = speaking;

    if ((pulseIncreased || startedSpeaking) && memories.length > 0) {
      const topUsed = Math.min(4, memories.length);
      for (let i = 0; i < topUsed; i += 1) {
        const id = getFallbackMemoryId(memories[i]);
        const existing = sigMap.get(id);
        if (!existing || existing.mode !== "creating" || existing.expiresAt <= nowT) {
          sigMap.set(id, { mode: "using", expiresAt: nowT + 5.5 });
          const node = topology.nodeMap.get(id);
          if (node) spawnNodeBurst(topology, node);
        }
      }
    }

    creatingMemoryIds.forEach((id) => {
      sigMap.set(id, { mode: "creating", expiresAt: nowT + 6.0 });
    });
    activeMemoryIds.forEach((id) => {
      const cur = sigMap.get(id);
      if (!cur || cur.mode !== "creating") {
        sigMap.set(id, { mode: "using", expiresAt: nowT + 5.0 });
      }
    });
  }, [memories, activePulseTick, speaking, creatingMemoryIds, activeMemoryIds, topology, spawnNodeBurst]);

  const drawScene = useCallback(
    (dt: number) => {
      const canvas = canvasRef.current;
      if (!canvas) return;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      const snap = snapshotRef.current;
      const scratch = scratchRef.current;
      const { width, height, dpr } = sizeRef.current;

      const still = reducedMotionRef.current;
      const rate = still ? 1 : 1 - Math.exp(-Math.max(0.001, dt) * 6.0);
      const zoomRate = still ? 1 : 1 - Math.exp(-Math.max(0.001, dt) * 4.4);
      const expandRate = still ? 1 : 1 - Math.exp(-Math.max(0.001, dt) * 2.8);
      const ampRate = still ? 1 : 1 - Math.exp(-Math.max(0.001, dt) * 14.0);

      speakLevelRef.current = lerp(speakLevelRef.current, snap.speaking ? 1 : 0, rate);
      thinkLevelRef.current = lerp(
        thinkLevelRef.current,
        snap.thinking && !snap.speaking ? 1 : snap.thinking ? 0.35 : 0,
        rate
      );
      listenLevelRef.current = lerp(
        listenLevelRef.current,
        snap.listening && !snap.speaking && !snap.thinking ? 1 : 0,
        rate
      );
      processLevelRef.current = lerp(processLevelRef.current, snap.processing ? 1 : 0, rate);
      toolLevelRef.current = lerp(toolLevelRef.current, snap.toolActive ? 1 : 0, rate);
      errorLevelRef.current = lerp(errorLevelRef.current, snap.hasError ? 1 : 0, rate);

      const rawAmp = snap.speaking ? clamp(getAudioAmplitudeRef.current?.() ?? 0, 0, 1) : 0;
      voiceAmpRef.current = lerp(voiceAmpRef.current, rawAmp, ampRate);

      zoomRef.current = lerp(zoomRef.current, targetZoomRef.current, zoomRate);
      const scrollExpandBoost = clamp((zoomRef.current - 1.03) / 0.28, 0, 1);
      const targetExpand = Math.max(snap.expanded ? 1 : 0, scrollExpandBoost);
      if (targetExpand >= 0.32 && !wasExpandedOpenRef.current) {
        wasExpandedOpenRef.current = true;
        spawnOpeningExplosion(snap.topology);
      } else if (targetExpand < 0.08 && wasExpandedOpenRef.current) {
        wasExpandedOpenRef.current = false;
      }

      expandProgressRef.current = lerp(expandProgressRef.current, targetExpand, expandRate);
      const expandSmooth = smoothstep(expandProgressRef.current);

      if (!still && explosionRef.current.active) {
        explosionRef.current.progress += dt * 1.15;
        if (explosionRef.current.progress >= 1) {
          explosionRef.current.active = false;
          explosionRef.current.progress = 0;
        }
      }

      if (!still) {
        timeRef.current += dt;
        wAngleRef.current +=
          dt *
          (0.34 +
            listenLevelRef.current * 0.6 +
            thinkLevelRef.current * 1.95 +
            processLevelRef.current * 1.2 +
            speakLevelRef.current * (1.05 + 0.55 * Math.sin(timeRef.current * 7.8)));
      }

      if (snap.activePulseTick > lastPulseTickRef.current) {
        lastPulseTickRef.current = snap.activePulseTick;
        if (!still) {
          spawnPulseCascade(snap.topology, true);
        }
      }

      if (!still) {
        pulseTimerRef.current += dt;
        const interval =
          speakLevelRef.current > 0.3
            ? 0.24
            : thinkLevelRef.current > 0.3 || processLevelRef.current > 0.3
              ? 0.34
              : listenLevelRef.current > 0.3
                ? 0.46
                : expandSmooth > 0.6
                  ? 2.1
                  : 0;
        if (interval > 0 && pulseTimerRef.current >= interval) {
          pulseTimerRef.current = 0;
          spawnPulseCascade(
            snap.topology,
            speakLevelRef.current > 0.3 || thinkLevelRef.current > 0.3 || processLevelRef.current > 0.3
          );
        }
      }

      if (!still && pulsesRef.current.length > 0) {
        const nextPulses: EnergyPulse[] = [];
        for (let i = 0; i < pulsesRef.current.length; i += 1) {
          const p = pulsesRef.current[i];
          const np = p.progress + dt * p.speed;
          if (np < 1) {
            nextPulses.push({ ...p, progress: np });
          } else {
            spawnShockwave(p.toId, p.rgb);
            if (p.hop === 0) {
              const children = (snap.topology.adjacency.get(p.toId) ?? []).filter(
                (e) => e.fromId === p.toId && e.kind === "hub-leaf"
              );
              const pickCount = Math.min(children.length, 2);
              const startIdx =
                children.length > 0 ? Math.floor(Math.random() * children.length) : 0;
              for (let c = 0; c < pickCount; c += 1) {
                if (nextPulses.length >= MAX_ACTIVE_PULSES) break;
                const childEdge = children[(startIdx + c) % children.length];
                nextPulses.push({
                  edgeKey: childEdge.key,
                  fromId: childEdge.fromId,
                  toId: childEdge.toId,
                  progress: 0,
                  speed: 1.35 + Math.random() * 0.35,
                  rgb: childEdge.rgb,
                  hop: 1,
                });
              }
            } else if (p.hop === 1) {
              const bridges = (snap.topology.adjacency.get(p.toId) ?? []).filter(
                (e) => e.kind === "rag-bridge" || e.kind === "cross-link"
              );
              if (bridges.length > 0 && nextPulses.length < MAX_ACTIVE_PULSES) {
                const br = bridges[Math.floor(Math.random() * bridges.length)];
                const dest = br.fromId === p.toId ? br.toId : br.fromId;
                nextPulses.push({
                  edgeKey: br.key,
                  fromId: p.toId,
                  toId: dest,
                  progress: 0,
                  speed: 1.25,
                  rgb: br.kind === "rag-bridge" ? ICE_RGB : br.rgb,
                  hop: 2,
                });
              }
            }
          }
        }
        pulsesRef.current = nextPulses;
      }

      if (!still && shockwavesRef.current.length > 0) {
        const nextSw: Shockwave[] = [];
        for (let i = 0; i < shockwavesRef.current.length; i += 1) {
          const sw = shockwavesRef.current[i];
          const np = sw.progress + dt * 1.65;
          if (np < 1) {
            nextSw.push({ ...sw, progress: np });
          }
        }
        shockwavesRef.current = nextSw;
      }

      if (!draggingRef.current) {
        if (flyTargetRef.current) {
          const ft = flyTargetRef.current;
          const flyRate = still ? 1 : 1 - Math.exp(-Math.max(0.001, dt) * 5.2);
          yawRef.current = lerp(yawRef.current, ft.yaw, flyRate);
          pitchRef.current = lerp(pitchRef.current, ft.pitch, flyRate);
          targetZoomRef.current = lerp(targetZoomRef.current, ft.zoom, flyRate);
          if (
            Math.abs(yawRef.current - ft.yaw) < 0.01 &&
            Math.abs(pitchRef.current - ft.pitch) < 0.01
          ) {
            flyTargetRef.current = null;
          }
        } else if (resettingRef.current) {
          const resetRate = still ? 1 : 1 - Math.exp(-Math.max(0.001, dt) * 6.5);
          yawRef.current = lerp(yawRef.current, DEFAULT_YAW, resetRate);
          pitchRef.current = lerp(pitchRef.current, DEFAULT_PITCH, resetRate);
          lookYawRef.current = lerp(lookYawRef.current, 0, resetRate);
          lookPitchRef.current = lerp(lookPitchRef.current, 0, resetRate);
          if (
            Math.abs(yawRef.current - DEFAULT_YAW) < 0.005 &&
            Math.abs(pitchRef.current - DEFAULT_PITCH) < 0.005 &&
            Math.abs(lookYawRef.current) < 0.005 &&
            Math.abs(lookPitchRef.current) < 0.005
          ) {
            yawRef.current = DEFAULT_YAW;
            pitchRef.current = DEFAULT_PITCH;
            lookYawRef.current = 0;
            lookPitchRef.current = 0;
            resettingRef.current = false;
          }
        } else {
          yawRef.current += velYawRef.current * dt;
          pitchRef.current = clamp(pitchRef.current + velPitchRef.current * dt, MIN_PITCH, MAX_PITCH);
          lookYawRef.current += velYawRef.current * dt * 1.15;
          lookPitchRef.current = clamp(
            lookPitchRef.current + velPitchRef.current * dt,
            MIN_PITCH,
            MAX_PITCH
          );
          const damping = Math.exp(-dt * 4.5);
          velYawRef.current *= damping;
          velPitchRef.current *= damping;
          if (!still) {
            const baseSpin = 0.24 - expandSmooth * 0.08;
            const idleSpin =
              Math.max(0.06, baseSpin * (1 - speakLevelRef.current * 0.72)) +
              thinkLevelRef.current * 0.72 +
              processLevelRef.current * 0.38 +
              listenLevelRef.current * 0.09;
            yawRef.current += dt * idleSpin;
          }
        }
      }

      emitCameraOrbit(false);

      const t = timeRef.current;
      const yaw = yawRef.current + speakLevelRef.current * 0.11 * Math.sin(t * 2.4);
      const pitch =
        pitchRef.current +
        speakLevelRef.current * 0.055 * Math.sin(t * 6.8) +
        thinkLevelRef.current * 0.14 * Math.sin(t * 2.1);

      ctx.save();
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.clearRect(0, 0, width, height);

      const insetL = width >= 1024 ? snap.hudInsetLeftPx : 0;
      const insetR = width >= 1024 ? snap.hudInsetRightPx : 0;
      const usableWidth = Math.max(320, width - insetL - insetR);
      const cx = insetL + usableWidth * 0.5;
      const cy = height < 400 ? height * 0.54 : height * 0.44;
      const baseFocal = Math.min(usableWidth * 0.72, height * 0.96);
      const focal = baseFocal * zoomRef.current;

      drawBackgroundStars(ctx, width, height, t);

      // Reuse scratch collections to minimize per-frame GC allocations
      const { preparedMap, backNodes, frontNodes, activeSignals } = scratch;
      preparedMap.clear();
      backNodes.length = 0;
      frontNodes.length = 0;
      activeSignals.clear();

      const activeHindsightRings = new Set<number>();
      let hasRagRing = false;

      for (let i = 0; i < snap.topology.nodes.length; i += 1) {
        const node = snap.topology.nodes[i];
        let orbitPos: Vec3 = { x: 0, y: 0, z: 0 };
        let alphaScale = 1;

        if (node.kind === "apex") {
          orbitPos = node.orbitPos;
          alphaScale = expandSmooth;
        } else if (node.kind === "raglight-hub") {
          orbitPos = { x: 0, y: 0, z: 0 };
          alphaScale = expandSmooth;
        } else if (node.kind === "bank") {
          const ring = HINDSIGHT_RINGS[node.orbitRingIndex];
          const theta = node.orbitPhase + t * ring.speed;
          const bob = 0.04 * Math.sin(t * 1.6 + node.bobOffset);
          orbitPos = node.showInCollapsed
            ? ringPointToWorld(ring, theta, bob)
            : { x: 0, y: 0, z: 0 };
          if (node.showInCollapsed) activeHindsightRings.add(node.orbitRingIndex);
          alphaScale = node.showInCollapsed ? 1 : expandSmooth;
        } else if (node.kind === "memory") {
          const ring = HINDSIGHT_RINGS[node.orbitRingIndex];
          const theta = node.orbitPhase + t * ring.speed;
          const bob = 0.04 * Math.sin(t * 1.6 + node.bobOffset);
          orbitPos = ringPointToWorld(ring, theta, bob);
          activeHindsightRings.add(node.orbitRingIndex);
          alphaScale = 1;
        } else if (node.kind === "raglight") {
          const theta = node.orbitPhase + t * RAGLIGHT_RING.speed;
          const bob = 0.04 * Math.sin(t * 1.6 + node.bobOffset);
          orbitPos = ringPointToWorld(RAGLIGHT_RING, theta, bob);
          hasRagRing = true;
          alphaScale = 1;
        }

        if (alphaScale <= 0.02) continue;

        const drift: Vec3 =
          expandSmooth > 0.02
            ? {
                x: Math.sin(t * 0.7 + i * 1.1) * 0.03 * expandSmooth,
                y: Math.cos(t * 0.85 + i * 0.9) * 0.03 * expandSmooth,
                z: Math.sin(t * 0.65 + i * 1.3) * 0.03 * expandSmooth,
              }
            : { x: 0, y: 0, z: 0 };

        const worldBase = lerpVec3(orbitPos, node.graphPos, expandSmooth);
        const world: Vec3 = {
          x: worldBase.x + drift.x,
          y: worldBase.y + drift.y,
          z: worldBase.z + drift.z,
        };
        const view = rotateView(world, yaw, pitch);
        const proj = projectView(view, cx, cy, focal);
        if (!proj) continue;

        const radiusPx = node.radiusBase * (CAM_DIST / proj.depth) * (0.85 + 0.15 * zoomRef.current);
        const prep: PreparedNode = { node, world, proj, radiusPx, alphaScale };
        preparedMap.set(node.id, prep);
        if (view.z < 0) backNodes.push(prep);
        else frontNodes.push(prep);
      }

      backNodes.sort((a, b) => a.proj.view.z - b.proj.view.z);
      frontNodes.sort((a, b) => a.proj.view.z - b.proj.view.z);

      const hindsightRings = Array.from(activeHindsightRings.values());
      const activityBoost = Math.max(
        speakLevelRef.current,
        thinkLevelRef.current * 0.85,
        processLevelRef.current * 0.8,
        listenLevelRef.current
      );
      const ragActive = snap.ragRunning || snap.activeNodeId?.startsWith("rag") === true;

      memorySignalMapRef.current.forEach((entry, id) => {
        if (entry.expiresAt > t) {
          activeSignals.set(id, entry.mode);
        } else {
          memorySignalMapRef.current.delete(id);
        }
      });

      // Compute harmonic & dilation ONCE per frame
      const voiceHarmonic = computeVoiceHarmonic(t);
      const pyramidDilation = computePyramidDilation(
        t,
        speakLevelRef.current,
        thinkLevelRef.current,
        listenLevelRef.current,
        voiceHarmonic,
        voiceAmpRef.current
      );

      if (hindsightRings.length > 0 || hasRagRing) {
        drawOrbitRingsPass(
          ctx,
          hindsightRings,
          hasRagRing,
          ragActive,
          expandSmooth,
          yaw,
          pitch,
          cx,
          cy,
          focal,
          activityBoost,
          false
        );
      }
      drawNodesPass(
        ctx,
        backNodes,
        null,
        null,
        expandSmooth,
        t,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        snap.activeNodeId,
        activeSignals,
        ragActive
      );

      drawListeningRipples(
        ctx,
        t,
        listenLevelRef.current,
        expandSmooth,
        yaw,
        pitch,
        cx,
        cy,
        focal
      );

      drawVoiceAuraBloom(
        ctx,
        voiceHarmonic,
        speakLevelRef.current,
        listenLevelRef.current,
        expandSmooth,
        zoomRef.current,
        yaw,
        pitch,
        cx,
        cy,
        focal
      );

      const auraEnvelopeScale =
        pyramidDilation * (1.14 + speakLevelRef.current * 0.18 + thinkLevelRef.current * 0.08) +
        expandSmooth * 0.25;
      const auraEnvelopeAlpha =
        (0.22 +
          speakLevelRef.current * 0.58 +
          thinkLevelRef.current * 0.44 +
          listenLevelRef.current * 0.25) *
        (1 - expandSmooth * 0.65);
      const auraEnvelopeSpin =
        thinkLevelRef.current > 0.2 && speakLevelRef.current < 0.2 ? -t * 0.65 : t * 0.18;
      const auraEnvelopeShell = preparePyramidalAuraShell(
        auraEnvelopeScale,
        auraEnvelopeSpin,
        yaw,
        pitch,
        cx,
        cy,
        focal
      );

      const waveShells: Array<{ shell: PreparedPyramidAuraShell; alpha: number }> = [];
      const waveDrive = Math.max(speakLevelRef.current, listenLevelRef.current * 0.45);
      if (waveDrive > 0.05 && expandSmooth < 0.75) {
        const waveCount = speakLevelRef.current > 0.1 ? 3 : 1;
        for (let k = 0; k < waveCount; k += 1) {
          const wavePhase = t === 0 ? 0.35 : (t * 0.95 + k / waveCount) % 1;
          const waveAlpha =
            Math.sin(wavePhase * Math.PI) *
            (0.62 * speakLevelRef.current + 0.22 * listenLevelRef.current) *
            (1 - expandSmooth * 0.75);
          if (waveAlpha > 0.02) {
            const waveScale =
              pyramidDilation *
              (1.12 + wavePhase * (0.55 + speakLevelRef.current * 0.42));
            waveShells.push({
              shell: preparePyramidalAuraShell(
                waveScale,
                -t * 0.22 + k * 0.4,
                yaw,
                pitch,
                cx,
                cy,
                focal
              ),
              alpha: waveAlpha,
            });
          }
        }
      }

      drawPyramidalVoiceAuraPass(
        ctx,
        auraEnvelopeShell,
        auraEnvelopeAlpha,
        1.15 + speakLevelRef.current * 0.45,
        false
      );
      for (let w = 0; w < waveShells.length; w += 1) {
        drawPyramidalVoiceAuraPass(ctx, waveShells[w].shell, waveShells[w].alpha, 1.3, false);
      }

      const { apexProj, rightFacetProj, centerProj } = drawBloomingPyramid(
        ctx,
        t,
        yaw,
        pitch,
        wAngleRef.current,
        expandSmooth,
        cx,
        cy,
        focal,
        speakLevelRef.current,
        thinkLevelRef.current,
        listenLevelRef.current,
        voiceHarmonic,
        pyramidDilation,
        snap
      );

      drawIntelligenceCorePass(
        ctx,
        t,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        expandSmooth,
        speakLevelRef.current,
        voiceAmpRef.current,
        thinkLevelRef.current,
        processLevelRef.current,
        toolLevelRef.current,
        errorLevelRef.current,
        apexProj,
        centerProj
      );

      drawActiveModelNodesPass(
        ctx,
        snap.activeModels,
        t,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        expandSmooth,
        apexProj,
        processLevelRef.current,
        toolLevelRef.current
      );

      drawPyramidalVoiceAuraPass(
        ctx,
        auraEnvelopeShell,
        auraEnvelopeAlpha,
        1.15 + speakLevelRef.current * 0.45,
        true
      );
      for (let w = 0; w < waveShells.length; w += 1) {
        drawPyramidalVoiceAuraPass(ctx, waveShells[w].shell, waveShells[w].alpha, 1.3, true);
      }

      if (hindsightRings.length > 0 || hasRagRing) {
        drawOrbitRingsPass(
          ctx,
          hindsightRings,
          hasRagRing,
          ragActive,
          expandSmooth,
          yaw,
          pitch,
          cx,
          cy,
          focal,
          activityBoost,
          true
        );
      }
      drawClusterSectors(ctx, snap.topology.clusters, expandSmooth, t, yaw, pitch, cx, cy, focal);
      drawGraphEdges(
        ctx,
        snap.topology.edges,
        expandSmooth,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        snap.activeNodeId,
        activeSignals,
        pulsesRef.current,
        scratch
      );
      drawNodesPass(
        ctx,
        frontNodes,
        apexProj,
        rightFacetProj,
        expandSmooth,
        t,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        snap.activeNodeId,
        activeSignals,
        ragActive
      );
      drawClusterNodeLabels(
        ctx,
        frontNodes,
        expandSmooth,
        zoomRef.current,
        width,
        height,
        snap.activeNodeId,
        activeSignals,
        scratch
      );
      drawOpeningExplosion(ctx, explosionRef.current, yaw, pitch, cx, cy, focal);
      drawEnergyPulsesAndShockwaves(
        ctx,
        pulsesRef.current,
        shockwavesRef.current,
        preparedMap,
        apexProj
      );

      // Update hit targets for pointer picking
      const nextHits: HitEntry[] = [];
      for (let i = 0; i < backNodes.length; i += 1) {
        const item = backNodes[i];
        nextHits.push({ id: item.node.id, sx: item.proj.sx, sy: item.proj.sy, radiusPx: item.radiusPx });
      }
      for (let i = 0; i < frontNodes.length; i += 1) {
        const item = frontNodes[i];
        nextHits.push({ id: item.node.id, sx: item.proj.sx, sy: item.proj.sy, radiusPx: item.radiusPx });
      }
      projectedHitsRef.current = nextHits;
      pyramidCenterHitRef.current = centerProj
        ? { sx: centerProj.sx, sy: centerProj.sy, radius: Math.max(46, focal * 0.24) }
        : null;

      ctx.restore();
    },
    [emitCameraOrbit, spawnOpeningExplosion, spawnPulseCascade, spawnShockwave]
  );

  // Canvas lifecycle: sizing, ResizeObserver, reduced-motion, wheel zoom, RAF loop
  useEffect(() => {
    const viewport = viewportRef.current;
    const canvas = canvasRef.current;
    if (!viewport || !canvas) return;

    const measure = () => {
      const rect = viewport.getBoundingClientRect();
      const width = Math.max(260, Math.floor(rect.width) || 760);
      const height = Math.max(150, Math.floor(rect.height) || 520);
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      sizeRef.current = { width, height, dpr };
      canvas.width = Math.floor(width * dpr);
      canvas.height = Math.floor(height * dpr);
      canvas.style.width = `${width}px`;
      canvas.style.height = `${height}px`;
    };
    measure();

    const mq =
      typeof window !== "undefined" && typeof window.matchMedia === "function"
        ? window.matchMedia("(prefers-reduced-motion: reduce)")
        : null;
    reducedMotionRef.current = Boolean(mq?.matches);

    let rafId: number | null = null;
    let lastTs = 0;

    const tick = (ts: number) => {
      const dt = lastTs === 0 ? 0.016 : Math.min(0.05, (ts - lastTs) / 1000);
      lastTs = ts;
      drawScene(dt);
      if (!reducedMotionRef.current) {
        rafId = requestAnimationFrame(tick);
      }
    };

    const startOrRenderStatic = () => {
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      if (reducedMotionRef.current) {
        expandProgressRef.current = snapshotRef.current.expanded ? 1 : 0;
        drawScene(0);
      } else {
        lastTs = 0;
        rafId = requestAnimationFrame(tick);
      }
    };

    const handleMotionChange = (ev: MediaQueryListEvent) => {
      reducedMotionRef.current = ev.matches;
      startOrRenderStatic();
    };
    mq?.addEventListener?.("change", handleMotionChange);

    const handleWheel = (ev: WheelEvent) => {
      ev.preventDefault();
      resettingRef.current = false;
      const normalizedDelta = ev.deltaMode === 1 ? ev.deltaY * 18 : ev.deltaY;
      const nextZoom = clamp(
        targetZoomRef.current - normalizedDelta * 0.0009,
        MIN_ZOOM,
        MAX_ZOOM
      );
      targetZoomRef.current = nextZoom;

      if (normalizedDelta < 0 && nextZoom >= 1.16) {
        scrollExpandSyncRef.current(true);
      } else if (normalizedDelta > 0 && nextZoom <= 1.05) {
        scrollExpandSyncRef.current(false);
      }

      if (reducedMotionRef.current) {
        zoomRef.current = nextZoom;
        expandProgressRef.current =
          nextZoom >= 1.16 ? 1 : nextZoom <= 1.05 ? 0 : expandProgressRef.current;
        emitCameraOrbit(false);
        drawScene(0);
      }
    };
    canvas.addEventListener("wheel", handleWheel, { passive: false });

    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      ro = new ResizeObserver(() => {
        measure();
        if (reducedMotionRef.current) drawScene(0);
      });
      ro.observe(viewport);
    }

    startOrRenderStatic();

    return () => {
      if (rafId !== null) cancelAnimationFrame(rafId);
      ro?.disconnect();
      mq?.removeEventListener?.("change", handleMotionChange);
      canvas.removeEventListener("wheel", handleWheel);
    };
  }, [drawScene, emitCameraOrbit]);

  // Redraw cleanly on prop updates when reduced-motion is enabled
  useEffect(() => {
    if (reducedMotionRef.current) {
      expandProgressRef.current = isExpanded ? 1 : 0;
      drawScene(0);
    }
  }, [
    aiOnline,
    hindsightOnline,
    ragRunning,
    ragReady,
    speaking,
    thinking,
    listening,
    processing,
    toolActive,
    hasError,
    activeModels,
    isExpanded,
    enable4d,
    selectedNodeId,
    topology,
    drawScene,
  ]);

  const hitTestNode = (clientX: number, clientY: number): string | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const x = clientX - rect.left;
    const y = clientY - rect.top;

    let bestId: string | null = null;
    let bestDist = Infinity;
    const hits = projectedHitsRef.current;
    for (let i = 0; i < hits.length; i += 1) {
      const hit = hits[i];
      const threshold = Math.max(16, hit.radiusPx + 10);
      const dist = Math.hypot(x - hit.sx, y - hit.sy);
      if (dist <= threshold && dist < bestDist) {
        bestDist = dist;
        bestId = hit.id;
      }
    }
    return bestId;
  };

  const hitTestPyramidCenter = (clientX: number, clientY: number): boolean => {
    const canvas = canvasRef.current;
    const center = pyramidCenterHitRef.current;
    if (!canvas || !center) return false;
    const rect = canvas.getBoundingClientRect();
    const x = clientX - rect.left;
    const y = clientY - rect.top;
    return Math.hypot(x - center.sx, y - center.sy) <= center.radius;
  };

  const openBankExplorer = useCallback(
    (targetBank?: string | null, category: "all" | BankSourceBucket = "all") => {
      const chosenBank =
        targetBank && targetBank.trim().length > 0 ? targetBank.trim() : activeExplorerBank;
      if (chosenBank) {
        setExplorerBank(chosenBank);
      }
      setExplorerCategory(category);
      setBankExplorerOpen(true);
      setExplorerFetchTrigger((n) => n + 1);
    },
    [activeExplorerBank]
  );

  const focusNodeIn3d = useCallback(
    (nodeId: string) => {
      resettingRef.current = false;
      setBankExplorerOpen(false);
      setSelectedNodeId(nodeId);
      setExpandedState(true);
      const node = topology.nodeMap.get(nodeId);
      if (node) {
        spawnNodeBurst(topology, node);
        const pos = node.graphPos;
        const targetYaw = -Math.atan2(pos.x, pos.z);
        const targetPitch = clamp(
          Math.atan2(pos.y, Math.hypot(pos.x, pos.z) || 1),
          MIN_PITCH,
          MAX_PITCH
        );
        const targetZoom = 1.72;
        flyTargetRef.current = { yaw: targetYaw, pitch: targetPitch, zoom: targetZoom };
        targetZoomRef.current = targetZoom;
        if (reducedMotionRef.current) {
          yawRef.current = targetYaw;
          pitchRef.current = targetPitch;
          zoomRef.current = targetZoom;
          expandProgressRef.current = 1;
          flyTargetRef.current = null;
          drawScene(0);
        }
      }
    },
    [drawScene, setExpandedState, spawnNodeBurst, topology]
  );

  useEffect(() => {
    if (!focusedMemoryId) return;
    if (topology.nodeMap.has(focusedMemoryId)) {
      focusNodeIn3d(focusedMemoryId);
      onFocusedMemoryHandled?.();
    }
  }, [focusedMemoryId, focusNodeIn3d, onFocusedMemoryHandled, topology.nodeMap]);

  const connectedGlobes = useMemo<ConnectedGalaxyGlobe[]>(() => {
    if (!selectedGraphNode || selectedGraphNode.kind !== "memory") return [];
    const adjEdges = topology.adjacency.get(selectedGraphNode.id) ?? [];
    const result: ConnectedGalaxyGlobe[] = [];
    const seen = new Set<string>();
    for (const edge of adjEdges) {
      const peerId = edge.fromId === selectedGraphNode.id ? edge.toId : edge.fromId;
      if (seen.has(peerId)) continue;
      const peer = topology.nodeMap.get(peerId);
      if (!peer || peer.kind !== "memory") continue;
      seen.add(peerId);
      result.push({
        id: peer.id,
        bankId: peer.bank,
        title: peer.title || peer.context || peer.content.slice(0, 48),
        linkType: edge.kind,
        entityName: peer.entities?.[0] ?? null,
      });
    }
    return result;
  }, [selectedGraphNode, topology.adjacency, topology.nodeMap]);

  const galaxySearchResults = useMemo(() => {
    const q = galaxySearch.trim().toLowerCase();
    if (!q) return [];
    return topology.nodes
      .filter((n): n is Extract<GraphNode, { kind: "memory" }> => n.kind === "memory")
      .filter((n) => {
        const hay = [
          n.title ?? "",
          n.content,
          n.bank,
          n.context ?? "",
          n.factType ?? "",
          ...(n.entities ?? []),
          ...(n.tags ?? []),
        ]
          .join(" ")
          .toLowerCase();
        return hay.includes(q);
      })
      .slice(0, 8);
  }, [galaxySearch, topology.nodes]);

  const handleBackToGalaxy = useCallback(() => {
    flyTargetRef.current = null;
    setSelectedNodeId(null);
    setHoveredNode(null);
    setBankExplorerOpen(false);
    targetZoomRef.current = isExpanded ? 1.24 : DEFAULT_ZOOM;
    if (reducedMotionRef.current) {
      yawRef.current = DEFAULT_YAW;
      pitchRef.current = DEFAULT_PITCH;
      zoomRef.current = targetZoomRef.current;
      emitCameraOrbit(false);
      drawScene(0);
    } else {
      resettingRef.current = true;
    }
  }, [drawScene, emitCameraOrbit, isExpanded, setHoveredNode]);

  const toggleExpandView = useCallback(() => {
    resettingRef.current = false;
    flyTargetRef.current = null;
    const next = !isExpanded;
    setExpandedState(next);
    targetZoomRef.current = next
      ? Math.max(targetZoomRef.current, 1.38)
      : DEFAULT_ZOOM;
    if (reducedMotionRef.current) {
      zoomRef.current = targetZoomRef.current;
      expandProgressRef.current = next ? 1 : 0;
      emitCameraOrbit(false);
      drawScene(0);
    }
  }, [drawScene, emitCameraOrbit, isExpanded, setExpandedState]);

  const handlePointerDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    // Ignore secondary touches while an active pointer drag is in progress
    if (activePointerIdRef.current !== null) return;
    resettingRef.current = false;
    flyTargetRef.current = null;
    draggingRef.current = true;
    activePointerIdRef.current = e.pointerId;
    didDragRef.current = false;
    velYawRef.current = 0;
    velPitchRef.current = 0;
    pointerLastRef.current = { x: e.clientX, y: e.clientY };
    e.currentTarget.setPointerCapture?.(e.pointerId);
  };

  const handlePointerMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    if (draggingRef.current) {
      if (e.pointerId !== activePointerIdRef.current) return;
      const dx = e.clientX - pointerLastRef.current.x;
      const dy = e.clientY - pointerLastRef.current.y;
      if (Math.abs(dx) > 2 || Math.abs(dy) > 2) {
        didDragRef.current = true;
      }
      pointerLastRef.current = { x: e.clientX, y: e.clientY };

      const sensitivity = 0.0085;
      yawRef.current += dx * sensitivity;
      pitchRef.current = clamp(pitchRef.current + dy * sensitivity, MIN_PITCH, MAX_PITCH);
      lookYawRef.current += dx * sensitivity * 1.15;
      lookPitchRef.current = clamp(
        lookPitchRef.current + dy * sensitivity,
        MIN_PITCH,
        MAX_PITCH
      );
      velYawRef.current = dx * 0.45;
      velPitchRef.current = dy * 0.45;

      if (reducedMotionRef.current) {
        emitCameraOrbit(false);
        drawScene(0);
      }
      return;
    }

    const hitId = hitTestNode(e.clientX, e.clientY);
    if (hitId !== hoveredNodeIdRef.current) {
      setHoveredNode(hitId);
      if (hitId) {
        const node = topology.nodeMap.get(hitId);
        if (node) spawnShockwave(node.id, node.rgb);
      }
    }
    const overCenter = !hitId && !isExpanded && hitTestPyramidCenter(e.clientX, e.clientY);
    e.currentTarget.style.cursor = hitId || overCenter ? "pointer" : "grab";
  };

  const finishPointerDrag = (e: ReactPointerEvent<HTMLCanvasElement>, allowClick: boolean) => {
    if (activePointerIdRef.current !== null && e.pointerId !== activePointerIdRef.current) {
      return;
    }
    const wasDragging = draggingRef.current;
    draggingRef.current = false;
    activePointerIdRef.current = null;
    if (e.currentTarget.hasPointerCapture?.(e.pointerId)) {
      e.currentTarget.releasePointerCapture?.(e.pointerId);
    }
    if (allowClick && wasDragging && !didDragRef.current) {
      const hitId = hitTestNode(e.clientX, e.clientY);
      if (hitId) {
        const node = topology.nodeMap.get(hitId);
        if (node) spawnNodeBurst(topology, node);
        if (node?.kind === "bank") {
          setSelectedNodeId(hitId);
          openBankExplorer(node.bank, "all");
        } else if (node?.kind === "memory") {
          focusNodeIn3d(hitId);
        } else {
          setSelectedNodeId((prev) => (prev === hitId ? null : hitId));
        }
      } else if (!isExpanded && hitTestPyramidCenter(e.clientX, e.clientY)) {
        toggleExpandView();
      } else {
        setSelectedNodeId(null);
      }
    }
    didDragRef.current = false;
  };

  const handleZoomDelta = useCallback(
    (delta: number) => {
      resettingRef.current = false;
      flyTargetRef.current = null;
      const nextZoom = clamp(targetZoomRef.current + delta, MIN_ZOOM, MAX_ZOOM);
      targetZoomRef.current = nextZoom;
      if (delta > 0 && nextZoom >= 1.16) {
        setExpandedState(true);
      } else if (delta < 0 && nextZoom <= 1.05) {
        setExpandedState(false);
      }
      if (reducedMotionRef.current) {
        zoomRef.current = nextZoom;
        emitCameraOrbit(false);
        drawScene(0);
      }
    },
    [drawScene, emitCameraOrbit, setExpandedState]
  );

  const handleResetView = () => {
    flyTargetRef.current = null;
    velYawRef.current = 0;
    velPitchRef.current = 0;
    targetZoomRef.current = isExpanded ? 1.32 : DEFAULT_ZOOM;
    if (reducedMotionRef.current) {
      yawRef.current = DEFAULT_YAW;
      pitchRef.current = DEFAULT_PITCH;
      lookYawRef.current = 0;
      lookPitchRef.current = 0;
      zoomRef.current = targetZoomRef.current;
      emitCameraOrbit(false);
      drawScene(0);
    } else {
      resettingRef.current = true;
    }
  };

  const handleCanvasKeyDown = (e: ReactKeyboardEvent<HTMLCanvasElement>) => {
    const yawStep = 0.14;
    const pitchStep = 0.11;
    let orbited = false;

    if (e.key === "ArrowLeft") {
      yawRef.current -= yawStep;
      lookYawRef.current -= yawStep * 1.15;
      orbited = true;
    } else if (e.key === "ArrowRight") {
      yawRef.current += yawStep;
      lookYawRef.current += yawStep * 1.15;
      orbited = true;
    } else if (e.key === "ArrowUp") {
      pitchRef.current = clamp(pitchRef.current - pitchStep, MIN_PITCH, MAX_PITCH);
      lookPitchRef.current = clamp(lookPitchRef.current - pitchStep, MIN_PITCH, MAX_PITCH);
      orbited = true;
    } else if (e.key === "ArrowDown") {
      pitchRef.current = clamp(pitchRef.current + pitchStep, MIN_PITCH, MAX_PITCH);
      lookPitchRef.current = clamp(lookPitchRef.current + pitchStep, MIN_PITCH, MAX_PITCH);
      orbited = true;
    } else if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      handleZoomDelta(0.22);
      return;
    } else if (e.key === "-" || e.key === "_") {
      e.preventDefault();
      handleZoomDelta(-0.22);
      return;
    } else if (e.key === "Escape") {
      if (bankExplorerOpen) {
        e.preventDefault();
        setBankExplorerOpen(false);
      } else if (selectedNodeId) {
        e.preventDefault();
        handleBackToGalaxy();
      }
      return;
    }

    if (orbited) {
      e.preventDefault();
      resettingRef.current = false;
      flyTargetRef.current = null;
      emitCameraOrbit(false);
      if (reducedMotionRef.current) {
        drawScene(0);
      }
    }
  };

  // Allow Escape to close BankExplorerDrawer or clear selectedNodeId from anywhere inside station
  useEffect(() => {
    if (!bankExplorerOpen && !selectedNodeId) return;
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      if (bankExplorerOpen) {
        setBankExplorerOpen(false);
      } else if (selectedNodeId) {
        handleBackToGalaxy();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [bankExplorerOpen, selectedNodeId, handleBackToGalaxy]);

  const liveStateVariant = speaking
    ? ("info" as const)
    : hasError
      ? ("danger" as const)
      : toolActive
        ? ("warning" as const)
        : processing
          ? ("info" as const)
          : thinking
            ? ("warning" as const)
            : listening
              ? ("success" as const)
              : pulseLit
                ? ("info" as const)
                : ("neutral" as const);

  const liveStateLabel = speaking
    ? t("hermes.station.speakingState")
    : hasError
      ? t("hermes.station.errorState", { defaultValue: "Execution error" })
      : toolActive
        ? t("hermes.station.toolExecutionState", { defaultValue: "Running tool" })
        : processing
          ? t("hermes.station.processingState", { defaultValue: "Processing" })
          : thinking
            ? t("hermes.station.thinkingState")
            : listening
              ? t("hermes.station.listeningState")
              : pulseLit
                ? t("hermes.station.neuralPulseActive")
                : t("hermes.station.standby");

  const motionState = speaking
    ? "speaking"
    : hasError
      ? "error"
      : toolActive
        ? "tool-execution"
        : processing
          ? "processing"
          : thinking
            ? "thinking"
            : listening
              ? "listening"
              : "idle";

  const hasSideInset = hudInsetLeftPx > 0 || hudInsetRightPx > 0;
  const hudLabelClass = hasSideInset ? "hidden xl:inline" : "hidden sm:inline";
  const hudBtnPadClass = hasSideInset ? "px-2 xl:px-2.5" : "px-2 sm:px-2.5";

  return (
    <section
      ref={viewportRef}
      aria-label={t("hermes.station.title")}
      data-testid="aura-pyramid-station"
      data-aura-motion-state={motionState}
      style={
        {
          "--aura-hud-inset-l": `${hudInsetLeftPx}px`,
          "--aura-hud-inset-r": `${hudInsetRightPx}px`,
        } as CSSProperties
      }
      className="aura-galaxy-surface relative flex-1 w-full h-full min-h-[220px] lg:min-h-[520px] select-none overflow-hidden"
    >
      {/* Fullscreen Open-Space 3D / 4D Canvas (kept first in DOM for pixel assertions, layered at z-10 above WebGL backdrop) */}
      <canvas
        ref={canvasRef}
        role="img"
        tabIndex={0}
        aria-label={t("hermes.station.title")}
        onKeyDown={handleCanvasKeyDown}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={(e) => finishPointerDrag(e, true)}
        onPointerCancel={(e) => finishPointerDrag(e, false)}
        onPointerLeave={(e) => {
          setHoveredNode(null);
          finishPointerDrag(e, false);
        }}
        onDoubleClick={handleResetView}
        className="absolute inset-0 z-10 block h-full w-full touch-none cursor-grab active:cursor-grabbing focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-400/70"
      />

      {/* Deep-Space WebGL Shaders: Starfield, Volumetric Nebulae, Gravitational Black Hole & Saturn Ring */}
      <AuraSpaceBackdrop contained immersive galaxyDark />

      {/* Bounded Top HUD Overlay */}
      <div className="pointer-events-none absolute top-2 left-2 right-2 bottom-2 lg:top-3 lg:left-[calc(0.75rem+var(--aura-hud-inset-l,0px))] lg:right-[calc(0.75rem+var(--aura-hud-inset-r,0px))] lg:bottom-28 z-20 flex flex-wrap items-start justify-between content-start gap-2">
        {/* Top-Left Telemetry Pills + Search + Bank Explorer / Node Inspector */}
        <div
          className={`pointer-events-none flex flex-col items-start gap-1.5 lg:gap-2 min-w-[180px] max-w-full max-h-full ${
            bankExplorerOpen ? "w-full" : "flex-1"
          }`}
        >
          <div className="pointer-events-auto flex flex-wrap items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => onOpenSettings?.()}
              className="inline-flex items-center gap-1.5 rounded-full backdrop-blur-md bg-aura-surface/50 border border-aura-border/35 hover:border-aura-accent/55 px-2.5 py-1 text-[11px] text-aura-primary transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus"
            >
              <Cpu className="h-3 w-3 text-aura-accent shrink-0" aria-hidden="true" />
              <span className="font-medium">{t("hermes.station.apexLabel")}</span>
              <span
                aria-hidden="true"
                className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                  aiOnline ? "bg-aura-info" : "bg-aura-warning"
                }`}
              />
              <span className={`${hudLabelClass} text-aura-secondary truncate max-w-[140px]`}>
                {aiStatusLabel}
              </span>
            </button>

            <button
              type="button"
              aria-expanded={bankExplorerOpen && explorerCategory !== "files"}
              onClick={() => {
                if (bankExplorerOpen && explorerCategory !== "files") {
                  setBankExplorerOpen(false);
                } else {
                  openBankExplorer(activeExplorerBank, "all");
                }
              }}
              className={`inline-flex items-center gap-1.5 rounded-full backdrop-blur-md px-2.5 py-1 text-[11px] text-aura-primary transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus border ${
                bankExplorerOpen && explorerCategory !== "files"
                  ? "bg-cyan-500/20 border-cyan-400/70"
                  : "bg-aura-surface/50 border-aura-border/35 hover:border-cyan-400/55"
              }`}
            >
              <Brain className="h-3 w-3 text-cyan-300 shrink-0" aria-hidden="true" />
              <span className="font-medium">{t("hermes.station.hindsightLabel")}</span>
              <span
                aria-hidden="true"
                className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                  hindsightOnline ? "bg-aura-info" : "bg-cyan-400/80"
                }`}
              />
              <span className={`${hudLabelClass} text-aura-secondary truncate max-w-[140px]`}>
                {hindsightStatusLabel}
              </span>
            </button>

            <button
              type="button"
              aria-expanded={bankExplorerOpen && explorerCategory === "files"}
              onClick={() => {
                if (bankExplorerOpen && explorerCategory === "files") {
                  setBankExplorerOpen(false);
                } else {
                  openBankExplorer(activeExplorerBank, "files");
                }
              }}
              className={`inline-flex items-center gap-1.5 rounded-full backdrop-blur-md px-2.5 py-1 text-[11px] text-aura-primary transition-colors cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-aura-focus border ${
                bankExplorerOpen && explorerCategory === "files"
                  ? "bg-cyan-500/20 border-cyan-400/70"
                  : "bg-aura-surface/50 border-aura-border/35 hover:border-cyan-400/55"
              }`}
            >
              <Database className="h-3 w-3 text-cyan-300 shrink-0" aria-hidden="true" />
              <span className="font-medium">{t("hermes.station.raglightLabel")}</span>
              <span
                aria-hidden="true"
                className={`h-1.5 w-1.5 rounded-full shrink-0 ${
                  ragRunning
                    ? "bg-aura-success"
                    : ragReady
                      ? "bg-aura-info"
                      : "bg-aura-text-muted"
                }`}
              />
              <span className={`${hudLabelClass} text-aura-secondary truncate max-w-[140px]`}>
                {raglightStatusLabel}
              </span>
            </button>

            <Badge
              variant={liveStateVariant}
              className="rounded-full backdrop-blur-md bg-aura-surface/55 px-2.5 py-1 text-[11px]"
            >
              <Activity
                aria-hidden="true"
                className={`h-3 w-3 shrink-0 ${
                  speaking || listening || pulseLit || processing || toolActive ? "animate-pulse" : ""
                }`}
              />
              <span>{liveStateLabel}</span>
            </Badge>
          </div>

          {/* Global Galaxy 3D Search */}
          <div className="aura-galaxy-chrome-scope pointer-events-auto relative w-[min(210px,100%)] lg:w-[min(360px,100%)] shrink-0">
            <div className="flex items-center gap-1.5 rounded-full border border-sky-400/25 bg-slate-950/70 backdrop-blur-md px-3 py-0.5 lg:py-1 shadow-md">
              <Search className="h-3.5 w-3.5 text-sky-300 shrink-0" aria-hidden="true" />
              <input
                type="search"
                data-testid="galaxy-search-input"
                value={galaxySearch}
                onChange={(e) => setGalaxySearch(e.target.value)}
                placeholder={t("hermes.galaxy.searchPlaceholder")}
                aria-label={t("hermes.galaxy.searchPlaceholder")}
                className="w-full bg-transparent text-[11px] text-slate-100 placeholder:text-slate-400 focus:outline-none"
              />
              {galaxySearch && (
                <button
                  type="button"
                  aria-label={t("sessions.cancel")}
                  onClick={() => setGalaxySearch("")}
                  className="text-slate-400 hover:text-white cursor-pointer"
                >
                  <X className="h-3 w-3" aria-hidden="true" />
                </button>
              )}
            </div>

            {galaxySearch.trim().length > 0 && (
              <div className="mt-1 rounded-xl border border-sky-400/30 bg-slate-950/90 backdrop-blur-xl p-1.5 shadow-2xl space-y-1 max-h-56 overflow-y-auto">
                {galaxySearchResults.length === 0 ? (
                  <div className="px-2.5 py-2 text-[11px] text-slate-400">
                    {t("hermes.galaxy.searchEmpty")}
                  </div>
                ) : (
                  galaxySearchResults.map((hit) => (
                    <button
                      key={hit.id}
                      type="button"
                      onClick={() => {
                        setGalaxySearch("");
                        focusNodeIn3d(hit.id);
                      }}
                      className="w-full flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[11px] text-slate-100 hover:bg-sky-500/20 transition-colors cursor-pointer"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="font-medium truncate">
                          {hit.title || hit.context || hit.content.slice(0, 56)}
                        </div>
                        <div className="text-[10px] text-slate-400 truncate">
                          {hit.bank} · {hit.factType || hit.source}
                        </div>
                      </div>
                      <span className="shrink-0 text-[10px] text-sky-300 font-medium">
                        {t("hermes.galaxy.flyTo")}
                      </span>
                    </button>
                  ))
                )}
              </div>
            )}
          </div>

          {bankExplorerOpen ? (
            <BankExplorerDrawer
              open={bankExplorerOpen}
              explorerBank={activeExplorerBank}
              explorerBanks={explorerBanks}
              explorerCategory={explorerCategory}
              combinedMemories={combinedMemories}
              ragFolders={ragFolders}
              ragEnabled={ragEnabled}
              ragRunning={ragRunning}
              selectedNodeId={selectedNodeId}
              creatingMemoryIds={creatingMemoryIds}
              activeMemoryIds={activeMemoryIds}
              fetchTrigger={explorerFetchTrigger}
              onSelectBank={(bank) => setExplorerBank(bank)}
              onSelectCategory={(cat) => setExplorerCategory(cat)}
              onFocusNode={focusNodeIn3d}
              onClose={() => setBankExplorerOpen(false)}
              onNewMemoriesFetched={handleNewMemoriesFetched}
            />
          ) : selectedGraphNode?.kind === "memory" ? (
            <MemoryGlobeInspector
              globe={{
                id: selectedGraphNode.id,
                bankId: selectedGraphNode.bank,
                bankName: selectedGraphNode.bank,
                title:
                  selectedGraphNode.title ||
                  selectedGraphNode.context ||
                  selectedGraphNode.content.slice(0, 64),
                content: selectedGraphNode.isFallback
                  ? t("hermes.station.noMemories")
                  : selectedGraphNode.content,
                factType: selectedGraphNode.factType ?? selectedGraphNode.source,
                date: selectedGraphNode.createdAt,
                context: selectedGraphNode.context,
                documentId: selectedGraphNode.documentId,
                entities: selectedGraphNode.entities ?? [],
                tags: selectedGraphNode.tags ?? [],
              }}
              connectedGlobes={connectedGlobes}
              onSelectGlobe={(id) => focusNodeIn3d(id)}
              onBackToGalaxy={handleBackToGalaxy}
              onOpenHindsightBank={onOpenHindsightBank}
            />
          ) : (
            <NodePreviewCard
              topology={topology}
              selectedNodeId={selectedNodeId}
              subscribeHover={subscribeHover}
              aiOnline={aiOnline}
              aiStatusLabel={aiStatusLabel}
              liveStateLabel={liveStateLabel}
              hindsightStatusLabel={hindsightStatusLabel}
              raglightStatusLabel={raglightStatusLabel}
              activeExplorerBank={activeExplorerBank}
              orbitMemoryCount={orbitMemoryCount}
              ragFoldersCount={ragFoldersCount}
              hasSideInset={hasSideInset}
              onOpenBankExplorer={openBankExplorer}
            />
          )}
        </div>

        {/* Top-Right Floating Controls */}
        <div className="pointer-events-auto flex flex-wrap items-center justify-end gap-1 lg:gap-1.5 shrink-0 max-w-full">
          <Button
            type="button"
            size="sm"
            variant={isExpanded ? "primary" : "secondary"}
            aria-pressed={isExpanded}
            aria-label={
              isExpanded
                ? t("hermes.station.collapsePyramid")
                : t("hermes.station.expandUniverse")
            }
            title={
              isExpanded
                ? t("hermes.station.collapsePyramid")
                : t("hermes.station.expandUniverse")
            }
            onClick={toggleExpandView}
            className={`h-7 ${hudBtnPadClass} text-[11px] rounded-full backdrop-blur-md`}
          >
            {isExpanded ? (
              <Minimize2 className="h-3 w-3" aria-hidden="true" />
            ) : (
              <Maximize2 className="h-3 w-3" aria-hidden="true" />
            )}
            <span className={hudLabelClass}>
              {isExpanded
                ? t("hermes.station.collapsePyramid")
                : t("hermes.station.expandUniverse")}
            </span>
          </Button>

          <Button
            type="button"
            size="sm"
            variant={enable4d ? "secondary" : "ghost"}
            aria-pressed={enable4d}
            aria-label={t("hermes.station.dimension4d")}
            title={t("hermes.station.dimension4d")}
            onClick={() => setEnable4d((v) => !v)}
            className={`h-7 ${hudBtnPadClass} text-[11px] rounded-full backdrop-blur-md ${
              enable4d
                ? "border-aura-accent/45 text-aura-accent bg-aura-surface/55"
                : "bg-aura-surface/40 border border-aura-border/35 text-aura-secondary"
            }`}
          >
            <Box className="h-3 w-3" aria-hidden="true" />
            <span className={hudLabelClass}>{t("hermes.station.dimension4d")}</span>
          </Button>

          <div className="inline-flex items-center rounded-full backdrop-blur-md bg-aura-surface/45 border border-aura-border/35 p-0.5">
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => handleZoomDelta(-0.22)}
              aria-label={t("hermes.station.zoomOut")}
              className="h-6 w-6 p-0 rounded-full text-aura-secondary hover:text-aura-primary"
            >
              <ZoomOut className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => handleZoomDelta(0.22)}
              aria-label={t("hermes.station.zoomIn")}
              className="h-6 w-6 p-0 rounded-full text-aura-secondary hover:text-aura-primary"
            >
              <ZoomIn className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          </div>

          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={handleResetView}
            aria-label={t("hermes.station.resetView")}
            title={t("hermes.station.resetView")}
            className={`h-7 ${hudBtnPadClass} text-[11px] rounded-full backdrop-blur-md bg-aura-surface/45 border border-aura-border/35 text-aura-secondary hover:text-aura-primary`}
          >
            <RotateCcw className="h-3 w-3" aria-hidden="true" />
            <span className="hidden 2xl:inline">{t("hermes.station.resetView")}</span>
          </Button>

          {onOpenSettings && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={onOpenSettings}
              aria-label={t("hermes.station.configureHint")}
              className="h-7 w-7 p-0 rounded-full backdrop-blur-md bg-aura-surface/45 border border-aura-border/35 text-aura-secondary hover:text-aura-primary"
            >
              <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
            </Button>
          )}
        </div>
      </div>
    </section>
  );
}
