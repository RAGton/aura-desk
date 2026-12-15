import {
  APEX_Y,
  BASE_HALF,
  BASE_Y,
  CAM_DIST,
  CYAN_RGB,
  EMERALD_CORE_RGB,
  EMERALD_RGB,
  ERROR_CORE_RGB,
  GOLD_BEACON_RGB,
  HINDSIGHT_RINGS,
  ICE_RGB,
  INDIGO_RGB,
  OCTAHEDRON_FACES,
  PENTACHORON_EDGES,
  PENTACHORON_FACES,
  PENTACHORON_VERTICES,
  RAGLIGHT_RING,
  STAR_FIELD,
  bloomPetalVertex,
  clamp,
  lerp,
  lerpRgb,
  lerpVec3,
  normalizeVec3,
  project4Dto3D,
  projectView,
  rgba,
  ringPointToWorld,
  rotateView,
  smoothstep,
  type ActiveModelNodeDescriptor,
  type ClusterSector,
  type EdgeKind,
  type EnergyPulse,
  type ExplosionEffect,
  type GraphEdge,
  type MemorySignalMode,
  type PreparedNode,
  type PreparedPyramidAuraShell,
  type ProjectedPoint,
  type Rgb,
  type RingSpec,
  type SceneSnapshot,
  type Shockwave,
  type Vec3,
} from "./pyramidMath";

export interface PlacedLabelBox {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface InactiveEdgeBatch {
  kind: EdgeKind;
  rgb: Rgb;
  edges: GraphEdge[];
}

export interface PyramidRenderScratch {
  preparedMap: Map<string, PreparedNode>;
  backNodes: PreparedNode[];
  frontNodes: PreparedNode[];
  activeSignals: Map<string, MemorySignalMode>;
  energizedEdges: Map<string, number>;
  placedBoxes: PlacedLabelBox[];
  inactiveEdgeBatches: Map<string, InactiveEdgeBatch>;
  activeEdges: GraphEdge[];
  labelWidthCache: Map<string, number>;
}

export function createRenderScratch(): PyramidRenderScratch {
  return {
    preparedMap: new Map(),
    backNodes: [],
    frontNodes: [],
    activeSignals: new Map(),
    energizedEdges: new Map(),
    placedBoxes: [],
    inactiveEdgeBatches: new Map(),
    activeEdges: [],
    labelWidthCache: new Map(),
  };
}

type GlowStyle = "node" | "pulse" | "beacon";

const GLOW_SPRITE_SIZE = 64;
const MAX_GLOW_SPRITES = 48;
const glowSpriteCache = new Map<string, HTMLCanvasElement>();

function getGlowSprite(rgb: Rgb, style: GlowStyle): HTMLCanvasElement | null {
  if (typeof document === "undefined") return null;
  const key = `${rgb[0]},${rgb[1]},${rgb[2]}:${style}`;
  const existing = glowSpriteCache.get(key);
  if (existing) return existing;

  const canvas = document.createElement("canvas");
  canvas.width = GLOW_SPRITE_SIZE;
  canvas.height = GLOW_SPRITE_SIZE;
  const gctx = canvas.getContext("2d");
  if (!gctx || typeof gctx.createRadialGradient !== "function") {
    return null;
  }

  const half = GLOW_SPRITE_SIZE * 0.5;
  const grad = gctx.createRadialGradient(half, half, 0.5, half, half, half);
  if (style === "pulse") {
    grad.addColorStop(0, "rgba(255, 255, 255, 0.95)");
    grad.addColorStop(0.35, rgba(rgb, 0.85));
    grad.addColorStop(1, rgba(rgb, 0));
  } else if (style === "beacon") {
    grad.addColorStop(0, rgba(ICE_RGB, 0.9));
    grad.addColorStop(0.38, rgba(rgb, 0.6));
    grad.addColorStop(1, rgba(rgb, 0));
  } else {
    grad.addColorStop(0, rgba(rgb, 0.92));
    grad.addColorStop(0.5, rgba(CYAN_RGB, 0.36));
    grad.addColorStop(1, rgba(rgb, 0));
  }
  gctx.fillStyle = grad;
  gctx.fillRect(0, 0, GLOW_SPRITE_SIZE, GLOW_SPRITE_SIZE);

  if (glowSpriteCache.size >= MAX_GLOW_SPRITES) {
    const oldest = glowSpriteCache.keys().next().value;
    if (oldest !== undefined) glowSpriteCache.delete(oldest);
  }
  glowSpriteCache.set(key, canvas);
  return canvas;
}

/**
 * Draws a cached offscreen radial glow sprite when `ctx.drawImage` is
 * available, falling back to `createRadialGradient` in headless/JSDOM mocks.
 */
export function drawGlowSprite(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  radius: number,
  rgb: Rgb,
  alpha: number,
  style: GlowStyle = "node"
) {
  if (alpha <= 0.01 || radius <= 0.5) return;
  const sprite = typeof ctx.drawImage === "function" ? getGlowSprite(rgb, style) : null;
  if (sprite) {
    const prevAlpha = ctx.globalAlpha;
    ctx.globalAlpha = clamp(alpha, 0, 1);
    ctx.drawImage(sprite, x - radius, y - radius, radius * 2, radius * 2);
    ctx.globalAlpha = prevAlpha;
    return;
  }

  const grad = ctx.createRadialGradient(x, y, 0.5, x, y, radius);
  if (style === "pulse") {
    grad.addColorStop(0, rgba([255, 255, 255], 0.95 * alpha));
    grad.addColorStop(0.35, rgba(rgb, 0.85 * alpha));
    grad.addColorStop(1, rgba(rgb, 0));
  } else {
    grad.addColorStop(0, rgba(rgb, 0.92 * alpha));
    grad.addColorStop(0.5, rgba(CYAN_RGB, 0.36 * alpha));
    grad.addColorStop(1, rgba(rgb, 0));
  }
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.arc(x, y, radius, 0, Math.PI * 2);
  ctx.fill();
}

export function drawBackgroundStars(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  t: number
) {
  const starRgb: Rgb = [186, 230, 253];
  for (let i = 0; i < STAR_FIELD.length; i += 1) {
    const st = STAR_FIELD[i];
    const x = st.nx * width;
    const y = st.ny * height;
    const twinkle = 0.18 + 0.24 * Math.sin(t * 1.1 + st.phase);
    ctx.fillStyle = rgba(starRgb, twinkle);
    ctx.beginPath();
    ctx.arc(x, y, st.size, 0, Math.PI * 2);
    ctx.fill();
  }
}

function drawSingleRingPass(
  ctx: CanvasRenderingContext2D,
  ring: RingSpec,
  col: Rgb,
  dashed: boolean,
  alpha: number,
  lineWidth: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  frontPass: boolean
) {
  if (alpha <= 0.01) return;
  const segments = 64;
  ctx.lineWidth = lineWidth;
  ctx.strokeStyle = rgba(col, alpha);
  ctx.setLineDash(dashed ? [4, 7] : []);

  let prevPt: ProjectedPoint | null = null;
  ctx.beginPath();
  for (let s = 0; s <= segments; s += 1) {
    const th = (s / segments) * Math.PI * 2;
    const world = ringPointToWorld(ring, th);
    const view = rotateView(world, yaw, pitch);
    const proj = projectView(view, cx, cy, focal);
    if (s > 0 && prevPt && proj) {
      const midZ = (prevPt.view.z + proj.view.z) * 0.5;
      if ((midZ >= 0) === frontPass) {
        ctx.moveTo(prevPt.sx, prevPt.sy);
        ctx.lineTo(proj.sx, proj.sy);
      }
    }
    prevPt = proj;
  }
  ctx.stroke();
  ctx.setLineDash([]);
}

export function drawOrbitRingsPass(
  ctx: CanvasRenderingContext2D,
  hindsightRingIndices: number[],
  hasRaglightRing: boolean,
  ragActive: boolean,
  expandSmooth: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  activityBoost: number,
  frontPass: boolean
) {
  const ringFade = 1 - expandSmooth * 0.72;
  if (ringFade <= 0.02) return;

  for (let rIdx = 0; rIdx < hindsightRingIndices.length; rIdx += 1) {
    const idx = hindsightRingIndices[rIdx];
    const ring = HINDSIGHT_RINGS[idx];
    const col = idx % 2 === 0 ? CYAN_RGB : INDIGO_RGB;
    const alpha = (frontPass ? 0.21 + activityBoost * 0.08 : 0.08) * ringFade;
    drawSingleRingPass(
      ctx,
      ring,
      col,
      idx === 1,
      alpha,
      frontPass ? 0.95 : 0.75,
      yaw,
      pitch,
      cx,
      cy,
      focal,
      frontPass
    );
  }

  if (hasRaglightRing) {
    const ragAlpha =
      (frontPass ? 0.26 + (ragActive ? 0.14 : 0) + activityBoost * 0.06 : 0.1) * ringFade;
    drawSingleRingPass(
      ctx,
      RAGLIGHT_RING,
      EMERALD_RGB,
      true,
      ragAlpha,
      frontPass ? 1.05 : 0.8,
      yaw,
      pitch,
      cx,
      cy,
      focal,
      frontPass
    );
  }
}

export function drawListeningRipples(
  ctx: CanvasRenderingContext2D,
  t: number,
  listenLevel: number,
  expandSmooth: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  if (listenLevel <= 0.02) return;
  const segs = 48;
  const baseY = lerp(BASE_Y, -0.35, expandSmooth);

  for (let k = 0; k < 2; k += 1) {
    const phase = (t * 0.72 + k * 0.5) % 1;
    const radius = 0.74 + phase * (0.92 + expandSmooth * 0.55);
    const alpha = (1 - phase) * 0.52 * listenLevel;
    ctx.strokeStyle = rgba(CYAN_RGB, alpha);
    ctx.lineWidth = 1.4;
    ctx.beginPath();
    let started = false;
    for (let s = 0; s <= segs; s += 1) {
      const th = (s / segs) * Math.PI * 2;
      const v = rotateView(
        { x: Math.cos(th) * radius, y: baseY, z: Math.sin(th) * radius },
        yaw,
        pitch
      );
      const p = projectView(v, cx, cy, focal);
      if (!p) continue;
      if (!started) {
        ctx.moveTo(p.sx, p.sy);
        started = true;
      } else {
        ctx.lineTo(p.sx, p.sy);
      }
    }
    ctx.stroke();
  }
}

export function drawVoiceAuraBloom(
  ctx: CanvasRenderingContext2D,
  voiceHarmonic: number,
  speakLevel: number,
  listenLevel: number,
  expandSmooth: number,
  zoom: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  const activity = Math.max(speakLevel, listenLevel * 0.55);
  const centerProj = projectView(rotateView({ x: 0, y: 0.12, z: 0 }, yaw, pitch), cx, cy, focal);
  if (!centerProj) return;

  const auraCol = speakLevel > 0.05 ? lerpRgb(CYAN_RGB, ICE_RGB, 0.35 * voiceHarmonic) : CYAN_RGB;
  const baseR = (76 + activity * (72 + 30 * voiceHarmonic) + expandSmooth * 34) * zoom;
  const peakAlpha = 0.2 + speakLevel * 0.32 + listenLevel * 0.12;
  drawGlowSprite(ctx, centerProj.sx, centerProj.sy, baseR, auraCol, peakAlpha * 0.65, "node");
}

export function preparePyramidalAuraShell(
  scale: number,
  spinY: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
): PreparedPyramidAuraShell {
  const pivotY = 0.14;
  const cosS = Math.cos(spinY);
  const sinS = Math.sin(spinY);

  const localVerts: readonly Vec3[] = [
    { x: 0, y: (APEX_Y - pivotY) * scale + pivotY, z: 0 },
    {
      x: -BASE_HALF * scale,
      y: (BASE_Y - pivotY) * scale + pivotY,
      z: BASE_HALF * scale,
    },
    {
      x: BASE_HALF * scale,
      y: (BASE_Y - pivotY) * scale + pivotY,
      z: BASE_HALF * scale,
    },
    {
      x: BASE_HALF * scale,
      y: (BASE_Y - pivotY) * scale + pivotY,
      z: -BASE_HALF * scale,
    },
    {
      x: -BASE_HALF * scale,
      y: (BASE_Y - pivotY) * scale + pivotY,
      z: -BASE_HALF * scale,
    },
  ];

  const verts = localVerts.map((v) => {
    const rx = v.x * cosS + v.z * sinS;
    const rz = -v.x * sinS + v.z * cosS;
    const view = rotateView({ x: rx, y: v.y, z: rz }, yaw, pitch);
    const proj = projectView(view, cx, cy, focal);
    return { view, proj };
  });

  return { verts };
}

export function drawPyramidalVoiceAuraPass(
  ctx: CanvasRenderingContext2D,
  shell: PreparedPyramidAuraShell,
  alphaGain: number,
  lineWidth: number,
  frontPass: boolean
) {
  if (alphaGain <= 0.015) return;
  const { verts } = shell;

  const faceIndices: readonly [number, number, number][] = [
    [0, 1, 2],
    [0, 2, 3],
    [0, 3, 4],
    [0, 4, 1],
  ];

  for (let i = 0; i < faceIndices.length; i += 1) {
    const [a, b, c] = faceIndices[i];
    const va = verts[a];
    const vb = verts[b];
    const vc = verts[c];
    if (!va.proj || !vb.proj || !vc.proj) continue;
    const avgZ = (va.view.z + vb.view.z + vc.view.z) / 3;
    if ((avgZ >= 0) !== frontPass) continue;

    ctx.fillStyle = rgba(CYAN_RGB, (frontPass ? 0.08 : 0.04) * alphaGain);
    ctx.beginPath();
    ctx.moveTo(va.proj.sx, va.proj.sy);
    ctx.lineTo(vb.proj.sx, vb.proj.sy);
    ctx.lineTo(vc.proj.sx, vc.proj.sy);
    ctx.closePath();
    ctx.fill();
  }

  const edges: readonly [number, number][] = [
    [0, 1],
    [0, 2],
    [0, 3],
    [0, 4],
    [1, 2],
    [2, 3],
    [3, 4],
    [4, 1],
  ];

  for (let i = 0; i < edges.length; i += 1) {
    const [a, b] = edges[i];
    const va = verts[a];
    const vb = verts[b];
    if (!va.proj || !vb.proj) continue;
    const midZ = (va.view.z + vb.view.z) * 0.5;
    if ((midZ >= 0) !== frontPass) continue;

    ctx.strokeStyle = rgba(
      i < 4 ? ICE_RGB : CYAN_RGB,
      Math.min(0.95, (frontPass ? 0.78 : 0.34) * alphaGain)
    );
    ctx.lineWidth = lineWidth * (frontPass ? 1 : 0.72);
    ctx.beginPath();
    ctx.moveTo(va.proj.sx, va.proj.sy);
    ctx.lineTo(vb.proj.sx, vb.proj.sy);
    ctx.stroke();
  }
}

function drawPentachoronLayer(
  ctx: CanvasRenderingContext2D,
  wAngle: number,
  layerScale: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  boost: number,
  alphaScale: number
) {
  const transformed = PENTACHORON_VERTICES.map((v4) => {
    const p3 = project4Dto3D(v4, wAngle);
    const scaled: Vec3 = {
      x: p3.pos.x * layerScale,
      y: p3.pos.y * layerScale,
      z: p3.pos.z * layerScale,
    };
    const view = rotateView(scaled, yaw, pitch);
    const proj = projectView(view, cx, cy, focal);
    return { w: p3.w, view, proj };
  });

  const faceAlpha = Math.min(0.16, 0.045 * boost * alphaScale);
  if (faceAlpha > 0.008) {
    for (let f = 0; f < PENTACHORON_FACES.length; f += 1) {
      const [i0, i1, i2] = PENTACHORON_FACES[f];
      const a = transformed[i0];
      const b = transformed[i1];
      const c = transformed[i2];
      if (!a.proj || !b.proj || !c.proj) continue;
      const wNorm = clamp(((a.w + b.w + c.w) / 3 + 0.65) / 1.3, 0, 1);
      ctx.fillStyle = rgba(lerpRgb(CYAN_RGB, ICE_RGB, wNorm), faceAlpha * (0.55 + wNorm * 0.65));
      ctx.beginPath();
      ctx.moveTo(a.proj.sx, a.proj.sy);
      ctx.lineTo(b.proj.sx, b.proj.sy);
      ctx.lineTo(c.proj.sx, c.proj.sy);
      ctx.closePath();
      ctx.fill();
    }
  }

  for (let i = 0; i < PENTACHORON_EDGES.length; i += 1) {
    const [aIdx, bIdx] = PENTACHORON_EDGES[i];
    const a = transformed[aIdx];
    const b = transformed[bIdx];
    if (!a.proj || !b.proj) continue;

    const avgW = (a.w + b.w) * 0.5;
    const wNorm = clamp((avgW + 0.65) / 1.3, 0, 1);
    const edgeRgb = lerpRgb(CYAN_RGB, ICE_RGB, wNorm);
    const alpha = Math.min(0.95, (0.34 + wNorm * 0.38) * boost * alphaScale);

    ctx.strokeStyle = rgba(edgeRgb, alpha);
    ctx.lineWidth = (0.95 + wNorm * 0.6) * (alphaScale > 0.8 ? 1 : 0.85);
    ctx.beginPath();
    ctx.moveTo(a.proj.sx, a.proj.sy);
    ctx.lineTo(b.proj.sx, b.proj.sy);
    ctx.stroke();
  }

  for (let i = 0; i < transformed.length; i += 1) {
    const pt = transformed[i];
    if (!pt.proj) continue;
    const wNorm = clamp((pt.w + 0.65) / 1.3, 0, 1);
    const r = 1.65 + wNorm * 1.15;
    ctx.fillStyle = rgba(ICE_RGB, Math.min(0.96, (0.55 + wNorm * 0.4) * boost * alphaScale));
    ctx.beginPath();
    ctx.arc(pt.proj.sx, pt.proj.sy, r, 0, Math.PI * 2);
    ctx.fill();
  }
}

function drawPentachoron(
  ctx: CanvasRenderingContext2D,
  t: number,
  wAngle: number,
  dilation: number,
  expandSmooth: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  speakLevel: number,
  listenLevel: number
) {
  const boost = 1 + speakLevel * 0.65 + listenLevel * 0.4;
  const baseScale = dilation * (1 + expandSmooth * 0.35);

  const coreProj = projectView(
    rotateView({ x: 0, y: 0.04 * dilation, z: 0 }, yaw, pitch),
    cx,
    cy,
    focal
  );
  if (coreProj) {
    const corePulse = 1 + 0.2 * Math.sin(t * 4.2) + speakLevel * 0.45 + listenLevel * 0.25;
    const coreR = 14 * corePulse * (1 + expandSmooth * 0.25);
    drawGlowSprite(ctx, coreProj.sx, coreProj.sy, coreR, CYAN_RGB, 0.9, "pulse");
  }

  drawPentachoronLayer(ctx, wAngle, baseScale * 0.96, yaw, pitch, cx, cy, focal, boost, 1.0);
  drawPentachoronLayer(
    ctx,
    -wAngle * 1.24 + 0.85,
    baseScale * 0.56,
    yaw,
    pitch,
    cx,
    cy,
    focal,
    boost * 1.1,
    0.85
  );
}

function drawHarmonicEdge(
  ctx: CanvasRenderingContext2D,
  startWorld: Vec3,
  endWorld: Vec3,
  edgeIdx: number,
  t: number,
  speakLevel: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  color: Rgb,
  width: number,
  alpha: number
) {
  if (alpha <= 0.01) return;
  if (speakLevel <= 0.025) {
    const pA = projectView(rotateView(startWorld, yaw, pitch), cx, cy, focal);
    const pB = projectView(rotateView(endWorld, yaw, pitch), cx, cy, focal);
    if (!pA || !pB) return;
    ctx.strokeStyle = rgba(color, alpha);
    ctx.lineWidth = width;
    ctx.beginPath();
    ctx.moveTo(pA.sx, pA.sy);
    ctx.lineTo(pB.sx, pB.sy);
    ctx.stroke();
    return;
  }

  const steps = 14;
  ctx.strokeStyle = rgba(color, alpha);
  ctx.lineWidth = width;
  ctx.beginPath();
  let started = false;

  for (let s = 0; s <= steps; s += 1) {
    const u = s / steps;
    const bx = lerp(startWorld.x, endWorld.x, u);
    const by = lerp(startWorld.y, endWorld.y, u);
    const bz = lerp(startWorld.z, endWorld.z, u);
    const radialLen = Math.hypot(bx, bz) || 1;
    const env = Math.sin(u * Math.PI);
    const multiSine =
      Math.sin(t * 7 + u * 6.5 + edgeIdx * 1.3) +
      0.5 * Math.sin(t * 13 - u * 8.5 + edgeIdx * 0.7);
    const amp = speakLevel * 0.04 * env * multiSine;

    const displaced: Vec3 = {
      x: bx + (bx / radialLen) * amp,
      y: by + amp * 0.25,
      z: bz + (bz / radialLen) * amp,
    };
    const p = projectView(rotateView(displaced, yaw, pitch), cx, cy, focal);
    if (!p) continue;
    if (!started) {
      ctx.moveTo(p.sx, p.sy);
      started = true;
    } else {
      ctx.lineTo(p.sx, p.sy);
    }
  }
  ctx.stroke();
}

export function drawDiamondMarker(
  ctx: CanvasRenderingContext2D,
  sx: number,
  sy: number,
  size: number,
  color: Rgb,
  alpha: number
) {
  if (alpha <= 0.02) return;
  ctx.strokeStyle = rgba(color, alpha);
  ctx.lineWidth = 1.05;
  ctx.beginPath();
  ctx.moveTo(sx, sy - size);
  ctx.lineTo(sx + size, sy);
  ctx.lineTo(sx, sy + size);
  ctx.lineTo(sx - size, sy);
  ctx.closePath();
  ctx.stroke();
}

export function drawRoundedPillRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  const rr = Math.min(r, w * 0.5, h * 0.5);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.lineTo(x + w - rr, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + rr);
  ctx.lineTo(x + w, y + h - rr);
  ctx.quadraticCurveTo(x + w, y + h, x + w - rr, y + h);
  ctx.lineTo(x + rr, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - rr);
  ctx.lineTo(x, y + rr);
  ctx.quadraticCurveTo(x, y, x + rr, y);
  ctx.closePath();
}

export function drawIntelligenceCorePass(
  ctx: CanvasRenderingContext2D,
  t: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  expandSmooth: number,
  speakLevel: number,
  voiceAmp: number,
  thinkLevel: number,
  processLevel: number,
  toolLevel: number,
  errorLevel: number,
  apexProj: ProjectedPoint | null,
  centerProj: ProjectedPoint | null
) {
  if (expandSmooth > 0.85) return;
  const visibility = 1 - expandSmooth * 0.8;

  const coreRgb: Rgb =
    errorLevel > 0.35
      ? lerpRgb(CYAN_RGB, ERROR_CORE_RGB, errorLevel * 0.85)
      : toolLevel > 0.35
        ? lerpRgb(CYAN_RGB, GOLD_BEACON_RGB, toolLevel * 0.8)
        : speakLevel > 0.2
          ? lerpRgb(CYAN_RGB, ICE_RGB, 0.35 + voiceAmp * 0.45)
          : processLevel > 0.25 || thinkLevel > 0.25
            ? lerpRgb(CYAN_RGB, INDIGO_RGB, 0.35)
            : CYAN_RGB;

  if (apexProj) {
    const beaconRgb =
      errorLevel > 0.35
        ? ERROR_CORE_RGB
        : toolLevel > 0.25
          ? GOLD_BEACON_RGB
          : lerpRgb(GOLD_BEACON_RGB, ICE_RGB, speakLevel * 0.45);
    const baseRadius = 11 + speakLevel * (7 + voiceAmp * 14) + toolLevel * 7 + processLevel * 5;
    drawGlowSprite(
      ctx,
      apexProj.sx,
      apexProj.sy,
      baseRadius,
      beaconRgb,
      (0.75 + speakLevel * 0.25) * visibility,
      "beacon"
    );
  }

  const coreSpin = t * (0.45 + thinkLevel * 1.1 + processLevel * 1.35 + toolLevel * 0.9);
  const coreScale = 0.28 + speakLevel * (0.04 + voiceAmp * 0.08) + processLevel * 0.04;
  const coreVertices: Vec3[] = [
    { x: 0, y: -coreScale * 1.35, z: 0 },
    { x: 0, y: coreScale * 1.15, z: 0 },
    { x: Math.cos(coreSpin) * coreScale, y: 0.04, z: Math.sin(coreSpin) * coreScale },
    {
      x: Math.cos(coreSpin + Math.PI * 0.5) * coreScale,
      y: 0.04,
      z: Math.sin(coreSpin + Math.PI * 0.5) * coreScale,
    },
    {
      x: Math.cos(coreSpin + Math.PI) * coreScale,
      y: 0.04,
      z: Math.sin(coreSpin + Math.PI) * coreScale,
    },
    {
      x: Math.cos(coreSpin + Math.PI * 1.5) * coreScale,
      y: 0.04,
      z: Math.sin(coreSpin + Math.PI * 1.5) * coreScale,
    },
  ];
  const projCore = coreVertices.map((v) => projectView(rotateView(v, yaw, pitch), cx, cy, focal));

  ctx.save();
  ctx.lineWidth = 1.05 + processLevel * 0.45 + speakLevel * voiceAmp * 0.6;
  ctx.strokeStyle = rgba(coreRgb, (0.42 + processLevel * 0.28 + speakLevel * 0.26) * visibility);
  ctx.beginPath();
  for (let i = 0; i < OCTAHEDRON_FACES.length; i += 1) {
    const [a, b, c] = OCTAHEDRON_FACES[i];
    const pa = projCore[a];
    const pb = projCore[b];
    const pc = projCore[c];
    if (!pa || !pb || !pc) continue;
    ctx.moveTo(pa.sx, pa.sy);
    ctx.lineTo(pb.sx, pb.sy);
    ctx.lineTo(pc.sx, pc.sy);
    ctx.closePath();
  }
  ctx.stroke();

  ctx.fillStyle = rgba(ICE_RGB, (0.72 + speakLevel * 0.25) * visibility);
  for (let i = 0; i < projCore.length; i += 1) {
    const p = projCore[i];
    if (!p) continue;
    ctx.beginPath();
    ctx.arc(p.sx, p.sy, i < 2 ? 2.4 : 1.75, 0, Math.PI * 2);
    ctx.fill();
  }

  const ringRadius = 0.72 + speakLevel * (0.07 + voiceAmp * 0.14) + toolLevel * 0.09;
  const ringSegments = toolLevel > 0.35 ? 6 : 36;
  const ringAlpha =
    (0.18 + processLevel * 0.26 + toolLevel * 0.42 + speakLevel * 0.28 + errorLevel * 0.32) *
    visibility;
  ctx.strokeStyle = rgba(toolLevel > 0.35 ? GOLD_BEACON_RGB : coreRgb, ringAlpha);
  ctx.lineWidth = toolLevel > 0.35 ? 1.4 : 1.0;
  ctx.beginPath();
  let ringStarted = false;
  for (let i = 0; i <= ringSegments; i += 1) {
    const a = (i / ringSegments) * Math.PI * 2 + coreSpin * 0.4;
    const pt: Vec3 = {
      x: Math.cos(a) * ringRadius,
      y: 0.12 + Math.sin(a * 2 + t * 2.2) * 0.015 * (thinkLevel + processLevel),
      z: Math.sin(a) * ringRadius,
    };
    const pp = projectView(rotateView(pt, yaw, pitch), cx, cy, focal);
    if (!pp) continue;
    if (!ringStarted) {
      ctx.moveTo(pp.sx, pp.sy);
      ringStarted = true;
    } else {
      ctx.lineTo(pp.sx, pp.sy);
    }
  }
  ctx.stroke();

  if (centerProj && (speakLevel > 0.15 || errorLevel > 0.35)) {
    const haloRadius = 18 + voiceAmp * 26 + errorLevel * 12;
    drawGlowSprite(
      ctx,
      centerProj.sx,
      centerProj.sy,
      haloRadius,
      coreRgb,
      (0.32 + voiceAmp * 0.4) * visibility,
      "node"
    );
  }
  ctx.restore();
}

export function drawActiveModelNodesPass(
  ctx: CanvasRenderingContext2D,
  activeModels: readonly ActiveModelNodeDescriptor[],
  t: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  expandSmooth: number,
  apexProj: ProjectedPoint | null,
  processLevel: number,
  toolLevel: number
) {
  if (activeModels.length === 0) return;
  const count = Math.min(activeModels.length, 6);
  const orbitRadius = 1.42 + expandSmooth * 0.35;
  const filamentRgb = toolLevel > 0.35 ? GOLD_BEACON_RGB : CYAN_RGB;

  ctx.save();
  ctx.font = "500 10px ui-monospace, SFMono-Regular, Menlo, monospace";
  ctx.textBaseline = "middle";

  for (let i = 0; i < count; i += 1) {
    const entry = activeModels[i];
    const angle = (i / count) * Math.PI * 2 + t * 0.22;
    const world: Vec3 = {
      x: Math.cos(angle) * orbitRadius,
      y: -0.28 + Math.sin(angle * 2 + t * 0.9) * 0.1,
      z: Math.sin(angle) * orbitRadius,
    };
    const proj = projectView(rotateView(world, yaw, pitch), cx, cy, focal);
    if (!proj) continue;

    if (apexProj) {
      ctx.strokeStyle = rgba(filamentRgb, 0.24 + processLevel * 0.28 + toolLevel * 0.22);
      ctx.lineWidth = 1.05;
      ctx.beginPath();
      ctx.moveTo(apexProj.sx, apexProj.sy);
      ctx.lineTo(proj.sx, proj.sy);
      ctx.stroke();
    }

    drawGlowSprite(ctx, proj.sx, proj.sy, 11, filamentRgb, 0.85, "node");
    drawDiamondMarker(ctx, proj.sx, proj.sy, 5.5, filamentRgb, 0.72);

    const shortModel = entry.model.length > 22 ? `${entry.model.slice(0, 20)}…` : entry.model;
    const tag = `${entry.provider} · ${shortModel}`;
    const textW = ctx.measureText(tag).width;
    const pillX = proj.sx + 9;
    const pillY = proj.sy - 9;
    ctx.fillStyle = "rgba(4, 10, 22, 0.78)";
    ctx.strokeStyle = rgba(filamentRgb, 0.35);
    ctx.lineWidth = 0.85;
    drawRoundedPillRect(ctx, pillX, pillY, textW + 10, 18, 5);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = "rgba(224, 242, 254, 0.92)";
    ctx.fillText(tag, pillX + 5, proj.sy);
  }

  ctx.restore();
}

function drawCyberneticBaseDeck(
  ctx: CanvasRenderingContext2D,
  t: number,
  baseY: number,
  baseCorners: readonly Vec3[],
  expandSmooth: number,
  speakLevel: number,
  listenLevel: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  const deckFade = 1 - expandSmooth * 0.58;
  if (deckFade <= 0.03) return;
  const deckY = baseY - 0.06 - expandSmooth * 0.34;
  const activity = Math.max(speakLevel, listenLevel);
  const dilationScale = Math.abs(baseY) / Math.abs(BASE_Y);

  const outerR = 1.12 * dilationScale + expandSmooth * 0.38;
  const tickCount = 24;
  const spinOuter = t * 0.14;
  const segments = 48;

  for (let q = 0; q < 4; q += 1) {
    const startA = spinOuter + (q * Math.PI) / 2 + 0.1;
    const endA = spinOuter + ((q + 1) * Math.PI) / 2 - 0.1;
    ctx.strokeStyle = rgba(q % 2 === 0 ? CYAN_RGB : EMERALD_RGB, (0.34 + activity * 0.22) * deckFade);
    ctx.lineWidth = 1.15;
    ctx.beginPath();
    let started = false;
    const qSteps = segments / 4;
    for (let s = 0; s <= qSteps; s += 1) {
      const a = lerp(startA, endA, s / qSteps);
      const p = projectView(
        rotateView({ x: Math.cos(a) * outerR, y: deckY, z: Math.sin(a) * outerR }, yaw, pitch),
        cx,
        cy,
        focal
      );
      if (!p) continue;
      if (!started) {
        ctx.moveTo(p.sx, p.sy);
        started = true;
      } else {
        ctx.lineTo(p.sx, p.sy);
      }
    }
    ctx.stroke();
  }

  for (let i = 0; i < tickCount; i += 1) {
    const a = spinOuter + (i / tickCount) * Math.PI * 2;
    const isMajor = i % 6 === 0;
    const r0 = outerR - (isMajor ? 0.07 : 0.035);
    const r1 = outerR + (isMajor ? 0.05 : 0.02);
    const p0 = projectView(
      rotateView({ x: Math.cos(a) * r0, y: deckY, z: Math.sin(a) * r0 }, yaw, pitch),
      cx,
      cy,
      focal
    );
    const p1 = projectView(
      rotateView({ x: Math.cos(a) * r1, y: deckY, z: Math.sin(a) * r1 }, yaw, pitch),
      cx,
      cy,
      focal
    );
    if (!p0 || !p1) continue;
    ctx.strokeStyle = rgba(isMajor ? CYAN_RGB : INDIGO_RGB, (isMajor ? 0.56 : 0.25) * deckFade);
    ctx.lineWidth = isMajor ? 1.25 : 0.75;
    ctx.beginPath();
    ctx.moveTo(p0.sx, p0.sy);
    ctx.lineTo(p1.sx, p1.sy);
    ctx.stroke();
  }

  const innerR = 0.88 * dilationScale + expandSmooth * 0.24;
  const spinInner = -t * (0.36 + activity * 0.35);
  for (let k = 0; k < 3; k += 1) {
    const arcStart = spinInner + (k * Math.PI * 2) / 3;
    const arcEnd = arcStart + 0.92;
    ctx.strokeStyle = rgba(k === 1 ? EMERALD_RGB : CYAN_RGB, (0.44 + activity * 0.26) * deckFade);
    ctx.lineWidth = 1.35;
    ctx.beginPath();
    let started = false;
    let firstPt: ProjectedPoint | null = null;
    let lastPt: ProjectedPoint | null = null;
    for (let s = 0; s <= 12; s += 1) {
      const a = lerp(arcStart, arcEnd, s / 12);
      const p = projectView(
        rotateView({ x: Math.cos(a) * innerR, y: deckY + 0.02, z: Math.sin(a) * innerR }, yaw, pitch),
        cx,
        cy,
        focal
      );
      if (!p) continue;
      if (!firstPt) firstPt = p;
      lastPt = p;
      if (!started) {
        ctx.moveTo(p.sx, p.sy);
        started = true;
      } else {
        ctx.lineTo(p.sx, p.sy);
      }
    }
    ctx.stroke();
    if (firstPt) {
      ctx.fillStyle = rgba(CYAN_RGB, 0.78 * deckFade);
      ctx.beginPath();
      ctx.arc(firstPt.sx, firstPt.sy, 1.8, 0, Math.PI * 2);
      ctx.fill();
    }
    if (lastPt) {
      ctx.fillStyle = rgba(EMERALD_RGB, 0.78 * deckFade);
      ctx.beginPath();
      ctx.arc(lastPt.sx, lastPt.sy, 1.8, 0, Math.PI * 2);
      ctx.fill();
    }
  }

  if (expandSmooth < 0.7) {
    const plateFade = 1 - expandSmooth * 1.4;
    const octR = 0.25;
    ctx.strokeStyle = rgba(CYAN_RGB, (0.42 + activity * 0.25) * plateFade);
    ctx.lineWidth = 1.0;
    ctx.beginPath();
    let octStarted = false;
    for (let i = 0; i <= 8; i += 1) {
      const a = (i / 8) * Math.PI * 2 + Math.PI / 8;
      const p = projectView(
        rotateView({ x: Math.cos(a) * octR, y: baseY, z: Math.sin(a) * octR }, yaw, pitch),
        cx,
        cy,
        focal
      );
      if (!p) continue;
      if (!octStarted) {
        ctx.moveTo(p.sx, p.sy);
        octStarted = true;
      } else {
        ctx.lineTo(p.sx, p.sy);
      }
    }
    ctx.stroke();

    for (let c = 0; c < baseCorners.length; c += 1) {
      const corner = baseCorners[c];
      const innerAnchor: Vec3 = { x: corner.x * 0.34, y: corner.y, z: corner.z * 0.34 };
      const pOuter = projectView(rotateView(corner, yaw, pitch), cx, cy, focal);
      const pInner = projectView(rotateView(innerAnchor, yaw, pitch), cx, cy, focal);
      if (pOuter && pInner) {
        ctx.strokeStyle = rgba(c % 2 === 0 ? INDIGO_RGB : EMERALD_RGB, 0.34 * plateFade);
        ctx.lineWidth = 0.9;
        ctx.beginPath();
        ctx.moveTo(pOuter.sx, pOuter.sy);
        ctx.lineTo(pInner.sx, pInner.sy);
        ctx.stroke();
      }
    }
  }
}

function drawCyberCircuitFacet(
  ctx: CanvasRenderingContext2D,
  aW: Vec3,
  bW: Vec3,
  cW: Vec3,
  facetIdx: number,
  isFront: boolean,
  alphaMult: number,
  t: number,
  speakLevel: number,
  listenLevel: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  const bary = (u: number, v: number, w: number): ProjectedPoint | null =>
    projectView(
      rotateView(
        {
          x: aW.x * u + bW.x * v + cW.x * w,
          y: aW.y * u + bW.y * v + cW.y * w,
          z: aW.z * u + bW.z * v + cW.z * w,
        },
        yaw,
        pitch
      ),
      cx,
      cy,
      focal
    );

  const activity = Math.max(speakLevel, listenLevel);
  const traceAlpha = (isFront ? 0.5 : 0.15) * alphaMult + activity * 0.14;

  for (const tierU of [0.3, 0.62]) {
    const rem = 1 - tierU;
    const lp = bary(tierU, rem, 0);
    const rp = bary(tierU, 0, rem);
    if (lp && rp) {
      ctx.strokeStyle = rgba(tierU > 0.5 ? CYAN_RGB : INDIGO_RGB, traceAlpha * 0.72);
      ctx.lineWidth = isFront ? 0.95 : 0.6;
      ctx.beginPath();
      ctx.moveTo(lp.sx, lp.sy);
      ctx.lineTo(rp.sx, rp.sy);
      ctx.stroke();
    }
  }

  if (!isFront) return;

  const winTop = bary(0.68, 0.16, 0.16);
  const winLeft = bary(0.16, 0.62, 0.22);
  const winRight = bary(0.16, 0.22, 0.62);
  if (winTop && winLeft && winRight) {
    ctx.strokeStyle = rgba(
      facetIdx % 2 === 0 ? CYAN_RGB : EMERALD_RGB,
      0.34 * alphaMult + activity * 0.15
    );
    ctx.lineWidth = 0.85;
    ctx.beginPath();
    ctx.moveTo(winTop.sx, winTop.sy);
    ctx.lineTo(winLeft.sx, winLeft.sy);
    ctx.lineTo(winRight.sx, winRight.sy);
    ctx.closePath();
    ctx.stroke();
  }

  const drawBus = (pts: Array<[number, number, number]>, col: Rgb) => {
    const projected = pts.map(([u, v, w]) => bary(u, v, w));
    if (projected.some((p) => !p)) return;
    const valid = projected as ProjectedPoint[];
    ctx.strokeStyle = rgba(col, traceAlpha * 0.88);
    ctx.lineWidth = 0.9;
    ctx.beginPath();
    ctx.moveTo(valid[0].sx, valid[0].sy);
    for (let i = 1; i < valid.length; i += 1) {
      ctx.lineTo(valid[i].sx, valid[i].sy);
    }
    ctx.stroke();

    const elbow = valid[1];
    ctx.fillStyle = rgba(col, Math.min(1, traceAlpha + 0.22));
    ctx.beginPath();
    ctx.arc(elbow.sx, elbow.sy, 1.45, 0, Math.PI * 2);
    ctx.fill();
  };

  drawBus(
    [
      [0.08, 0.68, 0.24],
      [0.3, 0.48, 0.22],
      [0.3, 0.38, 0.32],
      [0.54, 0.26, 0.2],
    ],
    CYAN_RGB
  );
  drawBus(
    [
      [0.08, 0.24, 0.68],
      [0.3, 0.22, 0.48],
      [0.3, 0.32, 0.38],
      [0.54, 0.2, 0.26],
    ],
    EMERALD_RGB
  );

  const spineTop = bary(0.84, 0.08, 0.08);
  const spineBot = bary(0.08, 0.46, 0.46);
  if (spineTop && spineBot) {
    ctx.strokeStyle = rgba(CYAN_RGB, traceAlpha * 0.6);
    ctx.lineWidth = 0.8;
    ctx.beginPath();
    ctx.moveTo(spineTop.sx, spineTop.sy);
    ctx.lineTo(spineBot.sx, spineBot.sy);
    ctx.stroke();

    const packetPhase =
      (t * (0.42 + speakLevel * 0.85 + listenLevel * 0.55) + facetIdx * 0.27) % 1;
    const pu = lerp(0.1, 0.82, packetPhase);
    const pRem = (1 - pu) * 0.5;
    const pkt = bary(pu, pRem, pRem);
    if (pkt) {
      ctx.fillStyle = rgba([255, 255, 255], 0.88 * alphaMult);
      ctx.beginPath();
      ctx.arc(pkt.sx, pkt.sy, 1.6, 0, Math.PI * 2);
      ctx.fill();
    }
  }
}

function drawHologramScanSlice(
  ctx: CanvasRenderingContext2D,
  apexWorld: Vec3,
  baseCorners: readonly Vec3[],
  expandSmooth: number,
  t: number,
  speakLevel: number,
  listenLevel: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  if (expandSmooth >= 0.72) return;
  const fade = 1 - expandSmooth / 0.72;
  const scanPhase = t === 0 ? 0.42 : (t * (0.25 + listenLevel * 0.32 + speakLevel * 0.42)) % 1;
  const env = Math.sin(scanPhase * Math.PI);
  if (env <= 0.04) return;

  const u = 1 - scanPhase;
  const ringPts = baseCorners.map((bc) =>
    projectView(rotateView(lerpVec3(apexWorld, bc, u), yaw, pitch), cx, cy, focal)
  );
  if (ringPts.some((p) => !p)) return;
  const valid = ringPts as ProjectedPoint[];

  ctx.fillStyle = rgba(CYAN_RGB, 0.075 * env * fade);
  ctx.beginPath();
  ctx.moveTo(valid[0].sx, valid[0].sy);
  for (let i = 1; i < valid.length; i += 1) {
    ctx.lineTo(valid[i].sx, valid[i].sy);
  }
  ctx.closePath();
  ctx.fill();

  ctx.strokeStyle = rgba(lerpRgb(CYAN_RGB, EMERALD_RGB, scanPhase), 0.52 * env * fade);
  ctx.lineWidth = 1.15;
  ctx.stroke();

  const centerPt = projectView(
    rotateView({ x: 0, y: lerp(apexWorld.y, baseCorners[0].y, u), z: 0 }, yaw, pitch),
    cx,
    cy,
    focal
  );
  if (centerPt) {
    ctx.strokeStyle = rgba(CYAN_RGB, 0.24 * env * fade);
    ctx.lineWidth = 0.75;
    ctx.beginPath();
    for (let i = 0; i < valid.length; i += 1) {
      ctx.moveTo(centerPt.sx, centerPt.sy);
      ctx.lineTo(valid[i].sx, valid[i].sy);
    }
    ctx.stroke();
  }
}

export function drawBloomingPyramid(
  ctx: CanvasRenderingContext2D,
  t: number,
  yaw: number,
  pitch: number,
  wAngle: number,
  expandSmooth: number,
  cx: number,
  cy: number,
  focal: number,
  speakLevel: number,
  thinkLevel: number,
  listenLevel: number,
  voiceHarmonic: number,
  dilation: number,
  snap: SceneSnapshot
): {
  apexProj: ProjectedPoint | null;
  rightFacetProj: ProjectedPoint | null;
  centerProj: ProjectedPoint | null;
} {
  const voiceBobY =
    speakLevel * (0.045 * Math.sin(t * 9.5) + 0.025 * Math.sin(t * 15.2));
  const apexLift = thinkLevel * (0.16 + 0.05 * Math.sin(t * 3.6));
  const baseTwist = thinkLevel * 0.22 * Math.sin(t * 2.6);
  const cosTwist = Math.cos(baseTwist);
  const sinTwist = Math.sin(baseTwist);
  const twistCorner = (x: number, y: number, z: number): Vec3 => ({
    x: x * cosTwist - z * sinTwist,
    y,
    z: x * sinTwist + z * cosTwist,
  });

  const apexWorld: Vec3 = { x: 0, y: APEX_Y * dilation + apexLift + voiceBobY, z: 0 };
  const baseYWorld = BASE_Y * dilation + voiceBobY * 0.4;
  const baseCorners: readonly Vec3[] = [
    twistCorner(-BASE_HALF * dilation, baseYWorld, BASE_HALF * dilation),
    twistCorner(BASE_HALF * dilation, baseYWorld, BASE_HALF * dilation),
    twistCorner(BASE_HALF * dilation, baseYWorld, -BASE_HALF * dilation),
    twistCorner(-BASE_HALF * dilation, baseYWorld, -BASE_HALF * dilation),
  ];

  const neuralIndigo: Rgb = [129, 140, 248];
  const speakEdgeRgb = lerpRgb(CYAN_RGB, ICE_RGB, 0.35 + 0.45 * voiceHarmonic);
  const thinkEdgeRgb = lerpRgb(CYAN_RGB, neuralIndigo, 0.58);

  drawCyberneticBaseDeck(
    ctx,
    t,
    baseYWorld,
    baseCorners,
    expandSmooth,
    speakLevel,
    listenLevel,
    yaw,
    pitch,
    cx,
    cy,
    focal
  );

  interface Petal {
    facetIdx: number;
    worldVerts: Vec3[];
    viewVerts: Vec3[];
    projVerts: Array<ProjectedPoint | null>;
    depth: number;
    frontFacing: boolean;
    light: number;
    tintTop: Rgb;
    tintBottom: Rgb;
    isBase: boolean;
  }

  const petalConfigs: Array<{
    c1: number;
    c2: number;
    tintTop: Rgb;
    tintBottom: Rgb;
  }> = [
    { c1: 0, c2: 1, tintTop: CYAN_RGB, tintBottom: INDIGO_RGB },
    { c1: 1, c2: 2, tintTop: CYAN_RGB, tintBottom: EMERALD_RGB },
    { c1: 2, c2: 3, tintTop: INDIGO_RGB, tintBottom: EMERALD_RGB },
    { c1: 3, c2: 0, tintTop: CYAN_RGB, tintBottom: INDIGO_RGB },
  ];

  const petals: Petal[] = petalConfigs.map((cfg, facetIdx) => {
    const b1 = baseCorners[cfg.c1];
    const b2 = baseCorners[cfg.c2];
    const hingeMid: Vec3 = {
      x: (b1.x + b2.x) * 0.5,
      y: baseYWorld,
      z: (b1.z + b2.z) * 0.5,
    };
    const outDir = normalizeVec3({ x: hingeMid.x, y: 0, z: hingeMid.z });

    const speakBloom = speakLevel * (0.07 + 0.11 * voiceHarmonic);
    const thinkBloom =
      thinkLevel *
      (0.05 + 0.09 * (0.5 + 0.5 * Math.sin(t * 4.4 - facetIdx * Math.PI * 0.5)));
    const effectiveBloom = clamp(expandSmooth + speakBloom + thinkBloom, 0, 1);

    const w0 = bloomPetalVertex(apexWorld, hingeMid, outDir, effectiveBloom, speakBloom);
    const w1 = bloomPetalVertex(b1, hingeMid, outDir, effectiveBloom, speakBloom);
    const w2 = bloomPetalVertex(b2, hingeMid, outDir, effectiveBloom, speakBloom);

    const worldVerts = [w0, w1, w2];
    const viewVerts = worldVerts.map((v) => rotateView(v, yaw, pitch));
    const projVerts = viewVerts.map((v) => projectView(v, cx, cy, focal));

    const v0 = viewVerts[0];
    const v1 = viewVerts[1];
    const v2 = viewVerts[2];
    const e1x = v1.x - v0.x;
    const e1y = v1.y - v0.y;
    const e1z = v1.z - v0.z;
    const e2x = v2.x - v0.x;
    const e2y = v2.y - v0.y;
    const e2z = v2.z - v0.z;
    const nx = e1y * e2z - e1z * e2y;
    const ny = e1z * e2x - e1x * e2z;
    const nz = e1x * e2y - e1y * e2x;

    const cxV = (v0.x + v1.x + v2.x) / 3;
    const cyV = (v0.y + v1.y + v2.y) / 3;
    const czV = (v0.z + v1.z + v2.z) / 3;
    const dot = nx * -cxV + ny * -cyV + nz * (CAM_DIST - czV);
    const nLen = Math.hypot(nx, ny, nz) || 1;
    const light = Math.max(0, (nx * 0.42 + ny * 0.72 + nz * 0.55) / nLen);

    return {
      facetIdx,
      worldVerts,
      viewVerts,
      projVerts,
      depth: CAM_DIST - czV,
      frontFacing: dot > 0,
      light,
      tintTop: cfg.tintTop,
      tintBottom: cfg.tintBottom,
      isBase: false,
    };
  });

  const baseScale = 1 + expandSmooth * 0.35;
  const baseWorld = [0, 3, 2, 1].map((idx) => ({
    x: baseCorners[idx].x * baseScale,
    y: baseCorners[idx].y - expandSmooth * 0.48,
    z: baseCorners[idx].z * baseScale,
  }));
  const baseView = baseWorld.map((v) => rotateView(v, yaw, pitch));
  const baseProj = baseView.map((v) => projectView(v, cx, cy, focal));
  const bv0 = baseView[0];
  const bv1 = baseView[1];
  const bv2 = baseView[2];
  const bnx = (bv1.y - bv0.y) * (bv2.z - bv0.z) - (bv1.z - bv0.z) * (bv2.y - bv0.y);
  const bny = (bv1.z - bv0.z) * (bv2.x - bv0.x) - (bv1.x - bv0.x) * (bv2.z - bv0.z);
  const bnz = (bv1.x - bv0.x) * (bv2.y - bv0.y) - (bv1.y - bv0.y) * (bv2.x - bv0.x);
  const bcz = baseView.reduce((acc, v) => acc + v.z, 0) / 4;
  const bdot = bnx * -bv0.x + bny * -bv0.y + bnz * (CAM_DIST - bv0.z);

  petals.push({
    facetIdx: 4,
    worldVerts: baseWorld,
    viewVerts: baseView,
    projVerts: baseProj,
    depth: CAM_DIST - bcz,
    frontFacing: bdot > 0,
    light: 0.25,
    tintTop: INDIGO_RGB,
    tintBottom: EMERALD_RGB,
    isBase: true,
  });

  const facetFade = 1 - expandSmooth * 0.56;
  const paintPetal = (petal: Petal, isFront: boolean) => {
    if (petal.projVerts.some((p) => !p)) return;
    const valid = petal.projVerts as ProjectedPoint[];

    ctx.beginPath();
    ctx.moveTo(valid[0].sx, valid[0].sy);
    for (let i = 1; i < valid.length; i += 1) {
      ctx.lineTo(valid[i].sx, valid[i].sy);
    }
    ctx.closePath();

    const p0 = valid[0];
    const pLast = valid[Math.min(2, valid.length - 1)];
    const grad = ctx.createLinearGradient(p0.sx, p0.sy, pLast.sx, pLast.sy);
    const topCol =
      speakLevel > 0.05 ? lerpRgb(petal.tintTop, speakEdgeRgb, speakLevel * 0.55) : petal.tintTop;
    const botCol =
      speakLevel > 0.05
        ? lerpRgb(petal.tintBottom, speakEdgeRgb, speakLevel * 0.45)
        : petal.tintBottom;

    const alphaMult = petal.isBase ? 1 - expandSmooth * 0.72 : facetFade;
    if (isFront) {
      const baseA = (0.17 + petal.light * 0.15) * alphaMult;
      grad.addColorStop(0, rgba(topCol, baseA + 0.06 * alphaMult));
      grad.addColorStop(1, rgba(botCol, baseA * 0.68));
    } else {
      const backA = 0.08 * alphaMult;
      grad.addColorStop(0, rgba(topCol, backA));
      grad.addColorStop(1, rgba(botCol, backA * 0.65));
    }
    ctx.fillStyle = grad;
    ctx.fill();

    if (!petal.isBase) {
      const [aW, bW, cW] = petal.worldVerts;
      drawCyberCircuitFacet(
        ctx,
        aW,
        bW,
        cW,
        petal.facetIdx,
        isFront,
        alphaMult,
        t,
        speakLevel,
        listenLevel,
        yaw,
        pitch,
        cx,
        cy,
        focal
      );

      const activeBaseCol =
        speakLevel > 0.04
          ? lerpRgb(petal.tintTop, speakEdgeRgb, speakLevel * 0.65)
          : petal.tintTop;
      const edgeCol =
        thinkLevel > 0.04
          ? lerpRgb(activeBaseCol, thinkEdgeRgb, thinkLevel * 0.65)
          : activeBaseCol;
      const edgeAlpha = (isFront ? 0.92 : 0.32) * (1 - expandSmooth * 0.32);
      const edgeWidth =
        (isFront ? 1.65 : 0.9) + speakLevel * 0.75 + thinkLevel * 0.35;
      drawHarmonicEdge(ctx, aW, bW, 0, t, speakLevel, yaw, pitch, cx, cy, focal, edgeCol, edgeWidth, edgeAlpha);
      drawHarmonicEdge(ctx, aW, cW, 1, t, speakLevel, yaw, pitch, cx, cy, focal, petal.tintBottom, edgeWidth, edgeAlpha);
      drawHarmonicEdge(
        ctx,
        bW,
        cW,
        2,
        t,
        speakLevel * 0.6,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        petal.tintBottom,
        isFront ? 1.3 : 0.78,
        edgeAlpha * 0.84
      );

      if (isFront) {
        drawDiamondMarker(ctx, valid[1].sx, valid[1].sy, 3.6, CYAN_RGB, 0.72 * alphaMult);
        drawDiamondMarker(ctx, valid[2].sx, valid[2].sy, 3.6, EMERALD_RGB, 0.72 * alphaMult);
      }
    }
  };

  petals
    .filter((p) => !p.frontFacing)
    .sort((a, b) => b.depth - a.depth)
    .forEach((p) => paintPetal(p, false));

  const coreApexPos = lerpVec3(apexWorld, { x: 0, y: 0.1, z: 0 }, expandSmooth);
  const apexProj = projectView(rotateView(coreApexPos, yaw, pitch), cx, cy, focal);
  const centerProj = projectView(rotateView({ x: 0, y: 0.08, z: 0 }, yaw, pitch), cx, cy, focal);
  const baseCenterProj = projectView(
    rotateView({ x: 0, y: BASE_Y * dilation - expandSmooth * 0.25, z: 0 }, yaw, pitch),
    cx,
    cy,
    focal
  );

  if (apexProj && baseCenterProj) {
    const spineRgb = speakLevel > 0.05 ? lerpRgb(CYAN_RGB, speakEdgeRgb, speakLevel) : CYAN_RGB;
    const spineFade = 1 - expandSmooth * 0.45;
    ctx.strokeStyle = rgba(spineRgb, (0.28 + listenLevel * 0.32 + speakLevel * 0.28) * spineFade);
    ctx.lineWidth = 2.6 + speakLevel * 1.2;
    ctx.beginPath();
    ctx.moveTo(apexProj.sx, apexProj.sy);
    ctx.lineTo(baseCenterProj.sx, baseCenterProj.sy);
    ctx.stroke();

    ctx.strokeStyle = rgba([255, 255, 255], (0.55 + listenLevel * 0.25) * spineFade);
    ctx.lineWidth = 0.85;
    ctx.beginPath();
    ctx.moveTo(apexProj.sx, apexProj.sy);
    ctx.lineTo(baseCenterProj.sx, baseCenterProj.sy);
    ctx.stroke();
  }

  drawHologramScanSlice(
    ctx,
    apexWorld,
    baseCorners,
    expandSmooth,
    t,
    speakLevel,
    listenLevel,
    yaw,
    pitch,
    cx,
    cy,
    focal
  );

  if (snap.enable4d) {
    drawPentachoron(
      ctx,
      t,
      wAngle,
      dilation,
      expandSmooth,
      yaw,
      pitch,
      cx,
      cy,
      focal,
      speakLevel,
      listenLevel
    );
  }

  petals
    .filter((p) => p.frontFacing)
    .sort((a, b) => b.depth - a.depth)
    .forEach((p) => paintPetal(p, true));

  if (expandSmooth < 0.65) {
    const collarFade = 1 - expandSmooth / 0.65;
    const collarY = lerp(apexWorld.y, baseYWorld, 0.2);
    const collarR = 0.2 * dilation;
    const collarSpin = -t * (1.15 + thinkLevel * 3.8);
    const collarRgb = thinkLevel > 0.05 ? lerpRgb(CYAN_RGB, neuralIndigo, thinkLevel * 0.7) : CYAN_RGB;
    ctx.strokeStyle = rgba(collarRgb, (0.56 + listenLevel * 0.28 + thinkLevel * 0.26) * collarFade);
    ctx.lineWidth = 1.15 + thinkLevel * 0.6;
    ctx.beginPath();
    let collarStarted = false;
    for (let i = 0; i <= 6; i += 1) {
      const a = collarSpin + (i / 6) * Math.PI * 2;
      const p = projectView(
        rotateView({ x: Math.cos(a) * collarR, y: collarY, z: Math.sin(a) * collarR }, yaw, pitch),
        cx,
        cy,
        focal
      );
      if (!p) continue;
      if (!collarStarted) {
        ctx.moveTo(p.sx, p.sy);
        collarStarted = true;
      } else {
        ctx.lineTo(p.sx, p.sy);
      }
    }
    ctx.stroke();

    if (thinkLevel > 0.05) {
      const gyroR = 0.56 * dilation;
      const gyroY = lerp(apexWorld.y, baseYWorld, 0.45);
      const gyroSpin = t * 2.4;
      const tilt = 0.58 * Math.sin(t * 1.9);
      ctx.strokeStyle = rgba(neuralIndigo, 0.72 * thinkLevel * collarFade);
      ctx.lineWidth = 1.45;
      ctx.setLineDash([6, 4]);
      ctx.beginPath();
      let gyroStarted = false;
      for (let i = 0; i <= 24; i += 1) {
        const a = gyroSpin + (i / 24) * Math.PI * 2;
        const rx = Math.cos(a) * gyroR;
        const rz = Math.sin(a) * gyroR;
        const gy = gyroY + Math.sin(a) * Math.sin(tilt) * (gyroR * 0.65);
        const gz = rz * Math.cos(tilt);
        const p = projectView(rotateView({ x: rx, y: gy, z: gz }, yaw, pitch), cx, cy, focal);
        if (!p) continue;
        if (!gyroStarted) {
          ctx.moveTo(p.sx, p.sy);
          gyroStarted = true;
        } else {
          ctx.lineTo(p.sx, p.sy);
        }
      }
      ctx.stroke();
      ctx.setLineDash([]);
    }
  }

  if (apexProj) {
    const haloScale =
      1 + listenLevel * 0.45 + speakLevel * 0.38 + thinkLevel * 0.32 + expandSmooth * 0.25;
    const haloR = 24 * haloScale;
    const apexRgb =
      speakLevel > 0.05
        ? lerpRgb(CYAN_RGB, speakEdgeRgb, speakLevel * 0.65)
        : thinkLevel > 0.05
          ? lerpRgb(CYAN_RGB, neuralIndigo, thinkLevel * 0.72)
          : snap.aiOnline
            ? CYAN_RGB
            : ([245, 158, 11] as const);
    drawGlowSprite(ctx, apexProj.sx, apexProj.sy, haloR, apexRgb, 0.82, "beacon");

    ctx.fillStyle = rgba(apexRgb, 0.96);
    ctx.beginPath();
    ctx.arc(apexProj.sx, apexProj.sy, 3.8 + listenLevel * 1.1 + expandSmooth * 1.4, 0, Math.PI * 2);
    ctx.fill();

    drawDiamondMarker(ctx, apexProj.sx, apexProj.sy, 7.5 + listenLevel * 2, apexRgb, 0.72);
  }

  const rightFacetProj = projectView(
    rotateView(
      {
        x: BASE_HALF * dilation * (0.65 + expandSmooth * 0.72),
        y: BASE_Y * dilation * 0.45,
        z: 0,
      },
      yaw,
      pitch
    ),
    cx,
    cy,
    focal
  );

  return { apexProj, rightFacetProj, centerProj };
}

function drawEmeraldCrystalNode(
  ctx: CanvasRenderingContext2D,
  item: PreparedNode,
  node: Extract<PreparedNode["node"], { kind: "raglight" | "raglight-hub" }>,
  rightFacetProj: ProjectedPoint | null,
  expandSmooth: number,
  t: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  isActive: boolean,
  ragActive: boolean
) {
  const { proj, world, radiusPx, alphaScale } = item;
  if (alphaScale <= 0.02) return;
  const depthFade = Math.max(0.48, Math.min(1, (CAM_DIST + 1.8 - proj.depth) / 3.6)) * alphaScale;

  if (
    expandSmooth < 0.35 &&
    node.kind === "raglight" &&
    rightFacetProj &&
    (isActive || ragActive || (proj.view.z >= 0 && !node.isFallback))
  ) {
    const filamentActive = isActive || ragActive;
    const lineAlpha = (filamentActive ? 0.56 : 0.16) * depthFade * (1 - expandSmooth * 2.8);
    if (lineAlpha > 0.01) {
      ctx.strokeStyle = rgba(EMERALD_RGB, lineAlpha);
      ctx.lineWidth = isActive ? 1.55 : filamentActive ? 1.15 : 0.75;
      ctx.beginPath();
      ctx.moveTo(proj.sx, proj.sy);
      ctx.lineTo(rightFacetProj.sx, rightFacetProj.sy);
      ctx.stroke();
    }
  }

  const haloR = radiusPx * (isActive ? 3.2 : 2.35);
  drawGlowSprite(
    ctx,
    proj.sx,
    proj.sy,
    haloR,
    EMERALD_RGB,
    (isActive ? 0.8 : 0.48) * depthFade,
    "node"
  );

  if (isActive) {
    const ringPulse = 1 + 0.14 * Math.sin(t * 4.5);
    ctx.strokeStyle = rgba(ICE_RGB, 0.92 * alphaScale);
    ctx.lineWidth = 1.35;
    ctx.beginPath();
    ctx.arc(proj.sx, proj.sy, radiusPx * 2.15 * ringPulse, 0, Math.PI * 2);
    ctx.stroke();
  }

  const spinOffset = node.kind === "raglight" ? node.spinOffset : 0.8;
  const r =
    node.kind === "raglight-hub"
      ? isActive
        ? 0.11
        : 0.088
      : node.isFallback
        ? 0.056
        : isActive
          ? 0.095
          : 0.072;
  const h = r * 1.38;
  const spin = t * 1.4 + spinOffset;
  const cSpin = Math.cos(spin);
  const sSpin = Math.sin(spin);
  const tilt = 0.26;
  const cTilt = Math.cos(tilt);
  const sTilt = Math.sin(tilt);

  const localVerts: readonly Vec3[] = [
    { x: 0, y: h, z: 0 },
    { x: 0, y: -h, z: 0 },
    { x: r, y: 0, z: 0 },
    { x: -r, y: 0, z: 0 },
    { x: 0, y: 0, z: r },
    { x: 0, y: 0, z: -r },
  ];

  const octaView: Vec3[] = [];
  const octaProj: Array<ProjectedPoint | null> = [];

  for (let i = 0; i < localVerts.length; i += 1) {
    const lv = localVerts[i];
    const rx = lv.x * cSpin + lv.z * sSpin;
    const rz = -lv.x * sSpin + lv.z * cSpin;
    const ry = lv.y * cTilt - rz * sTilt;
    const rzz = lv.y * sTilt + rz * cTilt;
    const vw = rotateView(
      { x: world.x + rx, y: world.y + ry, z: world.z + rzz },
      yaw,
      pitch
    );
    octaView.push(vw);
    octaProj.push(projectView(vw, cx, cy, focal));
  }

  const shadedFaces: Array<{
    pts: [ProjectedPoint, ProjectedPoint, ProjectedPoint];
    depth: number;
    light: number;
  }> = [];

  for (let f = 0; f < OCTAHEDRON_FACES.length; f += 1) {
    const [i0, i1, i2] = OCTAHEDRON_FACES[f];
    const p0 = octaProj[i0];
    const p1 = octaProj[i1];
    const p2 = octaProj[i2];
    if (!p0 || !p1 || !p2) continue;
    const v0 = octaView[i0];
    const v1 = octaView[i1];
    const v2 = octaView[i2];
    const nx = (v1.y - v0.y) * (v2.z - v0.z) - (v1.z - v0.z) * (v2.y - v0.y);
    const ny = (v1.z - v0.z) * (v2.x - v0.x) - (v1.x - v0.x) * (v2.z - v0.z);
    const nz = (v1.x - v0.x) * (v2.y - v0.y) - (v1.y - v0.y) * (v2.x - v0.x);
    const czV = (v0.z + v1.z + v2.z) / 3;
    if (nx * -v0.x + ny * -v0.y + nz * (CAM_DIST - v0.z) <= 0) continue;
    const nLen = Math.hypot(nx, ny, nz) || 1;
    const light = Math.max(0.15, (nx * 0.4 + ny * 0.72 + nz * 0.56) / nLen);
    shadedFaces.push({
      pts: [p0, p1, p2],
      depth: CAM_DIST - czV,
      light,
    });
  }

  shadedFaces
    .sort((a, b) => b.depth - a.depth)
    .forEach((face) => {
      const col = lerpRgb(EMERALD_CORE_RGB, EMERALD_RGB, face.light);
      ctx.fillStyle = rgba(col, (0.58 + face.light * 0.34) * depthFade);
      ctx.strokeStyle = rgba(ICE_RGB, (0.65 + face.light * 0.3) * depthFade);
      ctx.lineWidth = 0.85;
      ctx.beginPath();
      ctx.moveTo(face.pts[0].sx, face.pts[0].sy);
      ctx.lineTo(face.pts[1].sx, face.pts[1].sy);
      ctx.lineTo(face.pts[2].sx, face.pts[2].sy);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    });
}

export function drawNodesPass(
  ctx: CanvasRenderingContext2D,
  nodes: PreparedNode[],
  apexProj: ProjectedPoint | null,
  rightFacetProj: ProjectedPoint | null,
  expandSmooth: number,
  t: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  activeNodeId: string | null,
  signalMap: Map<string, MemorySignalMode>,
  ragActive: boolean
) {
  for (let i = 0; i < nodes.length; i += 1) {
    const item = nodes[i];
    const { node, proj, radiusPx, alphaScale } = item;
    if (alphaScale <= 0.02) continue;
    const signal = signalMap.get(node.id);
    const isActive = activeNodeId === node.id || Boolean(signal);

    if (node.kind === "raglight" || node.kind === "raglight-hub") {
      drawEmeraldCrystalNode(
        ctx,
        item,
        node,
        rightFacetProj,
        expandSmooth,
        t,
        yaw,
        pitch,
        cx,
        cy,
        focal,
        isActive,
        ragActive
      );
      continue;
    }

    const depthFade = Math.max(0.45, Math.min(1, (CAM_DIST + 1.8 - proj.depth) / 3.6)) * alphaScale;
    const rgb = signal ? ICE_RGB : node.rgb;

    if (expandSmooth < 0.35 && apexProj && (proj.view.z >= 0 || isActive) && node.kind !== "apex") {
      const tetherAlpha = (isActive ? 0.68 : 0.15 * depthFade) * (1 - expandSmooth * 2.8);
      if (tetherAlpha > 0.01) {
        ctx.strokeStyle = rgba(rgb, tetherAlpha);
        ctx.lineWidth = isActive ? 1.5 : 0.8;
        ctx.beginPath();
        ctx.moveTo(proj.sx, proj.sy);
        ctx.lineTo(apexProj.sx, apexProj.sy);
        ctx.stroke();
      }
    }

    const haloR =
      radiusPx *
      (signal === "creating" ? 4.4 : signal === "using" ? 4.0 : isActive ? 3.6 : node.kind === "bank" ? 2.9 : 2.5);
    drawGlowSprite(
      ctx,
      proj.sx,
      proj.sy,
      haloR,
      rgb,
      (signal ? 0.96 : isActive ? 0.88 : 0.56) * depthFade,
      "node"
    );

    if (signal === "creating") {
      const birthPhase = (t * 1.4) % 1;
      const birthR = radiusPx * (1.4 + birthPhase * 2.8);
      ctx.strokeStyle = rgba(ICE_RGB, Math.sin(birthPhase * Math.PI) * 0.92);
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(proj.sx, proj.sy, birthR, 0, Math.PI * 2);
      ctx.stroke();

      drawDiamondMarker(ctx, proj.sx, proj.sy, radiusPx * 2.1, ICE_RGB, 0.9);
    }

    if (signal === "using") {
      const uSpin = -t * 2.1 + i;
      ctx.strokeStyle = rgba(ICE_RGB, 0.92);
      ctx.lineWidth = 1.35;
      for (let k = 0; k < 2; k += 1) {
        const a0 = uSpin + k * Math.PI;
        ctx.beginPath();
        ctx.arc(proj.sx, proj.sy, radiusPx * 2.45, a0, a0 + 0.95);
        ctx.stroke();
      }
    }

    if (node.kind === "bank" || node.kind === "memory" || isActive) {
      const spin = t * (node.kind === "bank" ? -0.9 : 1.15) + i * 0.72;
      const ringR = radiusPx * (isActive ? 2.15 : node.kind === "bank" ? 1.85 : 1.62);
      ctx.strokeStyle = rgba(
        isActive ? ICE_RGB : rgb,
        (isActive ? 0.94 : node.kind === "bank" ? 0.65 : 0.42 * (0.35 + expandSmooth * 0.65)) *
          depthFade
      );
      ctx.lineWidth = isActive ? 1.45 : node.kind === "bank" ? 1.1 : 0.85;
      for (let arcIdx = 0; arcIdx < 2; arcIdx += 1) {
        const a0 = spin + arcIdx * Math.PI;
        ctx.beginPath();
        ctx.arc(proj.sx, proj.sy, ringR, a0, a0 + 1.05);
        ctx.stroke();
      }
    }

    const isFallbackMem = node.kind === "memory" && node.isFallback;
    if (node.kind === "bank") {
      ctx.fillStyle = rgba(rgb, 0.92 * depthFade);
      ctx.strokeStyle = rgba(ICE_RGB, 0.75 * depthFade);
      ctx.lineWidth = 0.9;
      ctx.beginPath();
      for (let h = 0; h < 6; h += 1) {
        const ha = (h / 6) * Math.PI * 2 + t * 0.3;
        const hx = proj.sx + Math.cos(ha) * radiusPx;
        const hy = proj.sy + Math.sin(ha) * radiusPx;
        if (h === 0) ctx.moveTo(hx, hy);
        else ctx.lineTo(hx, hy);
      }
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    } else {
      ctx.fillStyle = rgba(rgb, Math.min(1, (isFallbackMem ? 0.68 : 0.96) * depthFade));
      ctx.beginPath();
      ctx.arc(proj.sx, proj.sy, radiusPx * (signal ? 1.2 : 1), 0, Math.PI * 2);
      ctx.fill();

      if (node.kind === "memory" && !isFallbackMem) {
        const ds = radiusPx * (signal ? 0.68 : 0.55);
        ctx.fillStyle = rgba(ICE_RGB, (signal ? 0.95 : 0.72) * depthFade);
        ctx.beginPath();
        ctx.moveTo(proj.sx, proj.sy - ds);
        ctx.lineTo(proj.sx + ds, proj.sy);
        ctx.lineTo(proj.sx, proj.sy + ds);
        ctx.lineTo(proj.sx - ds, proj.sy);
        ctx.closePath();
        ctx.fill();
      }
    }

    ctx.fillStyle = rgba([255, 255, 255], 0.85 * depthFade);
    ctx.beginPath();
    ctx.arc(proj.sx - radiusPx * 0.28, proj.sy - radiusPx * 0.28, radiusPx * 0.3, 0, Math.PI * 2);
    ctx.fill();
  }
}

export function drawClusterSectors(
  ctx: CanvasRenderingContext2D,
  clusters: ClusterSector[],
  expandSmooth: number,
  t: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  if (expandSmooth <= 0.12 || clusters.length === 0) return;
  const segs = 36;

  for (let c = 0; c < clusters.length; c += 1) {
    const cl = clusters[c];
    const centerView = rotateView(cl.centerPos, yaw, pitch);
    const centerProj = projectView(centerView, cx, cy, focal);
    if (!centerProj) continue;

    const screenR = Math.max(12, cl.radius * centerProj.scale * expandSmooth);
    drawGlowSprite(ctx, centerProj.sx, centerProj.sy, screenR, cl.rgb, 0.08 * expandSmooth, "node");

    const r = cl.radius * (0.72 + 0.28 * expandSmooth);
    ctx.strokeStyle = rgba(CYAN_RGB, 0.3 * expandSmooth);
    ctx.lineWidth = 0.95;
    ctx.setLineDash([4, 6]);
    ctx.beginPath();
    let started = false;
    for (let s = 0; s <= segs; s += 1) {
      const a = (s / segs) * Math.PI * 2 + t * 0.08 * (c % 2 === 0 ? 1 : -1);
      const ca = Math.cos(a) * r;
      const sa = Math.sin(a) * r;
      const worldPt: Vec3 = {
        x: cl.centerPos.x + cl.uAxis.x * ca + cl.vAxis.x * sa,
        y: cl.centerPos.y + cl.uAxis.y * ca + cl.vAxis.y * sa,
        z: cl.centerPos.z + cl.uAxis.z * ca + cl.vAxis.z * sa,
      };
      const proj = projectView(rotateView(worldPt, yaw, pitch), cx, cy, focal);
      if (!proj) continue;
      if (!started) {
        ctx.moveTo(proj.sx, proj.sy);
        started = true;
      } else {
        ctx.lineTo(proj.sx, proj.sy);
      }
    }
    ctx.stroke();
    ctx.setLineDash([]);
  }
}

export function drawClusterNodeLabels(
  ctx: CanvasRenderingContext2D,
  frontNodes: PreparedNode[],
  expandSmooth: number,
  zoom: number,
  width: number,
  height: number,
  activeNodeId: string | null,
  signalMap: Map<string, MemorySignalMode>,
  scratch: PyramidRenderScratch
) {
  const hasSignaledNodes = signalMap.size > 0;
  const visibility = hasSignaledNodes
    ? Math.max(0.85, expandSmooth * clamp((zoom - 0.98) / 0.28, 0.38, 1))
    : expandSmooth * clamp((zoom - 0.98) / 0.28, 0.38, 1);
  if (visibility <= 0.14) return;

  const { placedBoxes, labelWidthCache } = scratch;
  placedBoxes.length = 0;

  const overlaps = (x: number, y: number, w: number, h: number) =>
    placedBoxes.some(
      (b) => x < b.x + b.w + 6 && x + w + 6 > b.x && y < b.y + b.h + 5 && y + h + 5 > b.y
    );

  const candidates = [...frontNodes]
    .filter((item) => {
      if (item.node.kind === "apex") return false;
      if (item.node.kind === "memory" && item.node.isFallback) return false;
      if (item.node.kind === "raglight" && item.node.isFallback) return false;
      return (
        item.proj.sx > 24 &&
        item.proj.sx < width - 24 &&
        item.proj.sy > 84 &&
        item.proj.sy < height - 122
      );
    })
    .sort((a, b) => {
      const aActive = a.node.id === activeNodeId ? 0 : 1;
      const bActive = b.node.id === activeNodeId ? 0 : 1;
      if (aActive !== bActive) return aActive - bActive;
      const aSig = signalMap.has(a.node.id) ? 0 : 1;
      const bSig = signalMap.has(b.node.id) ? 0 : 1;
      if (aSig !== bSig) return aSig - bSig;
      const aHub = a.node.kind === "bank" || a.node.kind === "raglight-hub" ? 0 : 1;
      const bHub = b.node.kind === "bank" || b.node.kind === "raglight-hub" ? 0 : 1;
      if (aHub !== bHub) return aHub - bHub;
      return a.proj.depth - b.proj.depth;
    });

  ctx.font = "600 10px ui-sans-serif, system-ui, sans-serif";
  ctx.textBaseline = "middle";

  let leafLabelsDrawn = 0;
  for (let i = 0; i < candidates.length; i += 1) {
    const item = candidates[i];
    const { node, proj, radiusPx } = item;
    const signal = signalMap.get(node.id);
    const isActive = node.id === activeNodeId || Boolean(signal);
    const isHub = node.kind === "bank" || node.kind === "raglight-hub";
    if (!isActive && !isHub && leafLabelsDrawn >= 7) continue;

    let rawLabel = "";
    if (node.kind === "bank") {
      rawLabel = node.bank;
    } else if (node.kind === "raglight-hub") {
      rawLabel = "RAGLight";
    } else if (node.kind === "memory") {
      rawLabel = node.content.trim().replace(/\s+/g, " ");
      if (rawLabel.length > 24) rawLabel = `${rawLabel.slice(0, 23)}…`;
    } else if (node.kind === "raglight") {
      const parts = node.folder.split(/[\\/]/).filter(Boolean);
      rawLabel = parts[parts.length - 1] ?? node.folder;
      if (rawLabel.length > 22) rawLabel = `${rawLabel.slice(0, 21)}…`;
    }

    if (!rawLabel) continue;

    let measured = labelWidthCache.get(rawLabel);
    if (measured === undefined) {
      measured = ctx.measureText(rawLabel).width;
      if (labelWidthCache.size >= 512) {
        const firstKey = labelWidthCache.keys().next().value;
        if (firstKey !== undefined) labelWidthCache.delete(firstKey);
      }
      labelWidthCache.set(rawLabel, measured);
    }
    const textW = Math.min(164, measured);
    const pillW = textW + (signal ? 24 : 18);
    const pillH = isHub ? 20 : 18;
    const px = clamp(proj.sx - pillW * 0.5, 16, width - pillW - 16);
    const py = clamp(proj.sy - radiusPx - pillH - 6, 80, height - 120 - pillH);

    if (!isActive && overlaps(px, py, pillW, pillH)) continue;
    placedBoxes.push({ x: px, y: py, w: pillW, h: pillH });
    if (!isActive && !isHub) leafLabelsDrawn += 1;

    const alpha = visibility * (isActive ? 0.98 : isHub ? 0.88 : 0.8);
    const bgCol = "rgba(4, 15, 30, 0.82)";
    const borderCol = rgba(
      isActive ? ICE_RGB : node.rgb,
      isActive ? 0.95 * alpha : isHub ? 0.68 * alpha : 0.45 * alpha
    );
    const textCol = "rgba(224, 249, 255, 0.96)";

    ctx.save();
    ctx.globalAlpha = alpha;
    drawRoundedPillRect(ctx, px, py, pillW, pillH, pillH * 0.5);
    ctx.fillStyle = bgCol;
    ctx.fill();
    ctx.strokeStyle = borderCol;
    ctx.lineWidth = signal ? 1.5 : isActive ? 1.25 : 0.9;
    ctx.stroke();

    if (signal) {
      ctx.strokeStyle = rgba(ICE_RGB, 0.85);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.arc(px + 9, py + pillH * 0.5, 4.2, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.fillStyle = rgba(isActive ? ICE_RGB : node.rgb, 0.98);
    ctx.beginPath();
    ctx.arc(px + (signal ? 9 : 8), py + pillH * 0.5, 2.3, 0, Math.PI * 2);
    ctx.fill();

    ctx.fillStyle = textCol;
    ctx.fillText(rawLabel, px + (signal ? 17 : 14), py + pillH * 0.5 + 0.5, textW);
    ctx.restore();
  }
}

function edgeBaseStyle(kind: EdgeKind): { baseAlpha: number; lineWidth: number } {
  if (kind === "apex-hub") return { baseAlpha: 0.38, lineWidth: 1.35 };
  if (kind === "hub-hub") return { baseAlpha: 0.25, lineWidth: 1.1 };
  if (kind === "rag-bridge") return { baseAlpha: 0.26, lineWidth: 1.05 };
  if (kind === "cross-link") return { baseAlpha: 0.18, lineWidth: 0.85 };
  return { baseAlpha: 0.26, lineWidth: 1.0 };
}

function traceEdgeSegment(
  ctx: CanvasRenderingContext2D,
  e: GraphEdge,
  a: PreparedNode,
  b: PreparedNode,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  ctx.moveTo(a.proj.sx, a.proj.sy);
  if (e.kind === "rag-bridge" || e.kind === "cross-link") {
    const midWorld = lerpVec3(a.world, b.world, 0.5);
    const ctrlWorld = lerpVec3(midWorld, { x: 0, y: 0.12, z: 0 }, 0.34);
    const ctrlProj = projectView(rotateView(ctrlWorld, yaw, pitch), cx, cy, focal);
    if (ctrlProj && typeof ctx.quadraticCurveTo === "function") {
      ctx.quadraticCurveTo(ctrlProj.sx, ctrlProj.sy, b.proj.sx, b.proj.sy);
    } else {
      ctx.lineTo(b.proj.sx, b.proj.sy);
    }
  } else {
    ctx.lineTo(b.proj.sx, b.proj.sy);
  }
}

export function drawGraphEdges(
  ctx: CanvasRenderingContext2D,
  edges: GraphEdge[],
  expandSmooth: number,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number,
  activeNodeId: string | null,
  signalMap: Map<string, MemorySignalMode>,
  activePulses: EnergyPulse[],
  scratch: PyramidRenderScratch
) {
  if (expandSmooth <= 0.02) return;

  const { preparedMap, energizedEdges, inactiveEdgeBatches, activeEdges } = scratch;
  energizedEdges.clear();
  inactiveEdgeBatches.clear();
  activeEdges.length = 0;

  for (let i = 0; i < activePulses.length; i += 1) {
    const p = activePulses[i];
    energizedEdges.set(p.edgeKey, Math.max(energizedEdges.get(p.edgeKey) ?? 0, 1));
  }

  for (let i = 0; i < edges.length; i += 1) {
    const e = edges[i];
    const a = preparedMap.get(e.fromId);
    const b = preparedMap.get(e.toId);
    if (!a || !b) continue;

    const signaledEdge = signalMap.has(e.fromId) || signalMap.has(e.toId);
    const connectedToActive =
      signaledEdge || activeNodeId === e.fromId || activeNodeId === e.toId;
    const pulseBoost = energizedEdges.get(e.key) ?? 0;

    if (connectedToActive || pulseBoost > 0) {
      activeEdges.push(e);
      continue;
    }

    const batchKey = `${e.kind}:${e.rgb[0]},${e.rgb[1]},${e.rgb[2]}`;
    let batch = inactiveEdgeBatches.get(batchKey);
    if (!batch) {
      batch = { kind: e.kind, rgb: e.rgb, edges: [] };
      inactiveEdgeBatches.set(batchKey, batch);
    }
    batch.edges.push(e);
  }

  // Batched inactive edges: one beginPath + stroke per (kind, color) group
  inactiveEdgeBatches.forEach((batch) => {
    const { baseAlpha, lineWidth } = edgeBaseStyle(batch.kind);
    ctx.strokeStyle = rgba(batch.rgb, Math.min(0.95, baseAlpha * expandSmooth));
    ctx.lineWidth = lineWidth;
    if (batch.kind === "cross-link") ctx.setLineDash([3, 5]);
    else if (batch.kind === "rag-bridge") ctx.setLineDash([5, 3]);

    ctx.beginPath();
    for (let i = 0; i < batch.edges.length; i += 1) {
      const e = batch.edges[i];
      const a = preparedMap.get(e.fromId)!;
      const b = preparedMap.get(e.toId)!;
      traceEdgeSegment(ctx, e, a, b, yaw, pitch, cx, cy, focal);
    }
    ctx.stroke();
    if (batch.kind === "cross-link" || batch.kind === "rag-bridge") {
      ctx.setLineDash([]);
    }
  });

  // Individually styled energized / active edges
  for (let i = 0; i < activeEdges.length; i += 1) {
    const e = activeEdges[i];
    const a = preparedMap.get(e.fromId)!;
    const b = preparedMap.get(e.toId)!;
    const signaledEdge = signalMap.has(e.fromId) || signalMap.has(e.toId);
    const pulseBoost = energizedEdges.get(e.key) ?? 0;
    const { baseAlpha, lineWidth } = edgeBaseStyle(e.kind);
    const alpha = (baseAlpha + 0.44 + pulseBoost * 0.35) * expandSmooth;

    ctx.strokeStyle = rgba(signaledEdge ? ICE_RGB : e.rgb, Math.min(0.95, alpha));
    ctx.lineWidth = lineWidth + 0.75 + pulseBoost * 0.7;
    if (e.kind === "cross-link") ctx.setLineDash([3, 5]);
    else if (e.kind === "rag-bridge") ctx.setLineDash([5, 3]);

    ctx.beginPath();
    traceEdgeSegment(ctx, e, a, b, yaw, pitch, cx, cy, focal);
    ctx.stroke();
    if (e.kind === "cross-link" || e.kind === "rag-bridge") {
      ctx.setLineDash([]);
    }
  }
}

export function drawOpeningExplosion(
  ctx: CanvasRenderingContext2D,
  explosion: ExplosionEffect,
  yaw: number,
  pitch: number,
  cx: number,
  cy: number,
  focal: number
) {
  if (!explosion.active) return;
  const p = clamp(explosion.progress, 0, 1);
  const env = Math.sin(p * Math.PI);
  if (env <= 0.01) return;

  const centerProj = projectView(rotateView({ x: 0, y: 0.12, z: 0 }, yaw, pitch), cx, cy, focal);

  if (centerProj) {
    const flashR = lerp(18, 220, smoothstep(p));
    drawGlowSprite(ctx, centerProj.sx, centerProj.sy, flashR, CYAN_RGB, 0.5 * env, "beacon");

    for (let r = 0; r < 2; r += 1) {
      const rp = clamp(p * (1 + r * 0.22) - r * 0.08, 0, 1);
      if (rp <= 0 || rp >= 1) continue;
      const ringR = lerp(12, 265, rp);
      ctx.strokeStyle = rgba(r === 0 ? ICE_RGB : CYAN_RGB, Math.sin(rp * Math.PI) * 0.85);
      ctx.lineWidth = 2.4 * (1 - rp * 0.6);
      ctx.beginPath();
      ctx.arc(centerProj.sx, centerProj.sy, ringR, 0, Math.PI * 2);
      ctx.stroke();
    }
  }

  for (let i = 0; i < explosion.sparks.length; i += 1) {
    const sp = explosion.sparks[i];
    const dist = sp.speed * smoothstep(p);
    const tailDist = Math.max(0, dist - 0.36 * (1 - p * 0.5));
    const headWorld: Vec3 = {
      x: sp.dir.x * dist,
      y: sp.dir.y * dist + 0.12,
      z: sp.dir.z * dist,
    };
    const tailWorld: Vec3 = {
      x: sp.dir.x * tailDist,
      y: sp.dir.y * tailDist + 0.12,
      z: sp.dir.z * tailDist,
    };
    const hp = projectView(rotateView(headWorld, yaw, pitch), cx, cy, focal);
    const tp = projectView(rotateView(tailWorld, yaw, pitch), cx, cy, focal);
    if (!hp || !tp) continue;

    ctx.strokeStyle = rgba(ICE_RGB, env * 0.85);
    ctx.lineWidth = sp.size * (1 - p * 0.4);
    ctx.beginPath();
    ctx.moveTo(tp.sx, tp.sy);
    ctx.lineTo(hp.sx, hp.sy);
    ctx.stroke();

    ctx.fillStyle = rgba([255, 255, 255], env * 0.92);
    ctx.beginPath();
    ctx.arc(hp.sx, hp.sy, sp.size * 0.9, 0, Math.PI * 2);
    ctx.fill();
  }
}

export function drawEnergyPulsesAndShockwaves(
  ctx: CanvasRenderingContext2D,
  pulses: EnergyPulse[],
  shockwaves: Shockwave[],
  preparedMap: Map<string, PreparedNode>,
  apexFallbackProj: ProjectedPoint | null
) {
  for (let i = 0; i < pulses.length; i += 1) {
    const p = pulses[i];
    const fromNode = preparedMap.get(p.fromId);
    const toNode = preparedMap.get(p.toId);
    const pFrom = fromNode?.proj ?? (p.fromId === "apex-core" ? apexFallbackProj : null);
    const pTo = toNode?.proj ?? (p.toId === "apex-core" ? apexFallbackProj : null);
    if (!pFrom || !pTo) continue;

    const headU = smoothstep(p.progress);
    const tailU = Math.max(0, headU - 0.22);
    const hx = lerp(pFrom.sx, pTo.sx, headU);
    const hy = lerp(pFrom.sy, pTo.sy, headU);
    const tx = lerp(pFrom.sx, pTo.sx, tailU);
    const ty = lerp(pFrom.sy, pTo.sy, tailU);

    const grad = ctx.createLinearGradient(tx, ty, hx, hy);
    grad.addColorStop(0, rgba(p.rgb, 0));
    grad.addColorStop(1, rgba(p.rgb, 0.96));
    ctx.strokeStyle = grad;
    ctx.lineWidth = 2.4;
    ctx.beginPath();
    ctx.moveTo(tx, ty);
    ctx.lineTo(hx, hy);
    ctx.stroke();

    drawGlowSprite(ctx, hx, hy, 9, p.rgb, 0.95, "pulse");
  }

  for (let i = 0; i < shockwaves.length; i += 1) {
    const sw = shockwaves[i];
    const target = preparedMap.get(sw.nodeId);
    const pt = target?.proj ?? (sw.nodeId === "apex-core" ? apexFallbackProj : null);
    if (!pt) continue;

    const radius = lerp(6, 32, sw.progress);
    const alpha = (1 - sw.progress) * 0.82;
    ctx.strokeStyle = rgba(sw.rgb, alpha);
    ctx.lineWidth = 1.6 * (1 - sw.progress * 0.5);
    ctx.beginPath();
    ctx.arc(pt.sx, pt.sy, radius, 0, Math.PI * 2);
    ctx.stroke();
  }
}
