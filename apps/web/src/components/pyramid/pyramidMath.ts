import type {
  HindsightGalaxyGlobe,
  HindsightGalaxyLink,
  HindsightRecallItem,
} from "../../lib/ipc";

export interface ActiveModelNodeDescriptor {
  provider: string;
  model: string;
}

export type Rgb = readonly [number, number, number];

export interface Vec3 {
  x: number;
  y: number;
  z: number;
}

export interface Vec4 {
  x: number;
  y: number;
  z: number;
  w: number;
}

export interface ProjectedPoint {
  sx: number;
  sy: number;
  depth: number;
  scale: number;
  view: Vec3;
}

export interface RingSpec {
  radius: number;
  tiltX: number;
  tiltZ: number;
  speed: number;
}

export interface BankPalette {
  rgb: Rgb;
  hex: string;
  pillClass: string;
}

export type EdgeKind = "apex-hub" | "hub-leaf" | "hub-hub" | "cross-link" | "rag-bridge";
export type MemorySignalMode = "creating" | "using";
export type BankSourceBucket = "experience" | "observation" | "world" | "files" | "other";

export type GraphNode =
  | {
      kind: "apex";
      id: string;
      orbitPos: Vec3;
      graphPos: Vec3;
      rgb: Rgb;
      radiusBase: number;
      showInCollapsed: boolean;
    }
  | {
      kind: "bank";
      id: string;
      bank: string;
      memoryCount: number;
      orbitRingIndex: number;
      orbitPhase: number;
      bobOffset: number;
      graphPos: Vec3;
      rgb: Rgb;
      pillClass: string;
      radiusBase: number;
      showInCollapsed: boolean;
    }
  | {
      kind: "memory";
      id: string;
      bank: string;
      bankHubId: string;
      title?: string;
      content: string;
      source?: string | null;
      createdAt?: string | null;
      factType?: string | null;
      context?: string | null;
      documentId?: string | null;
      entities?: string[];
      tags?: string[];
      degree?: number;
      isFallback: boolean;
      orbitRingIndex: number;
      orbitPhase: number;
      bobOffset: number;
      graphPos: Vec3;
      rgb: Rgb;
      pillClass: string;
      radiusBase: number;
      showInCollapsed: boolean;
    }
  | {
      kind: "raglight-hub";
      id: string;
      folderCount: number;
      orbitPhase: number;
      bobOffset: number;
      graphPos: Vec3;
      rgb: Rgb;
      radiusBase: number;
      showInCollapsed: boolean;
    }
  | {
      kind: "raglight";
      id: string;
      folder: string;
      isFallback: boolean;
      orbitPhase: number;
      spinOffset: number;
      bobOffset: number;
      graphPos: Vec3;
      rgb: Rgb;
      radiusBase: number;
      showInCollapsed: boolean;
    };

export interface ExplosionEffect {
  active: boolean;
  progress: number;
  sparks: Array<{ dir: Vec3; speed: number; size: number }>;
}

export interface GraphEdge {
  key: string;
  fromId: string;
  toId: string;
  kind: EdgeKind;
  rgb: Rgb;
}

export interface ClusterSector {
  hubId: string;
  label: string;
  centerPos: Vec3;
  normalDir: Vec3;
  uAxis: Vec3;
  vAxis: Vec3;
  radius: number;
  rgb: Rgb;
}

export interface GraphTopology {
  nodes: GraphNode[];
  edges: GraphEdge[];
  clusters: ClusterSector[];
  nodeMap: Map<string, GraphNode>;
  adjacency: Map<string, GraphEdge[]>;
}

export interface PreparedNode {
  node: GraphNode;
  world: Vec3;
  proj: ProjectedPoint;
  radiusPx: number;
  alphaScale: number;
}

export interface ProjectedHit {
  id: string;
  sx: number;
  sy: number;
  radius: number;
  depth: number;
}

export interface EnergyPulse {
  edgeKey: string;
  fromId: string;
  toId: string;
  progress: number;
  speed: number;
  rgb: Rgb;
  hop: number;
}

export interface Shockwave {
  nodeId: string;
  progress: number;
  rgb: Rgb;
}

export interface SceneSnapshot {
  aiOnline: boolean;
  hindsightOnline: boolean;
  ragRunning: boolean;
  ragReady: boolean;
  speaking: boolean;
  thinking: boolean;
  listening: boolean;
  processing: boolean;
  toolActive: boolean;
  hasError: boolean;
  activeModels: ActiveModelNodeDescriptor[];
  expanded: boolean;
  enable4d: boolean;
  activePulseTick: number;
  activeNodeId: string | null;
  topology: GraphTopology;
  hudInsetLeftPx: number;
  hudInsetRightPx: number;
}

export interface PreparedPyramidAuraShell {
  verts: Array<{ view: Vec3; proj: ProjectedPoint | null }>;
}

export const DEFAULT_YAW = 0.58;
export const DEFAULT_PITCH = 0.36;
export const MIN_PITCH = -1.15;
export const MAX_PITCH = 1.2;
export const DEFAULT_ZOOM = 1.0;
export const MIN_ZOOM = 0.65;
export const MAX_ZOOM = 2.4;
export const CAM_DIST = 5.85;
export const BASE_HALF = 0.72;
export const BASE_Y = -0.54;
export const APEX_Y = 0.86;
export const PYRAMID_RADIUS = BASE_HALF * Math.SQRT2;
export const MAX_ORBIT_MEMORIES = 48;
export const MAX_RAGLIGHT_NODES = 16;
export const MAX_ACTIVE_PULSES = 68;
export const MAX_ACTIVE_SHOCKWAVES = 24;

export const RAGLIGHT_RING: RingSpec = {
  radius: Math.max(1.58, PYRAMID_RADIUS * 1.55),
  tiltX: -0.22,
  tiltZ: 0.28,
  speed: -0.18,
};

export const HINDSIGHT_RINGS: readonly RingSpec[] = [
  { radius: Math.max(1.88, PYRAMID_RADIUS * 1.84), tiltX: 0.24, tiltZ: -0.18, speed: 0.14 },
  { radius: Math.max(2.12, PYRAMID_RADIUS * 2.08), tiltX: -0.18, tiltZ: -0.28, speed: 0.1 },
  { radius: Math.max(2.34, PYRAMID_RADIUS * 2.28), tiltX: 0.14, tiltZ: 0.24, speed: -0.08 },
];

export const PENTACHORON_VERTICES: readonly Vec4[] = [
  { x: 0, y: 0.5, z: 0, w: 0.24 },
  { x: 0, y: -0.28, z: 0.38, w: -0.18 },
  { x: -0.34, y: -0.28, z: -0.2, w: -0.18 },
  { x: 0.34, y: -0.28, z: -0.2, w: -0.18 },
  { x: 0, y: 0.04, z: 0, w: -0.46 },
];

export const PENTACHORON_EDGES: readonly [number, number][] = [
  [0, 1],
  [0, 2],
  [0, 3],
  [0, 4],
  [1, 2],
  [1, 3],
  [1, 4],
  [2, 3],
  [2, 4],
  [3, 4],
];

export const OCTAHEDRON_FACES: readonly [number, number, number][] = [
  [0, 2, 4],
  [0, 4, 3],
  [0, 3, 5],
  [0, 5, 2],
  [1, 4, 2],
  [1, 3, 4],
  [1, 5, 3],
  [1, 2, 5],
];

export const PENTACHORON_FACES: readonly [number, number, number][] = [
  [0, 1, 2],
  [0, 2, 3],
  [0, 3, 1],
  [0, 1, 4],
  [0, 2, 4],
  [0, 3, 4],
  [1, 2, 4],
  [2, 3, 4],
  [3, 1, 4],
  [1, 2, 3],
];

export const CYAN_RGB: Rgb = [0, 232, 255];
export const INDIGO_RGB: Rgb = [14, 185, 255];
export const EMERALD_RGB: Rgb = [64, 244, 255];
export const EMERALD_CORE_RGB: Rgb = [0, 196, 235];
export const ICE_RGB: Rgb = [212, 250, 255];
export const GOLD_BEACON_RGB: Rgb = [255, 196, 86];
export const ERROR_CORE_RGB: Rgb = [244, 63, 94];

export const BANK_PALETTES: readonly BankPalette[] = [
  {
    rgb: [0, 232, 255],
    hex: "#00e8ff",
    pillClass: "border-cyan-400/45 bg-cyan-500/15 text-cyan-200",
  },
  {
    rgb: [28, 214, 255],
    hex: "#1cd6ff",
    pillClass: "border-cyan-400/45 bg-cyan-500/15 text-cyan-200",
  },
  {
    rgb: [0, 194, 255],
    hex: "#00c2ff",
    pillClass: "border-sky-400/45 bg-sky-500/15 text-sky-200",
  },
  {
    rgb: [88, 242, 255],
    hex: "#58f2ff",
    pillClass: "border-cyan-300/45 bg-cyan-400/15 text-cyan-100",
  },
  {
    rgb: [14, 165, 233],
    hex: "#0ea5e9",
    pillClass: "border-sky-400/45 bg-sky-500/15 text-sky-200",
  },
  {
    rgb: [56, 226, 255],
    hex: "#38e2ff",
    pillClass: "border-cyan-400/45 bg-cyan-500/15 text-cyan-200",
  },
];

export const STAR_FIELD = Array.from({ length: 30 }, (_, i) => {
  const s1 = Math.sin(i * 12.9898 + 4.14) * 43758.5453;
  const s2 = Math.sin(i * 78.233 + 1.73) * 29432.1234;
  const s3 = Math.sin(i * 39.112 + 9.21) * 18432.7891;
  return {
    nx: s1 - Math.floor(s1),
    ny: s2 - Math.floor(s2),
    size: 0.6 + (s3 - Math.floor(s3)) * 1.3,
    phase: i * 0.71,
  };
});

export function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, v));
}

export function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

export function lerpVec3(a: Vec3, b: Vec3, t: number): Vec3 {
  return {
    x: lerp(a.x, b.x, t),
    y: lerp(a.y, b.y, t),
    z: lerp(a.z, b.z, t),
  };
}

export function smoothstep(t: number): number {
  const u = clamp(t, 0, 1);
  return u * u * (3 - 2 * u);
}

export function lerpRgb(a: Rgb, b: Rgb, t: number): Rgb {
  return [
    Math.round(lerp(a[0], b[0], t)),
    Math.round(lerp(a[1], b[1], t)),
    Math.round(lerp(a[2], b[2], t)),
  ];
}

export function rgba(rgb: Rgb, alpha: number): string {
  return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${clamp(alpha, 0, 1).toFixed(3)})`;
}

export function hashString(input: string): number {
  let h = 2166136261;
  for (let i = 0; i < input.length; i += 1) {
    h ^= input.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

export function normalizeVec3(v: Vec3): Vec3 {
  const len = Math.hypot(v.x, v.y, v.z) || 1;
  return { x: v.x / len, y: v.y / len, z: v.z / len };
}

export function crossVec3(a: Vec3, b: Vec3): Vec3 {
  return {
    x: a.y * b.z - a.z * b.y,
    y: a.z * b.x - a.x * b.z,
    z: a.x * b.y - a.y * b.x,
  };
}

export function rotateView(v: Vec3, yaw: number, pitch: number): Vec3 {
  const cosY = Math.cos(yaw);
  const sinY = Math.sin(yaw);
  const x1 = v.x * cosY + v.z * sinY;
  const z1 = -v.x * sinY + v.z * cosY;

  const cosP = Math.cos(pitch);
  const sinP = Math.sin(pitch);
  const y2 = v.y * cosP - z1 * sinP;
  const z2 = v.y * sinP + z1 * cosP;

  return { x: x1, y: y2, z: z2 };
}

export function projectView(
  view: Vec3,
  cx: number,
  cy: number,
  focal: number
): ProjectedPoint | null {
  const depth = CAM_DIST - view.z;
  if (depth <= 0.4) return null;
  const scale = focal / depth;
  return {
    sx: cx + view.x * scale,
    sy: cy - view.y * scale,
    depth,
    scale,
    view,
  };
}

export function project4Dto3D(v: Vec4, wAngle: number): { pos: Vec3; w: number } {
  const cosA = Math.cos(wAngle);
  const sinA = Math.sin(wAngle);
  const x1 = v.x * cosA - v.w * sinA;
  const w1 = v.x * sinA + v.w * cosA;

  const cosB = Math.cos(wAngle * 0.67);
  const sinB = Math.sin(wAngle * 0.67);
  const y2 = v.y * cosB - w1 * sinB;
  const w2 = v.y * sinB + w1 * cosB;

  const cosC = Math.cos(wAngle * 0.43);
  const sinC = Math.sin(wAngle * 0.43);
  const z3 = v.z * cosC - w2 * sinC;
  const w3 = v.z * sinC + w2 * cosC;

  const d4 = 2.05;
  const invW = 1 / Math.max(0.55, d4 - w3);
  const scale4 = d4 * invW * 0.74;

  return {
    pos: {
      x: x1 * scale4,
      y: y2 * scale4 + 0.04,
      z: z3 * scale4,
    },
    w: w3,
  };
}

export function ringPointToWorld(ring: RingSpec, theta: number, yOffset = 0): Vec3 {
  const lx = ring.radius * Math.cos(theta);
  const lz = ring.radius * Math.sin(theta);
  const ly = yOffset;

  const cx = Math.cos(ring.tiltX);
  const sx = Math.sin(ring.tiltX);
  const y1 = ly * cx - lz * sx;
  const z1 = ly * sx + lz * cx;

  const cz = Math.cos(ring.tiltZ);
  const sz = Math.sin(ring.tiltZ);
  const x2 = lx * cz - y1 * sz;
  const y2 = lx * sz + y1 * cz;

  return { x: x2, y: y2, z: z1 };
}

export function bloomPetalVertex(
  local: Vec3,
  apex: Vec3,
  normalDir: Vec3,
  expandSmooth: number,
  speakBloom: number
): Vec3 {
  const slideOut = expandSmooth * 0.44 + speakBloom;
  const hingeScale = 1 + expandSmooth * 0.1 + speakBloom * 0.35;
  const shifted: Vec3 = {
    x: lerp(local.x, apex.x, expandSmooth * 0.06),
    y: local.y - expandSmooth * 0.14 + speakBloom * 0.1,
    z: lerp(local.z, apex.z, expandSmooth * 0.06),
  };
  return {
    x: shifted.x * hingeScale + normalDir.x * slideOut,
    y: shifted.y * hingeScale + normalDir.y * slideOut,
    z: shifted.z * hingeScale + normalDir.z * slideOut,
  };
}

/** Shared per-frame harmonic curve used by pyramid dilation and voice bloom. */
export function computeVoiceHarmonic(t: number): number {
  return (
    0.5 +
    0.5 *
      (0.55 * Math.sin(t * 8.5) +
        0.3 * Math.sin(t * 14.3) +
        0.15 * Math.sin(t * 21.7))
  );
}

/** Shared per-frame pyramid dilation factor computed once in `drawScene`. */
export function computePyramidDilation(
  t: number,
  speakLevel: number,
  thinkLevel: number,
  listenLevel: number,
  voiceHarmonic: number,
  voiceAmp = 0
): number {
  return (
    1 +
    speakLevel * (0.22 + 0.14 * voiceHarmonic + 0.14 * voiceAmp) +
    thinkLevel * (0.05 + 0.04 * Math.sin(t * 3.2)) +
    listenLevel * 0.07
  );
}

export type HindsightMemoryRef = {
  globeMetaMap?: Map<string, HindsightGalaxyGlobe>;
  snapshotLinks?: HindsightGalaxyLink[];
  memories: HindsightRecallItem[];
};
