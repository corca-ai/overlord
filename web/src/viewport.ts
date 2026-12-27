import { record } from './protocol';

interface Viewport {
  standalone: boolean;
  editing: boolean;
  fullHeight: number;
  height: number;
  top: number;
}
/** Standalone WebKit can underreport the idle visual viewport by the status-bar inset.
 * Keep the full CSS viewport at rest; only a focused editor plus keyboard-sized
 * occlusion should switch to the visual viewport. Root must remain in document flow.
 * https://github.com/rcarmo/piclaw/blob/main/docs/PWA.md
 */
export function viewportLayout(v: Viewport): { height: string; top: string; keyboard: boolean } {
  const keyboard = v.editing && v.fullHeight - v.height > Math.max(120, v.fullHeight * 0.2);
  return {
    height: v.standalone && !keyboard ? '100vh' : `${v.height}px`,
    top: v.standalone && !keyboard ? '0px' : `${v.top}px`,
    keyboard,
  };
}

/** A field with `inputmode="none"` is typed into by Overlord's own keyboard and never
 * raises the system one, so a short visual viewport under it is stale, not occlusion. */
export function summonsSystemKeyboard(field: { inputMode: string }): boolean {
  return field.inputMode !== 'none';
}

function applyVisualViewport(vv: VisualViewport): void {
  const standalone = matchMedia('(display-mode: standalone)').matches || record(navigator)['standalone'] === true;
  const active = document.activeElement;
  const editing =
    (active instanceof HTMLTextAreaElement || active instanceof HTMLInputElement) && summonsSystemKeyboard(active);
  const fullHeight = standalone
    ? matchMedia('(orientation: landscape)').matches
      ? Math.min(screen.width, screen.height)
      : Math.max(screen.width, screen.height)
    : innerHeight;
  // Safari pans the document when focusing an editor, even with overflow:hidden.
  // A relative app shell must not inherit that scroll in addition to VV offsets.
  // Leave pinch zoom alone; only nested list/terminal containers should scroll.
  if (vv.scale === 1 && (standalone || editing) && (window.scrollY || window.scrollX)) {
    window.scrollTo({ top: 0, left: 0, behavior: 'instant' });
  }
  const layout = viewportLayout({ standalone, editing, fullHeight, height: vv.height, top: vv.offsetTop });
  document.documentElement.style.setProperty('--app-height', layout.height);
  document.documentElement.style.setProperty('--app-top', layout.top);
  document.body.classList.toggle('kb', layout.keyboard);
}

/** Wires visual-viewport sizing and iOS focus settle timers; returns cleanup function. */
export function attachViewportFit(opts: { onFit?: () => void } = {}): () => void {
  const vv = window.visualViewport;
  const fit = (): void => {
    opts.onFit?.();
    if (vv) applyVisualViewport(vv);
  };
  const ctrl = new AbortController();
  const { signal } = ctrl;
  let focusTimers: ReturnType<typeof setTimeout>[] = [];
  const focusFit = (): void => {
    if (signal.aborted) return;
    focusTimers.forEach(clearTimeout);
    fit();
    // iOS focus scrolling can finish after its initial focus/resize events.
    focusTimers = [50, 150, 300, 500].map((delay) => setTimeout(fit, delay));
  };
  // Removing a focused field reports this in the middle of the page's own update.
  const left = (): void => {
    queueMicrotask(focusFit);
  };
  for (const name of ['scroll', 'pageshow', 'resize']) window.addEventListener(name, fit, { signal });
  for (const name of ['scroll', 'resize']) vv?.addEventListener(name, fit, { signal });
  document.addEventListener('focusin', focusFit, { signal });
  document.addEventListener('focusout', left, { signal });
  fit();
  return () => {
    ctrl.abort();
    focusTimers.forEach(clearTimeout);
  };
}

function quotaLabelWidth(origin: DOMRect | undefined, stats: Element | null | undefined): number {
  if (!origin || !stats) return 0;
  // A revealed header translates its content without changing the grid. Keep
  // the fixed quota columns aligned to layout positions, not that gesture.
  const surface = stats.closest<HTMLElement>('.swipe-content');
  const shift = surface ? new DOMMatrix(getComputedStyle(surface).transform).m41 : 0;
  return stats.getBoundingClientRect().left - origin.left - shift;
}

function syncObservedCells(sizes: ResizeObserver, prev: Element[], next: Element[]): Element[] {
  if (next.length === prev.length && !next.some((cell, i) => cell !== prev[i])) return prev;
  for (const cell of prev) sizes.unobserve(cell);
  for (const cell of next) sizes.observe(cell); // fonts and content can move them
  return next;
}

/** Measures the machine stats grid offset so quota summary columns align above CPU/GPU/MEM. */
export function attachQuotaAlignment(
  listpane: HTMLElement,
  isVisible: () => boolean,
  onColumns: (columns: string) => void,
): { align: () => void; destroy: () => void } {
  let measured: Element[] = [];
  let frame = 0;
  const align = (): void => {
    if (isVisible() && !frame) frame = requestAnimationFrame(alignNow);
  };
  const sizes = new ResizeObserver(align);
  const alignNow = (): void => {
    frame = 0;
    if (!isVisible()) return;
    const stats = listpane.querySelector('.machine-stats, .messages');
    measured = syncObservedCells(sizes, measured, stats ? [stats] : []);
    const width = quotaLabelWidth(listpane.querySelector('.quota')?.getBoundingClientRect(), stats);
    onColumns(width >= 24 ? `${width}px repeat(4, minmax(0, 1fr))` : '');
  };
  sizes.observe(listpane);
  const ctrl = new AbortController();
  document.fonts.addEventListener('loadingdone', align, { signal: ctrl.signal });
  window.addEventListener('resize', align, { signal: ctrl.signal });
  const destroy = (): void => {
    cancelAnimationFrame(frame);
    sizes.disconnect();
    ctrl.abort();
  };
  return { align, destroy };
}
