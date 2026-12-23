// Ghostty owns VT/SGR, Unicode, wrapping and glyph rendering. This is only a
// snapshot/viewport adapter; native keyboard/IME input lives in terminal-input.ts.
import { Ghostty, CanvasRenderer } from 'ghostty-web';
import type { GhosttyCell, GhosttyTerminal } from 'ghostty-web';
import type { Cell, Size, Snapshot } from './protocol';
import { findLinks, hyperlinkRows, hyperlinkSpans, linkAt } from './links';
import type { Link, LinkSpan, ScreenRow } from './links';
import type { Grid } from './selection';
import {
  FONT,
  FONT_STACK,
  canReusePainted,
  changedStrips,
  findFakeCursor,
  paintClippedStrips,
  paintPreedit,
  preeditBackground,
  prepareSnapshotPayload,
  resolvePreeditLayout,
  scanLinkRow,
  askForIcons,
  snapshotCells,
  strip,
  type Caret,
  type DrawWindow,
  type Painted,
  type PreeditCell,
} from './terminal-render';
import { paintedCells, preeditColors, rendererTheme, terminalConfig, type TerminalTheme } from './terminal-palette';
import { onTerminalTheme, terminalTheme } from './theme';
export { strip };
const fontReady = Promise.all(
  [
    ...['400', '700'].map((weight) => document.fonts.load(`${weight} 14px "${FONT}"`)),
    document.fonts.load('400 14px "Noto Sans Symbols 2"', '⏵⏺'),
  ].map((request) =>
    request.catch((e: unknown) => {
      console.warn('Terminal font unavailable; using fallback', e);
    }),
  ),
);
const [engine] = await Promise.all([Ghostty.load(), fontReady]);
const within = (n: number, count: number): number => Math.max(0, Math.min(count - 1, n));
interface ViewInit {
  fontSize?: number;
  lineHeight?: number;
  focused?: boolean;
}
export function createView(
  box: HTMLElement,
  root: HTMLElement,
  canvas: HTMLCanvasElement,
  init?: ViewInit,
): SnapshotView {
  return new SnapshotView(engine, { box, root, canvas }, init);
}
export class SnapshotView {
  private readonly ghostty: Ghostty;
  private readonly box: HTMLElement;
  private readonly root: HTMLElement;
  readonly canvas: HTMLCanvasElement;
  readonly renderer: CanvasRenderer;
  private frame = 0;
  private scale = 1;
  private buffer: GhosttyTerminal | null = null;
  private bufCols = 0;
  private bufRows = 0;
  private cells: GhosttyCell[] = [];
  private graphemes: ReadonlyMap<number, string> = new Map();
  private poolA = { cells: [] as GhosttyCell[], graphemes: new Map<number, string>() };
  private poolB = { cells: [] as GhosttyCell[], graphemes: new Map<number, string>() };
  private lastText = '';
  private lastCols = 0;
  private lastReflow = false;
  private painted: Painted | null = null;
  private overlay: HTMLCanvasElement | null = null;
  private found: Link[] | null = null; // links of the rendered frame, once asked for
  private rows = 0;
  private cols = 0;
  private physical: Snapshot | null = null;
  private focused = true;
  private pad = { left: 0, right: 0, top: 0, bottom: 0, w: -1, h: -1 };
  private lastRootW = '';
  private lastRootH = '';
  private lastTransform = '';
  private lastCanvasLeft = '';
  private lastCanvasTop = '';
  private fontSize = 12;
  private lineHeight = 1;
  private theme = terminalTheme();
  private stopTheme: () => void = () => undefined;
  // Default colors are baked into the WASM cells, so a new theme needs the frame written again.
  private readonly retheme = (theme: TerminalTheme): void => {
    this.theme = theme;
    this.renderer.setTheme(rendererTheme(theme));
    this.buffer?.free();
    this.buffer = null;
    if (!this.physical) return;
    this.writeSnapshot(this.physical, this.lastCols, this.lastReflow);
    this.painted = null;
    this.draw();
  };
  private readonly scroll = (): void => {
    if (!this.frame)
      this.frame = requestAnimationFrame(() => {
        this.frame = 0;
        this.draw(false);
      });
  };
  // A hidden page may lose its canvas backing store; never trust it afterwards.
  private readonly invalidate = (): void => {
    this.painted = null;
    this.pad.w = -1;
  };
  private readonly restored = (): void => {
    this.painted = null;
    this.pad.w = -1;
    this.draw();
  };
  private padding(): { left: number; right: number; top: number; bottom: number } {
    const { box, pad } = this;
    if (pad.w !== box.clientWidth || pad.h !== box.clientHeight) {
      const css = getComputedStyle(box);
      pad.left = parseFloat(css.paddingLeft) || 0;
      pad.right = parseFloat(css.paddingRight) || 0;
      pad.top = parseFloat(css.paddingTop) || 0;
      pad.bottom = parseFloat(css.paddingBottom) || 0;
      pad.w = box.clientWidth;
      pad.h = box.clientHeight;
    }
    return pad;
  }
  constructor(
    ghostty: Ghostty,
    dom: { box: HTMLElement; root: HTMLElement; canvas: HTMLCanvasElement },
    init?: ViewInit,
  ) {
    this.ghostty = ghostty;
    this.box = dom.box;
    this.root = dom.root;
    this.canvas = dom.canvas;
    if (init?.fontSize !== undefined) this.fontSize = Math.round(Math.max(9, Math.min(22, init.fontSize)));
    if (init?.lineHeight !== undefined)
      this.lineHeight = Math.round(Math.max(1, Math.min(1.8, init.lineHeight)) * 10) / 10;
    if (init?.focused !== undefined) this.focused = init.focused;
    this.renderer = new CanvasRenderer(dom.canvas, {
      fontSize: this.fontSize,
      fontFamily: FONT_STACK,
      theme: rendererTheme(this.theme),
      cursorBlink: false,
      cursorStyle: 'bar',
    });
    this.applyLineHeight();
    this.stopTheme = onTerminalTheme(this.retheme);
    dom.box.addEventListener('scroll', this.scroll, { passive: true });
    document.addEventListener('visibilitychange', this.invalidate);
    window.addEventListener('pageshow', this.invalidate);
    dom.canvas.addEventListener('contextlost', this.invalidate);
    dom.canvas.addEventListener('contextrestored', this.restored);
    document.fonts.addEventListener('loadingdone', this.restored);
  }
  private applyLineHeight(): void {
    if (this.lineHeight <= 1) return;
    const holder = this.renderer as unknown as { metrics?: { width: number; height: number; baseline: number } };
    const metrics = holder.metrics;
    if (!metrics) return;
    const extra = Math.round(metrics.height * (this.lineHeight - 1));
    metrics.height += extra;
    metrics.baseline += Math.floor(extra / 2);
  }
  setTypography(fontSize: number, lineHeight: number): void {
    const nextSize = Math.round(Math.max(9, Math.min(22, fontSize)));
    const nextLine = Math.round(Math.max(1, Math.min(1.8, lineHeight)) * 10) / 10;
    if (nextSize === this.fontSize && nextLine === this.lineHeight) return;
    this.fontSize = nextSize;
    this.lineHeight = nextLine;
    this.renderer.setFontSize(nextSize);
    this.applyLineHeight();
    this.painted = null;
    this.draw();
  }
  viewport(): Size & { scale: number } {
    const pad = this.padding(),
      m = this.renderer.getMetrics();
    const width = Math.max(1, this.box.clientWidth - pad.left - pad.right);
    const height = this.box.clientHeight - pad.top - pad.bottom;
    const cols = Math.max(20, Math.min(1024, Math.floor(width / m.width)));
    const rows = Math.max(10, Math.min(512, Math.floor(height / m.height)));
    return { cols, rows, scale: 1 };
  }
  rowHeight(): number {
    return this.cellSize().height;
  }
  isPhysical(): boolean {
    return this.physical !== null && this.cols === this.physical.width;
  }
  cellSize(): { width: number; height: number } {
    const m = this.renderer.getMetrics();
    return { width: m.width * this.scale, height: m.height * this.scale };
  }
  /** The rendered frame's cells, to read text from. Like `cellAt`, only on the pane's own grid. */
  grid(): Grid | null {
    return this.isPhysical() ? { cells: this.cells, graphemes: this.graphemes, cols: this.cols } : null;
  }
  /** `nearest`: a point outside the terminal counts as the closest cell in it. */
  cellAt(clientX: number, clientY: number, nearest = false): Cell | null {
    // Wrapped local rows cannot be mapped safely to actual PTY mouse coordinates.
    if (!this.physical || this.cols !== this.physical.width) return null;
    const rect = this.root.getBoundingClientRect(),
      size = this.cellSize();
    const x = Math.floor((clientX - rect.left) / size.width);
    const y = Math.floor((clientY - rect.top) / size.height);
    const inside = { x: within(x, this.physical.width), y: within(y, this.physical.height) };
    return nearest || (inside.x === x && inside.y === y) ? inside : null;
  }
  private ensureBuffer(cols: number, targetRows: number): GhosttyTerminal {
    // Reuse the WASM GhosttyTerminal whenever dimensions match to avoid 20-30 alloc/free cycles per second.
    if (!this.buffer || cols !== this.bufCols || targetRows !== this.bufRows) {
      this.buffer?.free();
      this.buffer = null;
      this.bufCols = 0;
      this.bufRows = 0;
      this.buffer = this.ghostty.createTerminal(cols, targetRows, terminalConfig(this.theme));
      this.bufCols = cols;
      this.bufRows = targetRows;
    }
    return this.buffer;
  }
  private updateRootSize(rootW: string, rootH: string): void {
    if (rootW !== this.lastRootW) {
      this.root.style.width = rootW;
      this.lastRootW = rootW;
    }
    if (rootH !== this.lastRootH) {
      this.root.style.height = rootH;
      this.lastRootH = rootH;
    }
  }
  private writeSnapshot(snapshot: Snapshot, cols: number, reflow: boolean): void {
    askForIcons(snapshot.text);
    const { rows, payload } = prepareSnapshotPayload(snapshot.text, cols, reflow);
    const targetRows = Math.max(1, rows);
    if (cols > 4096 || cols * targetRows > 2_000_000) throw new Error('Terminal snapshot too large');
    const buffer = this.ensureBuffer(cols, targetRows);
    // Full reset (RIS) clears SGR, hyperlinks, scroll regions, and screen state when reusing
    // the WASM buffer; disable DECAWM on physical grids so width mismatches never shift rows.
    const autowrap = reflow ? '\x1b[?7h' : '\x1b[?7l';
    buffer.write('\x1bc' + autowrap + '\x1b[?25l' + payload);
    // getCursor() calls render_state_update() inside ghostty-web, which must run before getViewport().
    const cursorY = buffer.getCursor().y;
    this.rows = reflow ? cursorY + 1 : rows;
    this.cols = cols;
    this.lastText = snapshot.text;
    this.lastCols = cols;
    this.lastReflow = reflow;
    this.physical = snapshot;
    this.found = null;
    const pool = this.painted?.cells !== this.poolA.cells ? this.poolA : this.poolB;
    const captured = snapshotCells(buffer, this.rows, cols, pool);
    this.cells = captured.cells;
    this.graphemes = captured.graphemes;
  }
  private syncScroll(pinned: boolean, top: number, left: number, wrap: boolean): void {
    const { box } = this;
    const nextTop = pinned ? Math.max(0, box.scrollHeight - box.clientHeight) : top;
    const nextLeft = wrap ? 0 : left;
    if (box.scrollTop !== nextTop) box.scrollTop = nextTop;
    if (box.scrollLeft !== nextLeft) box.scrollLeft = nextLeft;
  }
  render(snapshot: Snapshot, wrap: boolean, fit = false): void {
    const { box, renderer } = this;
    const top = box.scrollTop,
      left = box.scrollLeft;
    const pinned = box.scrollHeight - top - box.clientHeight < 40;
    const metrics = renderer.getMetrics();
    const viewport = this.viewport();
    this.scale = viewport.scale;
    const width = metrics.width * this.scale,
      height = metrics.height * this.scale;
    const pad = this.padding();
    const available = box.clientWidth - pad.left - pad.right;
    const cols = wrap ? (fit ? viewport.cols : Math.max(10, Math.floor(available / width))) : snapshot.width;
    const reflow = wrap && snapshot.width !== cols;
    if (
      this.buffer !== null &&
      snapshot.text === this.lastText &&
      cols === this.lastCols &&
      reflow === this.lastReflow
    ) {
      if (snapshot.width !== this.physical?.width) this.found = null;
      this.physical = snapshot;
    } else {
      this.writeSnapshot(snapshot, cols, reflow);
    }
    this.updateRootSize(cols * width + 'px', this.rows * height + 'px');
    this.syncScroll(pinned, top, left, wrap);
    this.draw(false);
  }
  /** The web links on the rendered frame. Like `cellAt`, only for a frame shown on
   *  the pane's own grid: locally wrapped text has no cells to point at. */
  links(): readonly Link[] {
    const snapshot = this.physical;
    if (!snapshot || !this.isPhysical()) return [];
    if (this.found) return this.found;
    const { cells, cols } = this,
      rows: ScreenRow[] = [],
      flagged: LinkSpan[][] = [];
    for (let row = 0; row < this.rows; row++) {
      const scanned = scanLinkRow(cells, row, cols);
      rows.push(scanned.screenRow);
      flagged.push(scanned.runs);
    }
    const targets = flagged.some((runs) => runs.length > 0) ? hyperlinkRows(snapshot.text) : [];
    return (this.found = findLinks(
      rows,
      cols,
      flagged.flatMap((runs, row) => (runs.length ? hyperlinkSpans(targets[row] ?? [], runs) : [])),
    ));
  }
  linkAt(cell: Cell, slop = 0, skip?: (link: Link) => boolean): Link | null {
    return linkAt(this.links(), cell, slop, skip);
  }
  /** Where a link's cells are, in CSS pixels from the terminal's top left corner. */
  linkBoxes(link: Link): { left: number; top: number; width: number; height: number }[] {
    const { width, height } = this.cellSize();
    return link.spans.map((span) => ({
      left: span.from * width,
      top: span.row * height,
      width: (span.to - span.from) * width,
      height,
    }));
  }
  setFocused(focused: boolean): void {
    if (this.focused === focused) return;
    this.focused = focused;
    if (!focused && this.overlay) this.overlay.style.display = 'none';
    this.draw(false);
  }
  private ensureOverlay(): HTMLCanvasElement {
    if (!this.overlay) {
      this.overlay = document.createElement('canvas');
      this.overlay.className = 'ime-inline';
      this.overlay.setAttribute('aria-hidden', 'true');
      this.root.append(this.overlay);
    }
    return this.overlay;
  }
  private hideOverlay(): false {
    if (this.overlay) this.overlay.style.display = 'none';
    return false;
  }
  private renderPreeditOverlay(
    layout: { cells: PreeditCell[]; used: number; x: number; y: number; room: number },
    metrics: { width: number; height: number; baseline: number },
  ): boolean {
    const span = Math.min(layout.used + 1, layout.room); // room for the caret after the text
    const overlay = this.ensureOverlay(),
      ratio = devicePixelRatio || 1,
      width = span * metrics.width,
      height = metrics.height;
    overlay.width = Math.round(width * ratio);
    overlay.height = Math.round(height * ratio);
    const context = overlay.getContext('2d');
    if (!context) return this.hideOverlay();
    overlay.style.width = width * this.scale + 'px';
    overlay.style.height = height * this.scale + 'px';
    overlay.style.left = layout.x * metrics.width * this.scale + 'px';
    overlay.style.top = layout.y * metrics.height * this.scale + 'px';
    paintPreedit(context, {
      cells: layout.cells,
      used: layout.used,
      span,
      metrics,
      ratio,
      ...preeditColors(this.theme, preeditBackground(this.cells, this.cols, layout.x, layout.y)),
      fontSize: this.fontSize,
    });
    overlay.style.display = 'block';
    return true;
  }
  /** Draws IME text at the PTY caret the way the terminal itself would, as a native
   *  terminal shows its preedit: `sent` is committed text whose echo has not arrived
   *  yet, `composing` is still being composed (underlined), followed by the caret.
   *  Returns false, showing nothing, when there is no visible caret to anchor it to. */
  preedit(sent: string, composing: string): boolean {
    const cursor = this.physical?.cursor;
    if (!this.focused || (!sent && !composing) || !this.isPhysical()) return this.hideOverlay();
    const realCursor = cursor?.visible ? cursor : null;
    const anchor = realCursor ?? (composing ? findFakeCursor(this.cells, this.cols, this.rows) : null);
    if (!anchor) return this.hideOverlay();
    const metrics = this.renderer.getMetrics();
    const layout = resolvePreeditLayout(realCursor ? sent : '', composing, anchor, {
      cols: this.cols,
      rows: this.rows,
    });
    if (!layout.cells.length) return this.hideOverlay();
    return this.renderPreeditOverlay(layout, metrics);
  }
  private syncCanvasStyle(width: number, height: number, x: number, y: number): void {
    const transform = `scale(${this.scale})`;
    if (transform !== this.lastTransform) {
      this.canvas.style.transform = transform;
      this.lastTransform = transform;
    }
    const cLeft = x * width + 'px',
      cTop = y * height + 'px';
    if (cLeft !== this.lastCanvasLeft) {
      this.canvas.style.left = cLeft;
      this.lastCanvasLeft = cLeft;
    }
    if (cTop !== this.lastCanvasTop) {
      this.canvas.style.top = cTop;
      this.lastCanvasTop = cTop;
    }
  }
  private computeCaret(win: DrawWindow): Caret {
    const cursor = this.physical?.cursor;
    if (!cursor || !this.isPhysical()) return { x: 0, y: 0, visible: false };
    const inView = cursor.x >= win.x && cursor.x < win.x + win.cols && cursor.y >= win.y && cursor.y < win.y + win.rows;
    return { x: cursor.x - win.x, y: cursor.y - win.y, visible: this.focused && cursor.visible && inView };
  }
  private computeDrawWindow(width: number, height: number): DrawWindow | null {
    const { box } = this;
    const pad = this.padding();
    const x = Math.max(0, Math.floor((box.scrollLeft - pad.left) / width) - 1);
    const y = Math.max(0, Math.floor((box.scrollTop - pad.top) / height) - 1);
    const cols = Math.min(this.cols - x, Math.ceil(box.clientWidth / width) + 3);
    const rows = Math.min(this.rows - y, Math.ceil(box.clientHeight / height) + 3);
    return cols < 1 || rows < 1 ? null : { x, y, cols, rows };
  }
  private planIncremental(
    full: boolean,
    win: DrawWindow,
    caret: Caret,
    now: number,
  ): { context: CanvasRenderingContext2D | null; strips: boolean[] | null; fullTime: number } {
    const old = full ? null : this.painted;
    // Reuse the canvas only for the same window of an equally wide frame, painted in
    // full recently, with rows on whole device pixels (a clip edge must not blend).
    const shown = canReusePainted(old, win, { frameCols: this.cols, now, canvas: this.canvas }) ? old : null;
    const context = shown ? this.canvas.getContext('2d') : null;
    // A row's strip of the canvas shows its own cells, the caret, and any glyph
    // overhang from the row below it: a changed row repaints its strip and the one above.
    const strips =
      shown && context
        ? changedStrips(shown, { win, frameCols: this.cols, cells: this.cells, graphemes: this.graphemes, caret })
        : null;
    return { context, strips, fullTime: shown ? shown.full : now };
  }
  private makeRowPainter(
    buffer: GhosttyTerminal,
    win: DrawWindow,
    caret: Caret,
    forceFull: boolean,
  ): (first: number, last: number) => void {
    const { renderer, cells, graphemes } = this;
    const { x, y, cols, rows } = win;
    const rowCache = new Array<GhosttyCell[] | undefined>(rows);
    return (first: number, last: number): void => {
      renderer.render(
        {
          getDimensions: () => ({ cols, rows }),
          getCursor: () => caret,
          getLine: (row) => (rowCache[row] ??= paintedCells(this.theme, cells, (y + row) * this.cols + x, cols)),
          getGraphemeString: (row, col) =>
            graphemes.get((y + row) * this.cols + x + col) ?? buffer.getGraphemeString(y + row, x + col),
          isRowDirty: (row) => row >= first && row <= last,
          clearDirty: () => {
            buffer.clearDirty();
          },
        },
        forceFull,
      );
    };
  }
  /** Paints the visible window. `full` repaints every row; otherwise only rows whose
   *  cells or caret differ from what the canvas already shows are repainted. */
  draw(full = true): void {
    if (!this.buffer || document.hidden) return;
    const { buffer, renderer, cells, graphemes } = this,
      metrics = renderer.getMetrics();
    const width = metrics.width * this.scale,
      height = metrics.height * this.scale;
    const win = this.computeDrawWindow(width, height);
    if (!win) return;
    this.syncCanvasStyle(width, height, win.x, win.y);
    const caret = this.computeCaret(win);
    const { context, strips, fullTime } = this.planIncremental(full, win, caret, performance.now());
    const next: Painted = { ...win, width: this.cols, cells, graphemes, caret, full: fullTime };
    if (strips && !strips.includes(true)) {
      this.painted = next;
      return;
    }
    this.painted = null; // a render that throws leaves the canvas in an unknown state
    const paint = this.makeRowPainter(buffer, win, caret, !strips);
    if (strips && context) paintClippedStrips(context, { strips, win, frameCols: this.cols, cells, metrics, paint });
    else paint(0, win.rows - 1);
    this.painted = next;
  }
  dispose(): void {
    this.stopTheme();
    cancelAnimationFrame(this.frame);
    this.box.removeEventListener('scroll', this.scroll);
    document.removeEventListener('visibilitychange', this.invalidate);
    window.removeEventListener('pageshow', this.invalidate);
    this.canvas.removeEventListener('contextlost', this.invalidate);
    this.canvas.removeEventListener('contextrestored', this.restored);
    document.fonts.removeEventListener('loadingdone', this.restored);
    this.buffer?.free();
    this.buffer = null;
    this.bufCols = 0;
    this.bufRows = 0;
    this.cells = [];
    this.graphemes = new Map();
    this.painted = null;
    this.physical = null;
    this.found = null;
    this.overlay?.remove();
    this.overlay = null;
    this.renderer.dispose();
    this.canvas.width = this.canvas.height = 0;
    this.root.style.width = this.root.style.height = '';
  }
}
