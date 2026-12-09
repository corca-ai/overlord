export type ArcMenuId = 'voice' | 'settings' | 'files' | 'reload';
export type ThumbHand = 'left' | 'right';

interface ArcMenuItem {
  id: ArcMenuId;
  label: string;
}

interface ArcPoint {
  x: number;
  y: number;
}

interface ArcItemLayout {
  item: ArcMenuItem;
  index: number;
  s: number;
  x: number;
  y: number;
  labelX: number;
  labelY: number;
  labelAlign: 'left' | 'right';
  labelDeg: number;
}

export interface ArcMenuGeometry {
  hand: ThumbHand;
  theta: number;
  start: ArcPoint;
  center: ArcPoint;
  radius: number;
  dir: 1 | -1;
  startAngle: number;
  items: readonly ArcItemLayout[];
  firstS: number;
  stepS: number;
  maxS: number;
}

export interface ArcEval {
  activeIndex: number;
  outOfTrack: boolean;
  pointerS: number;
}

const ARC_MENU_ITEMS: readonly ArcMenuItem[] = [
  { id: 'voice', label: 'Voice' },
  { id: 'settings', label: 'Settings' },
  { id: 'files', label: 'Files' },
  { id: 'reload', label: 'Reload' },
];

const ARC_TRIGGER_DIST = 16;
export const ARC_CANCEL_TAP_DIST = 24;
const TRACK_HALF_WIDTH = 46;
const END_OVERSHOOT = 26;
const START_UNDERSHOOT = 18;
const LABEL_OFFSET = 34;
const MIN_THETA = (68 * Math.PI) / 180;
const MAX_THETA = (112 * Math.PI) / 180;

function normalizeAngle(rad: number): number {
  let a = rad;
  while (a > Math.PI) a -= Math.PI * 2;
  while (a < -Math.PI) a += Math.PI * 2;
  return a;
}

export function detectSwipeUpHand(
  dx: number,
  dy: number,
  startX: number,
  viewportWidth: number,
): { hand: ThumbHand; theta: number } | null {
  if (Math.hypot(dx, dy) < ARC_TRIGGER_DIST) return null;
  const theta = Math.atan2(-dy, dx);
  const deg = (theta * 180) / Math.PI;
  if (deg < 60 || deg > 120) return null;
  const hand: ThumbHand = startX < viewportWidth / 2 ? 'left' : 'right';
  return { hand, theta };
}

interface ArcBuildSpec {
  center: ArcPoint;
  radius: number;
  startAngle: number;
  dir: 1 | -1;
  scale: number;
}

function buildArcItems(spec: ArcBuildSpec): { items: ArcItemLayout[]; firstS: number; stepS: number; maxS: number } {
  const { center, radius, startAngle, dir, scale } = spec;
  const firstS = 62 * scale;
  const stepS = 50 * scale;
  const items = ARC_MENU_ITEMS.map((item, index) => {
    const s = firstS + index * stepS;
    const angle = startAngle + dir * (s / radius);
    const outX = Math.cos(angle);
    const outY = Math.sin(angle);
    const x = center.x + radius * outX;
    const y = center.y + radius * outY;
    return {
      item,
      index,
      s,
      x,
      y,
      labelX: x + outX * LABEL_OFFSET,
      labelY: y + outY * LABEL_OFFSET,
      labelAlign: outX >= 0 ? ('left' as const) : ('right' as const),
      labelDeg: ((outX >= 0 ? angle : angle + Math.PI) * 180) / Math.PI,
    };
  });
  const maxS = firstS + (ARC_MENU_ITEMS.length - 1) * stepS + 32 * scale;
  return { items, firstS, stepS, maxS };
}

export function buildArcGeometry(
  start: ArcPoint,
  theta: number,
  hand: ThumbHand,
  viewportWidth: number,
): ArcMenuGeometry {
  const clamped = Math.max(MIN_THETA, Math.min(MAX_THETA, theta));
  const radius = Math.min(460, Math.max(340, viewportWidth * 0.95));
  const dir: 1 | -1 = hand === 'right' ? 1 : -1;
  const center: ArcPoint = {
    x: start.x + radius * dir * Math.sin(clamped),
    y: start.y + radius * dir * Math.cos(clamped),
  };
  const startAngle = Math.atan2(start.y - center.y, start.x - center.x);
  const scale = Math.min(1, Math.max(0.72, (start.y - 44) / 210));
  const { items, firstS, stepS, maxS } = buildArcItems({ center, radius, startAngle, dir, scale });
  return { hand, theta: clamped, start, center, radius, dir, startAngle, items, firstS, stepS, maxS };
}

export function followArcPointer(geo: ArcMenuGeometry, px: number, py: number, viewportWidth: number): ArcMenuGeometry {
  const dx = px - geo.start.x;
  const dy = py - geo.start.y;
  const d = Math.hypot(dx, dy);
  if (d < 24 || dy >= 0) return geo;
  const halfChord = Math.min(d / (2 * geo.radius), 0.999);
  const rawTheta = Math.atan2(-dy, dx) + geo.dir * Math.asin(halfChord);
  const targetTheta = Math.max(MIN_THETA, Math.min(MAX_THETA, rawTheta));
  const gain = Math.min(0.18, Math.max(0.05, (d - 24) / 420));
  const nextTheta = geo.theta + (targetTheta - geo.theta) * gain;
  return buildArcGeometry(geo.start, nextTheta, geo.hand, viewportWidth);
}

export function evaluateArcPointer(geo: ArcMenuGeometry, px: number, py: number): ArcEval {
  const r = Math.hypot(px - geo.center.x, py - geo.center.y);
  const delta = normalizeAngle(Math.atan2(py - geo.center.y, px - geo.center.x) - geo.startAngle);
  const pointerS = delta * geo.dir * geo.radius;
  const radialOut = Math.abs(r - geo.radius) > TRACK_HALF_WIDTH;
  const lengthOut = pointerS < -START_UNDERSHOOT || pointerS > geo.maxS + END_OVERSHOOT;
  if (radialOut || lengthOut) {
    return { activeIndex: -1, outOfTrack: true, pointerS };
  }
  if (pointerS < geo.firstS - geo.stepS * 0.5) {
    return { activeIndex: -1, outOfTrack: false, pointerS };
  }
  let bestIndex = 0;
  let bestDist = Infinity;
  for (const item of geo.items) {
    const dist = Math.abs(pointerS - item.s);
    if (dist < bestDist) {
      bestDist = dist;
      bestIndex = item.index;
    }
  }
  return { activeIndex: bestIndex, outOfTrack: false, pointerS };
}
