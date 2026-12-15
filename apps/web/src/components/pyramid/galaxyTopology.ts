import type {
  HindsightGalaxyGlobe,
  HindsightGalaxyLink,
  HindsightRecallItem,
} from "../../lib/ipc";
import {
  APEX_Y,
  BANK_PALETTES,
  CYAN_RGB,
  EMERALD_RGB,
  MAX_ORBIT_MEMORIES,
  MAX_RAGLIGHT_NODES,
  crossVec3,
  hashString,
  lerpRgb,
  normalizeVec3,
  type BankPalette,
  type BankSourceBucket,
  type ClusterSector,
  type GraphEdge,
  type GraphNode,
  type GraphTopology,
  type Vec3,
} from "./pyramidMath";

export function getBankPalette(bank: string): BankPalette {
  const idx = hashString(bank || "default") % BANK_PALETTES.length;
  return BANK_PALETTES[idx];
}

/**
 * Canonical deduplication key for memory items shared across `combinedMemories`
 * and `BankExplorerDrawer` recall merges.
 */
export function getMemoryKey(
  item: Pick<HindsightRecallItem, "id" | "bank" | "content">
): string {
  const id = item.id?.trim();
  if (id) return `id:${id}`;
  const bank = (item.bank || "").trim();
  const content = (item.content || "").trim();
  return `content:${bank}::${hashString(content).toString(36)}::${content}`;
}

/**
 * Deterministic node ID for memory items without a backend UUID. Independent of
 * array index so list reordering never triggers false "creating" signals.
 */
export function getFallbackMemoryId(
  item: Pick<HindsightRecallItem, "id" | "bank" | "content">
): string {
  const id = item.id?.trim();
  if (id) return id;
  const bank = (item.bank || "").trim();
  const content = (item.content || "").trim();
  return `mem-${hashString(`${bank}::${content}`).toString(36)}`;
}

export function extractKeywords(content: string): Set<string> {
  const words = content.toLowerCase().match(/[a-z0-9\u00c0-\u024f]{4,}/g);
  return new Set(words ?? []);
}

export function classifyMemoryCategory(source?: string | null): BankSourceBucket {
  const s = (source ?? "").trim().toLowerCase();
  if (!s) return "other";
  if (s.includes("experience") || s.includes("episodic")) return "experience";
  if (s.includes("observation") || s.includes("mental") || s.includes("reflect")) {
    return "observation";
  }
  if (s.includes("world") || s.includes("hindsight") || s.includes("retain")) return "world";
  if (s.includes("file") || s.includes("rag") || s.includes("doc")) return "files";
  return "other";
}

export function formatRagFileName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

export function formatMemoryDate(iso?: string | null): string | null {
  if (!iso) return null;
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return null;
  return parsed.toLocaleDateString();
}

export function buildSectorBasis(dir: Vec3): { u: Vec3; v: Vec3; w: Vec3 } {
  const w = normalizeVec3(dir);
  const upRef: Vec3 = Math.abs(w.y) > 0.9 ? { x: 1, y: 0, z: 0 } : { x: 0, y: 1, z: 0 };
  const u = normalizeVec3(crossVec3(upRef, w));
  const v = normalizeVec3(crossVec3(w, u));
  return { u, v, w };
}

export function buildGraphTopology(
  memories: HindsightRecallItem[],
  banks: string[],
  ragFolders: string[],
  ragEnabled: boolean,
  ragRunning: boolean,
  globeMetaMap?: Map<string, HindsightGalaxyGlobe>,
  snapshotLinks?: HindsightGalaxyLink[]
): GraphTopology {
  const nodes: GraphNode[] = [];
  const edges: GraphEdge[] = [];
  const clusters: ClusterSector[] = [];

  const apexNode: GraphNode = {
    kind: "apex",
    id: "apex-core",
    orbitPos: { x: 0, y: APEX_Y, z: 0 },
    graphPos: { x: 0, y: 0.1, z: 0 },
    rgb: CYAN_RGB,
    radiusBase: 7.4,
    showInCollapsed: false,
  };
  nodes.push(apexNode);

  const realMemories = memories.slice(0, MAX_ORBIT_MEMORIES);
  const indexedFolders = ragFolders.slice(0, MAX_RAGLIGHT_NODES);
  const hasRagHub = indexedFolders.length > 0 || ragEnabled || ragRunning;

  const bankSet = new Set<string>(banks.filter(Boolean));
  realMemories.forEach((m) => {
    if (m.bank) bankSet.add(m.bank);
  });
  if (bankSet.size === 0 && realMemories.length > 0) {
    bankSet.add("default");
  }
  const bankNames = Array.from(bankSet).slice(0, MAX_ORBIT_MEMORIES);

  const bankMemCounts = new Map<string, number>();
  realMemories.forEach((m) => {
    const b = m.bank || bankNames[0] || "default";
    bankMemCounts.set(b, (bankMemCounts.get(b) ?? 0) + 1);
  });

  const totalHubs = Math.max(1, bankNames.length + (hasRagHub ? 1 : 0));
  const bankHubPosMap = new Map<string, Vec3>();
  const bankHubIds: string[] = [];

  const sectorPosition = (sectorIdx: number): Vec3 => {
    const theta = (sectorIdx / totalHubs) * Math.PI * 2 + 0.42;
    const tiltY = totalHubs === 1 ? 0.18 : 0.36 * Math.sin(theta * 2 + 0.45);
    const r = totalHubs === 1 ? 1.18 : 1.28;
    return {
      x: Math.cos(theta) * r,
      y: tiltY,
      z: Math.sin(theta) * r,
    };
  };

  bankNames.forEach((bank, idx) => {
    const hubId = `bank-${bank}`;
    const palette = getBankPalette(bank);
    const graphPos = sectorPosition(idx);
    bankHubPosMap.set(bank, graphPos);
    bankHubIds.push(hubId);

    nodes.push({
      kind: "bank",
      id: hubId,
      bank,
      memoryCount: bankMemCounts.get(bank) ?? 0,
      orbitRingIndex: 0,
      orbitPhase: (idx / Math.max(1, bankNames.length)) * Math.PI * 2 + 0.35,
      bobOffset: idx * 0.75,
      graphPos,
      rgb: palette.rgb,
      pillClass: palette.pillClass,
      radiusBase: 6.6,
      showInCollapsed: realMemories.length === 0,
    });

    edges.push({
      key: `${apexNode.id}->${hubId}`,
      fromId: apexNode.id,
      toId: hubId,
      kind: "apex-hub",
      rgb: palette.rgb,
    });

    const basis = buildSectorBasis(graphPos);
    const count = bankMemCounts.get(bank) ?? 0;
    const layers = Math.max(1, Math.ceil(count / 5));
    clusters.push({
      hubId,
      label: bank,
      centerPos: {
        x: graphPos.x + basis.w.x * 0.54,
        y: graphPos.y + basis.w.y * 0.54,
        z: graphPos.z + basis.w.z * 0.54,
      },
      normalDir: basis.w,
      uAxis: basis.u,
      vAxis: basis.v,
      radius: count === 0 ? 0.34 : 0.5 + (layers - 1) * 0.24,
      rgb: palette.rgb,
    });
  });

  let ragHubId: string | null = null;
  const ragLeafNodes: Array<{ id: string; kw: Set<string> }> = [];
  if (hasRagHub) {
    ragHubId = "raglight-hub";
    const ragHubPos = sectorPosition(bankNames.length);
    const basis = buildSectorBasis(ragHubPos);
    nodes.push({
      kind: "raglight-hub",
      id: ragHubId,
      folderCount: indexedFolders.length,
      orbitPhase: 0.75,
      bobOffset: 0.25,
      graphPos: ragHubPos,
      rgb: EMERALD_RGB,
      radiusBase: 6.8,
      showInCollapsed: false,
    });

    edges.push({
      key: `${apexNode.id}->${ragHubId}`,
      fromId: apexNode.id,
      toId: ragHubId,
      kind: "apex-hub",
      rgb: EMERALD_RGB,
    });

    bankHubIds.forEach((bHubId) => {
      edges.push({
        key: `${ragHubId}->${bHubId}`,
        fromId: ragHubId!,
        toId: bHubId,
        kind: "hub-hub",
        rgb: EMERALD_RGB,
      });
    });

    const ragLayers = Math.max(1, Math.ceil(Math.max(1, indexedFolders.length) / 5));
    clusters.push({
      hubId: ragHubId,
      label: "RAG",
      centerPos: {
        x: ragHubPos.x + basis.w.x * 0.54,
        y: ragHubPos.y + basis.w.y * 0.54,
        z: ragHubPos.z + basis.w.z * 0.54,
      },
      normalDir: basis.w,
      uAxis: basis.u,
      vAxis: basis.v,
      radius: indexedFolders.length === 0 ? 0.36 : 0.5 + (ragLayers - 1) * 0.24,
      rgb: EMERALD_RGB,
    });

    if (indexedFolders.length > 0) {
      indexedFolders.forEach((folder, idx) => {
        const nodeId = `rag-folder-${idx}-${folder}`;
        const ringLayer = Math.floor(idx / 5);
        const slotInLayer = idx % 5;
        const countInLayer = Math.min(5, indexedFolders.length - ringLayer * 5);
        const ang = (slotInLayer / Math.max(1, countInLayer)) * Math.PI * 2 + ringLayer * 0.55;
        const spread = indexedFolders.length === 1 ? 0 : 0.4 + ringLayer * 0.24;
        const fwd = 0.5 + ringLayer * 0.22;

        const graphPos: Vec3 = {
          x:
            ragHubPos.x +
            basis.w.x * fwd +
            basis.u.x * Math.cos(ang) * spread +
            basis.v.x * Math.sin(ang) * spread,
          y:
            ragHubPos.y +
            basis.w.y * fwd +
            basis.u.y * Math.cos(ang) * spread +
            basis.v.y * Math.sin(ang) * spread,
          z:
            ragHubPos.z +
            basis.w.z * fwd +
            basis.u.z * Math.cos(ang) * spread +
            basis.v.z * Math.sin(ang) * spread,
        };

        nodes.push({
          kind: "raglight",
          id: nodeId,
          folder,
          isFallback: false,
          orbitPhase: (idx / indexedFolders.length) * Math.PI * 2 + 0.55,
          spinOffset: idx * 1.35,
          bobOffset: idx * 1.1,
          graphPos,
          rgb: EMERALD_RGB,
          radiusBase: 5.8,
          showInCollapsed: true,
        });
        ragLeafNodes.push({
          id: nodeId,
          kw: extractKeywords(folder.replace(/[\\/._-]+/g, " ")),
        });

        edges.push({
          key: `${ragHubId}->${nodeId}`,
          fromId: ragHubId!,
          toId: nodeId,
          kind: "hub-leaf",
          rgb: EMERALD_RGB,
        });
      });
    } else {
      const anchorId = "rag-anchor-0";
      nodes.push({
        kind: "raglight",
        id: anchorId,
        folder: "",
        isFallback: true,
        orbitPhase: 0.65,
        spinOffset: 0.4,
        bobOffset: 0,
        graphPos: {
          x: ragHubPos.x + basis.w.x * 0.54,
          y: ragHubPos.y + basis.w.y * 0.54,
          z: ragHubPos.z + basis.w.z * 0.54,
        },
        rgb: EMERALD_RGB,
        radiusBase: 4.8,
        showInCollapsed: true,
      });
      ragLeafNodes.push({ id: anchorId, kw: new Set<string>() });
      edges.push({
        key: `${ragHubId}->${anchorId}`,
        fromId: ragHubId,
        toId: anchorId,
        kind: "hub-leaf",
        rgb: EMERALD_RGB,
      });
    }
  }

  if (realMemories.length > 0) {
    const ringCount = realMemories.length <= 6 ? 1 : realMemories.length <= 14 ? 2 : 3;
    const perRingCounts = new Array<number>(ringCount).fill(0);
    realMemories.forEach((_, i) => {
      perRingCounts[i % ringCount] += 1;
    });
    const perRingCursor = new Array<number>(ringCount).fill(0);

    const byBank = new Map<string, number[]>();
    realMemories.forEach((m, idx) => {
      const b = m.bank || bankNames[0] || "default";
      const arr = byBank.get(b) ?? [];
      arr.push(idx);
      byBank.set(b, arr);
    });

    const memoryNodes: Array<Extract<GraphNode, { kind: "memory" }> & { kw: Set<string> }> = [];

    realMemories.forEach((m, idx) => {
      const bank = m.bank || bankNames[0] || "default";
      const bankHubId = `bank-${bank}`;
      const palette = getBankPalette(bank);
      const ringIndex = idx % ringCount;
      const slot = perRingCursor[ringIndex];
      perRingCursor[ringIndex] += 1;
      const totalInRing = Math.max(1, perRingCounts[ringIndex]);

      const bankIndices = byBank.get(bank) ?? [idx];
      const localSlot = bankIndices.indexOf(idx);
      const hubPos = bankHubPosMap.get(bank) ?? sectorPosition(0);
      const basis = buildSectorBasis(hubPos);

      const ringLayer = Math.floor(localSlot / 5);
      const slotInLayer = localSlot % 5;
      const countInLayer = Math.min(5, bankIndices.length - ringLayer * 5);
      const ang = (slotInLayer / Math.max(1, countInLayer)) * Math.PI * 2 + ringLayer * 0.58;
      const spread = bankIndices.length === 1 ? 0 : 0.4 + ringLayer * 0.24;
      const fwd = 0.5 + ringLayer * 0.22;

      const graphPos: Vec3 = {
        x:
          hubPos.x +
          basis.w.x * fwd +
          basis.u.x * Math.cos(ang) * spread +
          basis.v.x * Math.sin(ang) * spread,
        y:
          hubPos.y +
          basis.w.y * fwd +
          basis.u.y * Math.cos(ang) * spread +
          basis.v.y * Math.sin(ang) * spread,
        z:
          hubPos.z +
          basis.w.z * fwd +
          basis.u.z * Math.cos(ang) * spread +
          basis.v.z * Math.sin(ang) * spread,
      };

      const meta = m.id ? globeMetaMap?.get(m.id) : undefined;
      const factType = meta?.factType ?? null;
      const baseRgb =
        factType === "observation"
          ? lerpRgb(palette.rgb, EMERALD_RGB, 0.35)
          : factType === "experience"
            ? lerpRgb(palette.rgb, [192, 132, 252], 0.35)
            : palette.rgb;

      const deterministicId = getFallbackMemoryId(m);

      const node: Extract<GraphNode, { kind: "memory" }> = {
        kind: "memory",
        id: deterministicId,
        bank,
        bankHubId,
        title: meta?.title,
        content: meta?.content || m.content,
        source: m.source,
        createdAt: meta?.date ?? m.createdAt ?? null,
        factType,
        context: meta?.context ?? null,
        documentId: meta?.documentId ?? null,
        entities: meta?.entities ?? [],
        tags: meta?.tags ?? [],
        degree: 0,
        isFallback: false,
        orbitRingIndex: ringIndex,
        orbitPhase: (slot / totalInRing) * Math.PI * 2 + ringIndex * 1.15,
        bobOffset: idx * 0.85,
        graphPos,
        rgb: baseRgb,
        pillClass: palette.pillClass,
        radiusBase: Math.min(
          7.6,
          5.0 + (meta?.entities.length ? Math.min(2.2, meta.entities.length * 0.38) : 0)
        ),
        showInCollapsed: true,
      };

      nodes.push(node);
      memoryNodes.push({ ...node, kw: extractKeywords(node.content || "") });

      edges.push({
        key: `${bankHubId}->${node.id}`,
        fromId: bankHubId,
        toId: node.id,
        kind: "hub-leaf",
        rgb: baseRgb,
      });
    });

    const memNodeMap = new Map(memoryNodes.map((n) => [n.id, n]));
    const addedCrossKeys = new Set<string>();
    const perNodeCross = new Map<string, number>();

    if (snapshotLinks && snapshotLinks.length > 0) {
      for (const gl of snapshotLinks) {
        const a = memNodeMap.get(gl.source);
        const b = memNodeMap.get(gl.target);
        if (!a || !b || a.id === b.id) continue;
        const pairKey = a.id < b.id ? `${a.id}<->${b.id}` : `${b.id}<->${a.id}`;
        if (addedCrossKeys.has(pairKey)) continue;
        addedCrossKeys.add(pairKey);
        edges.push({
          key: `cross:${pairKey}`,
          fromId: a.id,
          toId: b.id,
          kind: "cross-link",
          rgb: lerpRgb(a.rgb, b.rgb, 0.5),
        });
        perNodeCross.set(a.id, (perNodeCross.get(a.id) ?? 0) + 1);
        perNodeCross.set(b.id, (perNodeCross.get(b.id) ?? 0) + 1);
      }
    }

    let crossCount = addedCrossKeys.size;
    for (let i = 0; i < memoryNodes.length && crossCount < 42; i += 1) {
      const a = memoryNodes[i];
      if ((perNodeCross.get(a.id) ?? 0) >= 2) continue;
      for (let j = i + 1; j < memoryNodes.length && crossCount < 42; j += 1) {
        const b = memoryNodes[j];
        if ((perNodeCross.get(b.id) ?? 0) >= 2) continue;
        const pairKey = a.id < b.id ? `${a.id}<->${b.id}` : `${b.id}<->${a.id}`;
        if (addedCrossKeys.has(pairKey)) continue;
        const sameSource = Boolean(a.source && b.source && a.source === b.source);
        let sharedKw = false;
        if (!sameSource && a.kw.size > 0 && b.kw.size > 0) {
          for (const w of a.kw) {
            if (b.kw.has(w)) {
              sharedKw = true;
              break;
            }
          }
        }
        if (sameSource || sharedKw) {
          addedCrossKeys.add(pairKey);
          edges.push({
            key: `cross:${pairKey}`,
            fromId: a.id,
            toId: b.id,
            kind: "cross-link",
            rgb: lerpRgb(a.rgb, b.rgb, 0.5),
          });
          perNodeCross.set(a.id, (perNodeCross.get(a.id) ?? 0) + 1);
          perNodeCross.set(b.id, (perNodeCross.get(b.id) ?? 0) + 1);
          crossCount += 1;
        }
      }
    }

    const bridgedMemoryIds = new Set<string>();
    if (ragLeafNodes.length > 0) {
      for (let rIdx = 0; rIdx < ragLeafNodes.length; rIdx += 1) {
        const rNode = ragLeafNodes[rIdx];
        const scored = memoryNodes.map((mNode, mIdx) => {
          let score = 0;
          for (const tok of rNode.kw) {
            if (mNode.kw.has(tok)) score += 2;
            if ((mNode.source || "").toLowerCase().includes(tok)) score += 2;
          }
          return { mNode, score, tie: (mIdx + rIdx) % memoryNodes.length };
        });
        scored.sort((a, b) => (b.score !== a.score ? b.score - a.score : a.tie - b.tie));

        const linksPerRag = Math.min(2, scored.length);
        for (let k = 0; k < linksPerRag; k += 1) {
          const targetMem = scored[k].mNode;
          bridgedMemoryIds.add(targetMem.id);
          edges.push({
            key: `bridge:${targetMem.id}<->${rNode.id}`,
            fromId: targetMem.id,
            toId: rNode.id,
            kind: "rag-bridge",
            rgb: lerpRgb(targetMem.rgb, EMERALD_RGB, 0.5),
          });
        }
      }
    }

    for (let i = 0; i < memoryNodes.length; i += 1) {
      const mNode = memoryNodes[i];
      const hasExtra = (perNodeCross.get(mNode.id) ?? 0) > 0 || bridgedMemoryIds.has(mNode.id);
      if (hasExtra) continue;

      if (ragLeafNodes.length > 0) {
        const rNode = ragLeafNodes[i % ragLeafNodes.length];
        edges.push({
          key: `bridge:${mNode.id}<->${rNode.id}`,
          fromId: mNode.id,
          toId: rNode.id,
          kind: "rag-bridge",
          rgb: lerpRgb(mNode.rgb, EMERALD_RGB, 0.5),
        });
      } else if (ragHubId) {
        edges.push({
          key: `bridge:${mNode.id}<->${ragHubId}`,
          fromId: mNode.id,
          toId: ragHubId,
          kind: "rag-bridge",
          rgb: lerpRgb(mNode.rgb, EMERALD_RGB, 0.5),
        });
      } else if (memoryNodes.length > 1) {
        const peer = memoryNodes[(i + 1) % memoryNodes.length];
        edges.push({
          key: `cross:${mNode.id}<->${peer.id}`,
          fromId: mNode.id,
          toId: peer.id,
          kind: "cross-link",
          rgb: lerpRgb(mNode.rgb, peer.rgb, 0.5),
        });
      }
    }
  }

  const nodeMap = new Map<string, GraphNode>();
  nodes.forEach((n) => nodeMap.set(n.id, n));

  const adjacency = new Map<string, GraphEdge[]>();
  edges.forEach((e) => {
    const a = adjacency.get(e.fromId) ?? [];
    a.push(e);
    adjacency.set(e.fromId, a);
    const b = adjacency.get(e.toId) ?? [];
    b.push(e);
    adjacency.set(e.toId, b);
  });

  return { nodes, edges, clusters, nodeMap, adjacency };
}
