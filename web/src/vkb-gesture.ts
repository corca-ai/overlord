import type { Direction } from './direction-pad';

const BASE_KEY_HEIGHT = 41;
const SWIPE_UP_ON = 16;
const SWIPE_UP_OFF = 12;
const SWIPE_UP_STEP = 32;
const SWIPE_UP_CANCEL_X = 28;
const SWIPE_UP_CANCEL_SLOPE = 0.85; // ~40 deg off vertical
const SWIPE_DOWN_HIDE = 38;
const SCROLL_THRESHOLD = 26;
const SPACE_DEAD_ZONE = 12;
const CARDINAL_CONE_RATIO = 1.6; // ~32 deg around horizontal/vertical axes
const SWIPE_STEP_PX = 36;

const keyScale = (keyHeight: number): number => Math.max(1, keyHeight / BASE_KEY_HEIGHT);

/** Returns whether a vertical drag from `startY` to `currentY` selects the shifted key. */
export function swipeUpShift(
  startY: number,
  currentY: number,
  wasShifted: boolean,
  keyHeight = BASE_KEY_HEIGHT,
): boolean {
  const s = keyScale(keyHeight);
  const up = startY - currentY;
  return wasShifted ? up >= SWIPE_UP_OFF * s : up >= SWIPE_UP_ON * s;
}

/** Returns whether a downward flick from `startY` to `currentY` selects the first stacked key. */
export function swipeDownFirst(
  startY: number,
  currentY: number,
  wasDown: boolean,
  keyHeight = BASE_KEY_HEIGHT,
): boolean {
  const s = keyScale(keyHeight);
  const down = currentY - startY;
  return wasDown ? down >= SWIPE_UP_OFF * s : down >= SWIPE_UP_ON * s;
}

/** Decides whether a drag on the keyboard locks into horizontal paging, upward Shift, or downward hide. */
export function middleDragAxis(
  dx: number,
  dy: number,
  keyHeight = BASE_KEY_HEIGHT,
): 'horizontal' | 'up' | 'down' | null {
  const s = keyScale(keyHeight);
  if (Math.abs(dx) >= SCROLL_THRESHOLD * s && Math.abs(dx) > Math.abs(dy) * 1.5) return 'horizontal';
  if (-dy >= SWIPE_UP_ON * s) return 'up';
  if (dy >= SWIPE_DOWN_HIDE * s && dy > Math.abs(dx) * 1.5) return 'down';
  return null;
}

/** Hard-clamped visual drag offset constrained to at most one adjacent stop (no bounce). */
export function boundedDragOffset(startIndex: number, dx: number, snaps: readonly number[]): number {
  const last = snaps.length - 1;
  const raw = (snaps[startIndex] ?? 0) - dx;
  const minStop = snaps[Math.max(0, startIndex - 1)] ?? 0;
  const maxStop = snaps[Math.min(last, startIndex + 1)] ?? 0;
  return Math.max(minStop, Math.min(maxStop, raw));
}

/** Strictly steps at most one stop per horizontal swipe gesture across `count` stops. */
export function stepSnapIndex(startIndex: number, dx: number, count = 2): number {
  const last = Math.max(0, count - 1);
  if (dx <= -SWIPE_STEP_PX) return Math.min(last, startIndex + 1);
  if (dx >= SWIPE_STEP_PX) return Math.max(0, startIndex - 1);
  return startIndex;
}

/** Selects an option from a vertically stacked swipe-up picker (bottom=0, upward=higher) by upward distance. */
export function pickVerticalAltIndex(
  startY: number,
  currentY: number,
  count: number,
  keyHeight = BASE_KEY_HEIGHT,
): number {
  if (count <= 1) return 0;
  const s = keyScale(keyHeight);
  const up = startY - currentY;
  const idx = Math.floor((up - SWIPE_UP_ON * s) / (SWIPE_UP_STEP * s));
  return Math.max(0, Math.min(count - 1, idx));
}

/** Returns true when horizontal movement or upward overshoot past the top of the stack cancels the key input.
 *  When dragging vertically, requires exceeding a lateral angle threshold (~40 deg off vertical)
 *  so slight horizontal drift during a tall swipe does not cancel the key. */
export function swipeUpCancelled(dx: number, dy = 0, keyHeight = BASE_KEY_HEIGHT, stackCount = 0): boolean {
  const s = keyScale(keyHeight);
  if (stackCount > 0 && -dy >= (SWIPE_UP_ON + (stackCount + 0.9) * SWIPE_UP_STEP) * s) return true;
  const absX = Math.abs(dx);
  if (absX < SWIPE_UP_CANCEL_X * s) return false;
  if (dy !== 0) return absX >= Math.abs(dy) * SWIPE_UP_CANCEL_SLOPE;
  return true;
}

function matchesDirection(dir: Direction, dx: number, dy: number): boolean {
  switch (dir) {
    case 'Up':
      return dy < 0;
    case 'Down':
      return dy > 0;
    case 'Left':
      return dx < 0;
    case 'Right':
      return dx > 0;
  }
}

function dominantDirection(dx: number, dy: number): Direction {
  if (Math.abs(dx) > Math.abs(dy)) return dx < 0 ? 'Left' : 'Right';
  return dy < 0 ? 'Up' : 'Down';
}

/** Resolves a 4-way cardinal direction from a drag vector with optional initial cone ratio and 1.2x hysteresis. */
export function resolveDirection(
  dx: number,
  dy: number,
  previous: Direction | null,
  { deadZone, coneRatio = 0 }: { deadZone: number; coneRatio?: number },
): Direction | null {
  if (Math.hypot(dx, dy) < deadZone) return null;
  const x = Math.abs(dx);
  const y = Math.abs(dy);
  if (coneRatio > 0 && !previous && Math.max(x, y) < Math.min(x, y) * coneRatio) return null;
  if (previous && Math.max(x, y) < Math.min(x, y) * 1.2 && matchesDirection(previous, dx, dy)) {
    return previous;
  }
  return dominantDirection(dx, dy);
}

/** Resolves a 4-way arrow direction from a drag on the TrackPoint nub/ghvb area,
 *  requiring cardinal alignment (~32 deg cone) to engage from neutral and hysteresis once active. */
export function spaceDirection(
  dx: number,
  dy: number,
  previous: Direction | null,
  deadZone = SPACE_DEAD_ZONE,
): Direction | null {
  return resolveDirection(dx, dy, previous, { deadZone, coneRatio: CARDINAL_CONE_RATIO });
}
