const SPLIT_KEY = 'overlord:side-width';
const RIGHT_SPLIT_KEY = 'overlord:right-pct';
export const DEFAULT_SIDE_WIDTH = 440;
export const RAIL_SIDE_WIDTH = 40;
export const DEFAULT_RIGHT_PCT = 50;
const COMPACT_MIN_WIDTH = 110;
const MIN_STAGE_WIDTH = 320;
const MAX_SIDE_WIDTH = 760;
const MIN_RIGHT_PCT = 25;
const MAX_RIGHT_PCT = 75;
const MIN_RIGHT_PX = 260;
const MIN_TERM_PX = 260;

export type SideMode = 'full' | 'compact' | 'rail';

function readStoredNumber(key: string): number | null {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return null;
    const n = Number(raw);
    return Number.isFinite(n) ? n : null;
  } catch {
    return null;
  }
}

function writeStoredNumber(key: string, value: number | null): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, String(value));
  } catch {
    /* localStorage unavailable */
  }
}

function beginSplitDrag(node: HTMLElement, e: PointerEvent, onMoveClientX: (clientX: number) => void): number | null {
  if (e.button !== 0) return null;
  e.preventDefault();
  node.setPointerCapture(e.pointerId);
  document.body.classList.add('split-resizing');
  onMoveClientX(e.clientX);
  return e.pointerId;
}

function attachHorizontalSplitHandle(
  node: HTMLElement,
  onMoveClientX: (clientX: number) => void,
): { destroy: () => void } {
  const ctrl = new AbortController();
  const { signal } = ctrl;
  let activeId: number | null = null;
  const stop = (e: PointerEvent): void => {
    if (activeId !== e.pointerId) return;
    activeId = null;
    document.body.classList.remove('split-resizing');
  };
  const onDown = (e: PointerEvent): void => {
    activeId = beginSplitDrag(node, e, onMoveClientX) ?? activeId;
  };
  const onMove = (e: PointerEvent): void => {
    if (activeId === e.pointerId) onMoveClientX(e.clientX);
  };
  node.addEventListener('pointerdown', onDown, { signal });
  node.addEventListener('pointermove', onMove, { signal });
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture'] as const) {
    node.addEventListener(type, stop, { signal });
  }
  return {
    destroy() {
      ctrl.abort();
      document.body.classList.remove('split-resizing');
    },
  };
}

/** Classifies desktop sidebar width into full, compact (icon + dir/branch), or icon-only rail. */
export function sidebarMode(width: number | null, wide: boolean): SideMode {
  if (!wide || width === null) return 'full';
  if (width < COMPACT_MIN_WIDTH) return 'rail';
  if (width < 260) return 'compact';
  return 'full';
}

/** Clamps the desktop left-pane width, snapping cleanly to the fixed narrow icon rail below 110px. */
export function clampSideWidth(width: number, viewportWidth: number): number {
  if (!Number.isFinite(width)) return DEFAULT_SIDE_WIDTH;
  if (width < COMPACT_MIN_WIDTH) return RAIL_SIDE_WIDTH;
  const maxByViewport = Math.max(
    COMPACT_MIN_WIDTH,
    Math.min(MAX_SIDE_WIDTH, Math.round(viewportWidth - MIN_STAGE_WIDTH)),
  );
  return Math.round(Math.min(maxByViewport, width));
}

export function loadSideWidth(): number | null {
  const n = readStoredNumber(SPLIT_KEY);
  return n !== null && n >= RAIL_SIDE_WIDTH ? Math.round(n) : null;
}

export function saveSideWidth(width: number | null): void {
  writeStoredNumber(SPLIT_KEY, width === null ? null : Math.round(width));
}

/** Attaches pointer-capture horizontal resize handling to the desktop split handle. */
export function attachSplitHandle(node: HTMLElement, onWidth: (width: number) => void): { destroy: () => void } {
  return attachHorizontalSplitHandle(node, (clientX) => {
    const next = clampSideWidth(clientX, window.innerWidth);
    onWidth(next);
    saveSideWidth(next);
  });
}

/** Clamps the desktop right side-panel width percentage while keeping both panes usable. */
export function clampRightPct(pct: number, containerWidth: number): number {
  if (!Number.isFinite(pct)) return DEFAULT_RIGHT_PCT;
  const minPct = containerWidth > 0 ? Math.max(MIN_RIGHT_PCT, (MIN_RIGHT_PX / containerWidth) * 100) : MIN_RIGHT_PCT;
  const maxPct =
    containerWidth > 0
      ? Math.min(MAX_RIGHT_PCT, ((containerWidth - MIN_TERM_PX) / containerWidth) * 100)
      : MAX_RIGHT_PCT;
  if (minPct >= maxPct) return DEFAULT_RIGHT_PCT;
  return Math.round(Math.max(minPct, Math.min(maxPct, pct)) * 10) / 10;
}

export function loadRightPct(): number {
  const n = readStoredNumber(RIGHT_SPLIT_KEY);
  return n !== null && n >= MIN_RIGHT_PCT && n <= MAX_RIGHT_PCT ? n : DEFAULT_RIGHT_PCT;
}

export function saveRightPct(pct: number | null): void {
  writeStoredNumber(RIGHT_SPLIT_KEY, pct);
}

/** Attaches pointer-capture horizontal resize handling to the desktop right side-panel divider. */
export function attachRightSplitHandle(node: HTMLElement, onPct: (pct: number) => void): { destroy: () => void } {
  return attachHorizontalSplitHandle(node, (clientX) => {
    const rect = node.parentElement?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return;
    const next = clampRightPct(((rect.right - clientX) / rect.width) * 100, rect.width);
    onPct(next);
    saveRightPct(next);
  });
}
