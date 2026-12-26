export type DropMode = 'swap' | 'join' | 'before' | 'after' | 'new-window' | 'window-before' | 'window-after';
export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}
export interface PanePlace {
  host: string;
  pane: string;
  window: string;
}
export interface DropRow extends PanePlace {
  live: boolean;
  label: string;
  box: Box;
  rowBox?: Box;
  windowBox: Box;
  joinRight: number;
}
interface NewWindowZone {
  host: string;
  box: Box;
}
export interface DropTarget {
  row: DropRow;
  mode: DropMode;
  box: Box;
  label: string;
  insideWindow: boolean;
}

function clipped(box: Box, viewport: Box): Box {
  const left = Math.max(box.left, viewport.left);
  const top = Math.max(box.top, viewport.top);
  return {
    left,
    top,
    width: Math.max(0, Math.min(box.left + box.width, viewport.left + viewport.width) - left),
    height: Math.max(0, Math.min(box.top + box.height, viewport.top + viewport.height) - top),
  };
}

function contains(box: Box, x: number, y: number): boolean {
  return x >= box.left && x < box.left + box.width && y >= box.top && y < box.top + box.height;
}

interface DropCtx {
  source: PanePlace;
  viewport: Box;
  x: number;
  y: number;
  previous: DropTarget | null;
}

interface WinTargetCtx {
  winRows: readonly DropRow[];
  winBox: Box;
  winLabel: string;
}

function pickNewWindowDrop(
  ctx: DropCtx,
  rows: readonly DropRow[],
  newWindowZones: readonly NewWindowZone[],
): DropTarget | null {
  const { source, viewport, x, y } = ctx;
  const zone = newWindowZones.find((z) => z.host === source.host && contains(z.box, x, y));
  if (!zone) return null;
  const sourceRow = rows.find((r) => r.host === source.host && r.pane === source.pane && r.live);
  if (!sourceRow) return null;
  return {
    row: sourceRow,
    mode: 'new-window',
    box: clipped(zone.box, viewport),
    label: 'New window',
    insideWindow: false,
  };
}

function windowDropTarget(win: WinTargetCtx, viewport: Box, mode: 'window-before' | 'window-after'): DropTarget {
  return {
    row: win.winRows[0]!,
    mode,
    box: clipped(win.winBox, viewport),
    label: `${mode === 'window-before' ? 'Before' : 'After'} W${win.winLabel}`,
    insideWindow: false,
  };
}

function leftListMode(rowHit: DropRow, source: PanePlace, y: number, previous: DropTarget | null): 'before' | 'after' {
  const rb = rowHit.rowBox!;
  const midY = rb.top + rb.height / 2;
  const sameRow = previous?.row.pane === rowHit.pane && previous.row.host === source.host;
  if (sameRow && (previous.mode === 'before' || previous.mode === 'window-before') && y < midY + 2) return 'before';
  if (sameRow && (previous.mode === 'after' || previous.mode === 'window-after') && y >= midY - 2) return 'after';
  return y < midY ? 'before' : 'after';
}

function pickLeftListDrop(ctx: DropCtx, win: WinTargetCtx): DropTarget | null {
  const { source, viewport, x, y, previous } = ctx;
  const { winRows, winLabel } = win;
  const rowHit = winRows.find((r) => contains(r.rowBox!, x, y)) ?? winRows[0]!;
  if (rowHit.pane === source.pane) return null;
  const mode = leftListMode(rowHit, source, y, previous);
  const idx = winRows.findIndex((r) => r.pane === rowHit.pane);
  const atOuter = (mode === 'before' && idx === 0) || (mode === 'after' && idx === winRows.length - 1);
  if (rowHit.window !== source.window && atOuter) {
    return windowDropTarget(win, viewport, mode === 'before' ? 'window-before' : 'window-after');
  }
  const paneIdx = rowHit.label.split('.').at(-1) ?? '';
  return {
    row: rowHit,
    mode,
    box: clipped(rowHit.box, viewport),
    label: `${mode === 'before' ? 'Before' : 'After'} W${winLabel}·P${paneIdx}`,
    insideWindow: true,
  };
}

function pickWindowBand(ctx: DropCtx, winHit: DropRow, winBox: Box): 'top' | 'middle' | 'bottom' {
  const { source, y, previous } = ctx;
  const edge = Math.min(8, winBox.height * 0.22);
  const localY = y - winBox.top;
  const sameWin = previous?.row.window === winHit.window && previous.row.host === source.host;
  if (sameWin && previous.mode === 'window-before' && localY < edge + 2) return 'top';
  if (sameWin && previous.mode === 'window-after' && localY >= winBox.height - edge - 2) return 'bottom';
  if (sameWin && previous.insideWindow && localY >= edge - 2 && localY < winBox.height - edge + 2) return 'middle';
  if (localY < edge) return 'top';
  if (localY >= winBox.height - edge) return 'bottom';
  return 'middle';
}

function nearestPaneRow(winRows: readonly DropRow[], x: number): DropRow {
  const exact = winRows.find((r) => x >= r.box.left && x < r.box.left + r.box.width);
  if (exact) return exact;
  return winRows.reduce((best, r) => {
    const dist = (b: Box): number => Math.abs(x - (b.left + b.width / 2));
    return dist(r.box) < dist(best.box) ? r : best;
  }, winRows[0]!);
}

function pickSchematicPaneDrop(ctx: DropCtx, win: WinTargetCtx): DropTarget | null {
  const { source, viewport, x, previous } = ctx;
  const { winRows, winLabel } = win;
  // Inside the window schematic: pick the horizontal pane slot at x (or nearest slot in this window).
  const target = nearestPaneRow(winRows, x);
  if (target.pane === source.pane) return null;

  const midX = target.box.width / 2;
  const localX = x - target.box.left;
  const samePane = previous?.insideWindow && previous.row.pane === target.pane && previous.row.host === target.host;
  let mode: 'before' | 'after' = localX < midX ? 'before' : 'after';
  if (samePane && previous.mode === 'before' && localX < midX + 2) mode = 'before';
  else if (samePane && previous.mode === 'after' && localX >= midX - 2) mode = 'after';
  const paneIdx = target.label.split('.').at(-1) ?? '';
  return {
    row: target,
    mode,
    box: clipped(target.box, viewport),
    label: `${mode === 'before' ? 'Left of' : 'Right of'} W${winLabel}·P${paneIdx}`,
    insideWindow: true,
  };
}

/** When dragging vertically on the left (agent/project columns), behave like a plain vertical list.
 * A narrow sidebar is nothing but that list: its panes are drawn as the rows themselves. */
function overList(rows: readonly DropRow[], x: number): boolean {
  if (!rows.every((r) => r.rowBox)) return false;
  const plain = rows.every((r) => r.box.left === r.rowBox?.left && r.box.width === r.rowBox.width);
  return plain || x < Math.min(...rows.map((r) => r.box.left));
}

type PickDropArgs = [
  source: PanePlace,
  rows: readonly DropRow[],
  viewport: Box,
  x: number,
  y: number,
  previous?: DropTarget | null,
  newWindowZones?: readonly NewWindowZone[],
];

// 2D schematic hit-testing:
// - Windows stack vertically: top/bottom band of a window reorders windows (horizontal bar).
// - Panes sit left-to-right inside each window: left/right half of a pane inserts into that
//   window on that exact side (vertical bar).
export function pickDrop(...args: PickDropArgs): DropTarget | null {
  const [source, rows, viewport, x, y, previous = null, newWindowZones = []] = args;
  if (!contains(viewport, x, y)) return null;
  const ctx: DropCtx = { source, viewport, x, y, previous };
  const newWin = pickNewWindowDrop(ctx, rows, newWindowZones);
  if (newWin) return newWin;

  const hostRows = rows.filter((r) => r.host === source.host && r.live);
  const winHit = hostRows.find((r) => contains(r.windowBox, x, y));
  if (!winHit) return null;

  const winRows = hostRows.filter((r) => r.window === winHit.window);
  const winBox = winHit.windowBox;
  const winLabel = winHit.window.split(':').at(-1) ?? winHit.window;
  const win: WinTargetCtx = { winRows, winBox, winLabel };

  if (overList(winRows, x)) return pickLeftListDrop(ctx, win);

  const band = pickWindowBand(ctx, winHit, winBox);
  if (band !== 'middle') {
    if (winHit.window === source.window && winRows.length <= 1) return null;
    return windowDropTarget(win, viewport, band === 'top' ? 'window-before' : 'window-after');
  }

  return pickSchematicPaneDrop(ctx, win);
}

interface LayoutPane {
  pane: string;
  label: string;
  agent: string;
  proj: string;
}

export interface LayoutWindow {
  key: string;
  index: string;
  panes: LayoutPane[];
}

export interface SimulatedWindow {
  key: string;
  index: string;
  topPx: number;
  heightPx: number;
  isTarget: boolean;
  isNew: boolean;
}

export interface SimulatedPane {
  pane: string;
  paneIndex: number;
  agent: string;
  proj: string;
  leftPct: number;
  widthPct: number;
  topPx: number;
  heightPx: number;
  multi: boolean;
  isSource: boolean;
}

interface WorkingWindow {
  key: string;
  index: string;
  panes: LayoutPane[];
  isNew: boolean;
}

interface ExtractedPane {
  pane: LayoutPane;
  sourceWinKey: string;
  sourceWinIndex: string;
  wasSolePane: boolean;
}

function extractSourcePane(windows: WorkingWindow[], sourcePane: string): ExtractedPane | null {
  for (let i = 0; i < windows.length; i++) {
    const win = windows[i]!;
    const idx = win.panes.findIndex((p) => p.pane === sourcePane);
    if (idx < 0) continue;
    const wasSolePane = win.panes.length === 1;
    const pane = win.panes.splice(idx, 1)[0]!;
    if (win.panes.length === 0) windows.splice(i, 1);
    return { pane, sourceWinKey: win.key, sourceWinIndex: win.index, wasSolePane };
  }
  return null;
}

function insertWindowDrop(
  windows: WorkingWindow[],
  extracted: ExtractedPane,
  sourcePane: string,
  preview: DropTarget,
): string {
  const destIdx = windows.findIndex((w) => w.key === preview.row.window);
  // Reordering an existing 1-pane window keeps its own key/label (not "+W").
  const key = extracted.wasSolePane ? extracted.sourceWinKey : `__new__:${sourcePane}`;
  const movedWin: WorkingWindow = {
    key,
    index: extracted.wasSolePane ? extracted.sourceWinIndex : '+',
    panes: [extracted.pane],
    isNew: !extracted.wasSolePane,
  };
  if (destIdx >= 0) windows.splice(destIdx + (preview.mode === 'window-after' ? 1 : 0), 0, movedWin);
  else windows.push(movedWin);
  return key;
}

function insertPaneDrop(windows: WorkingWindow[], moving: LayoutPane, preview: DropTarget): string {
  const destWin = windows.find((w) => w.key === preview.row.window);
  if (!destWin) return '';
  const pIdx = destWin.panes.findIndex((p) => p.pane === preview.row.pane);
  const insertAt = pIdx >= 0 ? pIdx + (preview.mode === 'after' ? 1 : 0) : destWin.panes.length;
  destWin.panes.splice(insertAt, 0, moving);
  return destWin.key;
}

function applyDropPreview(windows: WorkingWindow[], sourcePane: string, preview: DropTarget): string {
  const extracted = extractSourcePane(windows, sourcePane);
  if (!extracted) return '';
  if (preview.mode === 'new-window') {
    const key = `__new__:${sourcePane}`;
    windows.push({ key, index: '+', panes: [extracted.pane], isNew: true });
    return key;
  }
  if (preview.mode === 'window-before' || preview.mode === 'window-after') {
    return insertWindowDrop(windows, extracted, sourcePane, preview);
  }
  return insertPaneDrop(windows, extracted.pane, preview);
}

function buildSimulatedPanes(
  win: WorkingWindow,
  geom: { cursorY: number; heightPx: number; count: number },
  sourcePane: string,
  outPanes: SimulatedPane[],
): void {
  const { cursorY, heightPx, count } = geom;
  const widthPct = 100 / count;
  win.panes.forEach((p, i) => {
    outPanes.push({
      pane: p.pane,
      paneIndex: i,
      agent: p.agent,
      proj: p.proj,
      leftPct: i * widthPct,
      widthPct,
      topPx: cursorY,
      heightPx,
      multi: count > 1,
      isSource: p.pane === sourcePane,
    });
  });
}

function cloneWindows(windows: readonly LayoutWindow[]): WorkingWindow[] {
  return windows.map((w) => ({ key: w.key, index: w.index, panes: [...w.panes], isNew: false }));
}

/** Computes the resulting window/pane schematic boxes if `sourcePane` were dropped at `preview`. */
export function simulateLayout(
  windows: readonly LayoutWindow[],
  sourcePane: string,
  preview: DropTarget | null,
  rowHeight: number,
): { windows: SimulatedWindow[]; panes: SimulatedPane[] } {
  const cloned = cloneWindows(windows);
  const targetWinKey = preview && preview.mode !== 'swap' ? applyDropPreview(cloned, sourcePane, preview) : '';
  const outWindows: SimulatedWindow[] = [];
  const outPanes: SimulatedPane[] = [];
  let cursorY = 0;
  for (const win of cloned) {
    const count = Math.max(1, win.panes.length);
    const heightPx = count * rowHeight;
    outWindows.push({
      key: win.key,
      index: win.index,
      topPx: cursorY,
      heightPx,
      isTarget: win.key === targetWinKey,
      isNew: win.isNew,
    });
    buildSimulatedPanes(win, { cursorY, heightPx, count }, sourcePane, outPanes);
    cursorY += heightPx;
  }
  return { windows: outWindows, panes: outPanes };
}
