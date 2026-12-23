// Pure snapshot/preedit/diff rendering helpers for SnapshotView.
import type { GhosttyCell, GhosttyTerminal } from 'ghostty-web';
import type { Cell } from './protocol';
import { cellWidth, graphemes, trimTrailingSpaces } from './ansi';
import type { LinkSpan, ScreenRow } from './links';
import { hexColor } from './terminal-palette';

export const FONT = 'Inconsolata Nerd Font Mono';
// The icon face is large, so it is fetched the first time a screen shows an icon (see app.css).
const ICON = /[\uE000-\uE09F\uE0D8-\uF8FF\u{F0000}-\u{10FFFF}]/u;
let iconsAsked = false;
export function askForIcons(text: string): void {
  if (iconsAsked || !ICON.test(text)) return;
  iconsAsked = true;
  for (const weight of ['400', '700'])
    document.fonts.load(`${weight} 14px "${FONT}"`, '\uF000').catch(() => {
      iconsAsked = false;
    });
}
export const FONT_STACK = `"${FONT}", "Noto Sans Symbols 2", monospace`;
const ANSI = /\x1b\[[0-?]*[ -/]*[@-~]|\x1b[@-_]/g;
export const strip = (s: string): string => s.replace(ANSI, '');
const RULE = /^[\s─━═┄┈╌—_-]{8,}$/;
const compact = (line: string): string =>
  RULE.test(strip(line)) ? line.replace(/[─━═┄┈╌—_ -]{8,}/g, '─'.repeat(12)) : line;
const widthBound = (line: string): number =>
  Array.from(strip(line)).reduce((n, c) => n + ((c.codePointAt(0) ?? 0) < 128 ? 1 : 2), 0);
// A new frame repaints only the rows that changed. Periodically repaint the
// whole canvas during long active streams as insurance against partial drift.
const REPAINT = 15_000;
export type Caret = Cell & { visible: boolean };
/** What the canvas currently shows: a window into one frame's cells. */
export interface Painted {
  x: number;
  y: number;
  cols: number;
  rows: number;
  width: number;
  cells: readonly GhosttyCell[];
  graphemes: ReadonlyMap<number, string>;
  caret: Caret;
  full: number;
}
const sameCell = (a: GhosttyCell | undefined, b: GhosttyCell | undefined): boolean =>
  a !== undefined &&
  b !== undefined &&
  a.codepoint === b.codepoint &&
  a.flags === b.flags &&
  a.width === b.width &&
  a.grapheme_len === b.grapheme_len &&
  a.fg_r === b.fg_r &&
  a.fg_g === b.fg_g &&
  a.fg_b === b.fg_b &&
  a.bg_r === b.bg_r &&
  a.bg_g === b.bg_g &&
  a.bg_b === b.bg_b;

export interface PreeditCell {
  text: string;
  at: number;
  width: number;
  underlined: boolean;
}
export interface DrawWindow {
  x: number;
  y: number;
  cols: number;
  rows: number;
}
export function prepareSnapshotPayload(text: string, cols: number, reflow: boolean): { rows: number; payload: string } {
  if (reflow) {
    const lines = text.split('\n').map((l) => compact(trimTrailingSpaces(l)));
    const rows = lines.reduce((n, l) => n + Math.ceil(widthBound(l) / cols) + 1, 0);
    return { rows, payload: lines.join('\r\n') };
  }
  let rows = 1;
  for (let i = text.indexOf('\n'); i !== -1; i = text.indexOf('\n', i + 1)) rows++;
  return { rows, payload: text.replaceAll('\n', '\r\n') };
}
function copyCell(dst: GhosttyCell | undefined, c: GhosttyCell): GhosttyCell {
  if (!dst) {
    return {
      codepoint: c.codepoint,
      fg_r: c.fg_r,
      fg_g: c.fg_g,
      fg_b: c.fg_b,
      bg_r: c.bg_r,
      bg_g: c.bg_g,
      bg_b: c.bg_b,
      flags: c.flags,
      width: c.width,
      hyperlink_id: c.hyperlink_id,
      grapheme_len: c.grapheme_len,
    };
  }
  dst.codepoint = c.codepoint;
  dst.fg_r = c.fg_r;
  dst.fg_g = c.fg_g;
  dst.fg_b = c.fg_b;
  dst.bg_r = c.bg_r;
  dst.bg_g = c.bg_g;
  dst.bg_b = c.bg_b;
  dst.flags = c.flags;
  dst.width = c.width;
  dst.hyperlink_id = c.hyperlink_id;
  dst.grapheme_len = c.grapheme_len;
  return dst;
}
export function snapshotCells(
  buffer: GhosttyTerminal,
  rows: number,
  cols: number,
  pool?: { cells: GhosttyCell[]; graphemes: Map<number, string> },
): { cells: GhosttyCell[]; graphemes: Map<number, string> } {
  // ghostty-web's getViewport() returns a reused internal cellPool mutated in place on the
  // next frame; snapshot each cell into a double-buffered pool so draw() can diff with zero allocs.
  const raw = buffer.getViewport();
  const count = Math.min(raw.length, rows * cols);
  const cells = pool?.cells ?? new Array<GhosttyCell>(count);
  cells.length = count;
  const graphemes = pool?.graphemes ?? new Map<number, string>();
  graphemes.clear();
  for (let i = 0; i < count; i++) {
    const c = raw[i]!;
    cells[i] = copyCell(cells[i], c);
    if (c.grapheme_len > 0) graphemes.set(i, buffer.getGraphemeString(Math.floor(i / cols), i % cols));
  }
  return { cells, graphemes };
}
export function cellChar(cell: GhosttyCell | undefined): string {
  const point = cell?.codepoint ?? 0;
  if (point <= 32) return ' ';
  return point < 0xd800 || (point >= 0xe000 && point <= 0x10ffff) ? String.fromCodePoint(point) : '\ufffd';
}
function extendLinkRun(runs: LinkSpan[], run: LinkSpan | null, row: number, col: number): LinkSpan {
  if (run) {
    run.to = col + 1;
    return run;
  }
  const next = { row, from: col, to: col + 1 };
  runs.push(next);
  return next;
}
export function scanLinkRow(
  cells: readonly GhosttyCell[],
  row: number,
  cols: number,
): { screenRow: ScreenRow; runs: LinkSpan[] } {
  let text = '',
    run: LinkSpan | null = null;
  const at: number[] = [],
    runs: LinkSpan[] = [];
  const base = row * cols;
  for (let col = 0; col < cols; col++) {
    const cell = cells[base + col];
    // The second cell of a wide character belongs to the first.
    if (col > 0 && cell?.width === 0 && cells[base + col - 1]?.width === 2) {
      if (run) run.to = col + 1;
      continue;
    }
    // The terminal marks linked cells but does not say where they lead.
    run = cell?.hyperlink_id ? extendLinkRun(runs, run, row, col) : null;
    const char = cellChar(cell);
    text += char;
    if (char.length === 2) at.push(col);
    at.push(col);
  }
  return { screenRow: { text, cols: at }, runs };
}
function layoutPreeditCells(sent: string, composing: string, room: number): { cells: PreeditCell[]; used: number } {
  const cells: PreeditCell[] = [];
  let used = 0;
  for (const [text, underlined] of [
    [sent, false],
    [composing, true],
  ] as const) {
    for (const grapheme of graphemes(text)) {
      const width = cellWidth(grapheme);
      if (used + width > room) return { cells, used }; // the rest would wrap; the echo will show it
      cells.push({ text: grapheme, at: used, width, underlined });
      used += width;
    }
  }
  return { cells, used };
}
export function resolvePreeditLayout(
  sent: string,
  composing: string,
  cursor: { x: number; y: number },
  size: { cols: number; rows: number },
): { cells: PreeditCell[]; used: number; x: number; y: number; room: number } {
  const { cols, rows } = size;
  let x = cursor.x,
    y = cursor.y,
    room = cols - x;
  let laid = layoutPreeditCells(sent, composing, room);
  if (!laid.cells.length && cols >= 2) {
    if (y + 1 < rows) {
      x = 0;
      y += 1;
    } else {
      x = Math.max(0, cols - 2);
    }
    room = cols - x;
    laid = layoutPreeditCells(sent, composing, room);
  }
  return { ...laid, x, y, room };
}
const CELL_INVERSE = 16;

function isIsolatedInverse(cells: readonly GhosttyCell[], base: number, x: number, cols: number): boolean {
  const cell = cells[base + x];
  if (!cell || (cell.flags & CELL_INVERSE) === 0 || cell.width < 1) return false;
  const left = x > 0 ? cells[base + x - 1] : undefined;
  const right = x + cell.width < cols ? cells[base + x + cell.width] : undefined;
  return ((left?.flags ?? 0) & CELL_INVERSE) === 0 && ((right?.flags ?? 0) & CELL_INVERSE) === 0;
}

export function findFakeCursor(
  cells: readonly GhosttyCell[],
  cols: number,
  rows: number,
): { x: number; y: number } | null {
  for (let y = rows - 1; y >= 0; y--) {
    const base = y * cols;
    for (let x = cols - 1; x >= 0; x--) {
      if (isIsolatedInverse(cells, base, x, cols)) return { x, y };
    }
  }
  return null;
}

/** The program's background beside the caret, or 0 for the terminal's own. */
export function preeditBackground(cells: readonly GhosttyCell[], cols: number, x: number, y: number): number {
  const ref = x > 0 ? cells[y * cols + x - 1] : cells[y * cols + x];
  if (ref && (ref.flags & CELL_INVERSE) === 0 && (ref.bg_r || ref.bg_g || ref.bg_b)) {
    return (ref.bg_r << 16) | (ref.bg_g << 8) | ref.bg_b;
  }
  return 0;
}

function drawPreeditCells(
  context: CanvasRenderingContext2D,
  cells: readonly PreeditCell[],
  metrics: { width: number; baseline: number },
): void {
  for (const cell of cells) {
    context.fillText(cell.text, cell.at * metrics.width, metrics.baseline);
    if (!cell.underlined) continue;
    context.beginPath();
    context.moveTo(cell.at * metrics.width, metrics.baseline + 2);
    context.lineTo((cell.at + cell.width) * metrics.width, metrics.baseline + 2);
    context.stroke();
  }
}

export function paintPreedit(
  context: CanvasRenderingContext2D,
  opts: {
    cells: readonly PreeditCell[];
    used: number;
    span: number;
    metrics: { width: number; height: number; baseline: number };
    ratio: number;
    background: number;
    ink: number;
    fontSize: number;
  },
): void {
  const { cells, used, span, metrics, ratio, background, ink, fontSize } = opts;
  // Same font, baseline, underline and caret bar as the renderer, so committed
  // text does not shift when the echoed frame replaces this overlay.
  context.scale(ratio, ratio);
  context.textBaseline = 'alphabetic';
  context.textAlign = 'left';
  context.fillStyle = hexColor(background);
  context.fillRect(0, 0, span * metrics.width, metrics.height);
  context.font = `${fontSize}px ${FONT_STACK}`;
  context.fillStyle = hexColor(ink);
  context.strokeStyle = hexColor(ink);
  context.lineWidth = 1;
  drawPreeditCells(context, cells, metrics);
  if (used < span) {
    context.fillStyle = hexColor(ink);
    context.fillRect(used * metrics.width, 0, Math.max(2, Math.floor(metrics.width * 0.15)), metrics.height);
  }
}

export function canReusePainted(
  old: Painted | null,
  win: DrawWindow,
  ctx: { frameCols: number; now: number; canvas: HTMLCanvasElement },
): old is Painted {
  return (
    old !== null &&
    old.x === win.x &&
    old.y === win.y &&
    old.cols === win.cols &&
    old.rows === win.rows &&
    old.width === ctx.frameCols &&
    ctx.now - old.full < REPAINT &&
    Number.isInteger(ctx.canvas.width / win.cols) &&
    Number.isInteger(ctx.canvas.height / win.rows)
  );
}
interface FrameDiff {
  win: DrawWindow;
  frameCols: number;
  cells: readonly GhosttyCell[];
  graphemes: ReadonlyMap<number, string>;
  caret: Caret;
}
function rowChanged(shown: Painted, frame: FrameDiff, caretMoved: boolean, row: number): boolean {
  const { win, frameCols, cells, graphemes, caret } = frame;
  const caretOnRow = (caret.visible && row === caret.y) || (shown.caret.visible && row === shown.caret.y);
  if (caretMoved && caretOnRow) return true;
  for (let i = (win.y + row) * frameCols + win.x, end = i + win.cols; i < end; i++) {
    if (!sameCell(cells[i], shown.cells[i]) || graphemes.get(i) !== shown.graphemes.get(i)) return true;
  }
  return false;
}
export function changedStrips(shown: Painted, frame: FrameDiff): boolean[] {
  const { win, caret } = frame;
  const caretMoved =
    shown.caret.visible !== caret.visible ||
    (caret.visible && (shown.caret.x !== caret.x || shown.caret.y !== caret.y));
  const strips = Array.from({ length: win.rows }, () => false);
  for (let row = 0; row < win.rows; row++) {
    if (!rowChanged(shown, frame, caretMoved, row)) continue;
    strips[row] = true;
    if (row > 0) strips[row - 1] = true;
  }
  return strips;
}
function isRowBlank(cells: readonly GhosttyCell[], win: DrawWindow, frameCols: number, row: number): boolean {
  for (let i = (win.y + row) * frameCols + win.x, end = i + win.cols; i < end; i++) {
    const cell = cells[i];
    if (cell && ((cell.codepoint !== 0 && cell.codepoint !== 32) || cell.grapheme_len > 0)) return false;
  }
  return true;
}
export function paintClippedStrips(
  context: CanvasRenderingContext2D,
  opts: {
    strips: readonly boolean[];
    win: DrawWindow;
    frameCols: number;
    cells: readonly GhosttyCell[];
    metrics: { width: number; height: number };
    paint: (first: number, last: number) => void;
  },
): void {
  const { strips, win, frameCols, cells, metrics, paint } = opts;
  // The renderer also repaints the rows around a dirty one. Clipping each run
  // of strips keeps that from erasing overhang it does not redraw. One
  // rectangle per pass: text rasterizes differently under a multi-rectangle clip.
  const span = win.cols * metrics.width;
  for (let first = 0; first < win.rows; first++) {
    if (!strips[first]) continue;
    let last = first;
    // Ink of the row below a run can reach into it (accents, brackets, CJK), yet
    // Blink skips glyphs whose outline misses the clip. A run therefore ends only
    // where the next row has no ink at all, or at the bottom of the window.
    while (last + 1 < win.rows && (strips[last + 1] || !isRowBlank(cells, win, frameCols, last + 1))) last++;
    context.save();
    context.beginPath();
    context.rect(0, first * metrics.height, span, (last - first + 1) * metrics.height);
    context.clip();
    try {
      paint(first, last);
    } finally {
      context.restore();
    }
    first = last;
  }
}
