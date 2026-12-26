import { gestureAxis, type GestureAxis } from './gesture-axis';
import { historyEdge } from './browser-gesture';
// Capture horizontal gestures before the remote mouse/vertical scroll adapter.
interface SwipeOptions {
  cancel: () => void;
  isDragging?: () => boolean;
  navigate: (direction: -1 | 1) => void;
  canNavigate?: (direction: -1 | 1) => boolean;
  preview?: (offset: number, dragging: boolean) => void;
  back?: () => void;
}
interface SwipeContact {
  id: number;
  x: number;
  y: number;
  lastX: number;
  axis: GestureAxis;
  browser: boolean;
}
class TerminalSwipeController {
  private readonly node: HTMLElement;
  private readonly options: SwipeOptions;
  private contact: SwipeContact | null = null;
  constructor(node: HTMLElement, options: SwipeOptions) {
    this.node = node;
    this.options = options;
    node.addEventListener('pointerdown', this.down, true);
    node.addEventListener('pointermove', this.move, { capture: true, passive: false });
    node.addEventListener('pointerup', this.up, true);
    node.addEventListener('pointercancel', this.reset, true);
  }
  private readonly reset = (): void => {
    const active = this.contact?.axis === 'horizontal' && !this.contact.browser;
    this.contact = null;
    if (active) this.options.preview?.(0, false);
  };
  private readonly down = (e: PointerEvent): void => {
    if (e.pointerType === 'mouse') return;
    if (this.contact) {
      // The program behind has already been told that the first finger is gone.
      if (this.contact.axis === 'horizontal') e.stopImmediatePropagation();
      this.reset();
      return;
    }
    // Safari owns interactive Back/Forward from the viewport edges. Do not
    // prevent its default gesture or leak those contacts into remote input.
    const browser = historyEdge(this.node, e);
    this.contact = { id: e.pointerId, x: e.clientX, y: e.clientY, lastX: e.clientX, axis: 'pending', browser };
  };
  private readonly move = (e: PointerEvent): void => {
    if (!this.contact || this.contact.id !== e.pointerId) return;
    this.contact.lastX = e.clientX;
    const dx = e.clientX - this.contact.x,
      dy = e.clientY - this.contact.y;
    if (this.options.isDragging?.()) return;
    if (this.contact.axis === 'pending') {
      this.contact.axis = gestureAxis(dx, dy);
      if (this.contact.axis === 'horizontal') this.options.cancel();
    }
    if (this.contact.axis !== 'horizontal') return;
    if (this.contact.browser) {
      e.stopImmediatePropagation();
      return;
    }
    e.preventDefault();
    e.stopImmediatePropagation();
    this.options.preview?.(dx * (this.options.canNavigate?.(dx < 0 ? 1 : -1) === false ? 0.2 : 1), true);
  };
  private finishHorizontal(e: PointerEvent, c: SwipeContact): void {
    e.preventDefault();
    e.stopImmediatePropagation();
    // WebKit can end a touch with pointerup at (0, 0); fall back to the last seen X.
    const x = e.clientX === 0 && e.clientY === 0 ? c.lastX : e.clientX;
    const dx = x - c.x,
      direction = dx < 0 ? 1 : -1;
    if (Math.abs(dx) > 60 && this.options.canNavigate?.(direction) !== false) this.options.navigate(direction);
    else this.options.preview?.(0, false);
  }
  private finishBrowserEdge(e: PointerEvent, c: SwipeContact): void {
    if (c.axis !== 'horizontal') return;
    e.stopImmediatePropagation();
    const x = e.clientX === 0 && e.clientY === 0 ? c.lastX : e.clientX;
    if (c.x < 32 && x - c.x > 60) this.options.back?.();
  }
  private readonly up = (e: PointerEvent): void => {
    const c = this.contact;
    if (!c || c.id !== e.pointerId) return;
    this.contact = null;
    if (this.options.isDragging?.()) return;
    if (c.browser) this.finishBrowserEdge(e, c);
    else if (c.axis === 'horizontal') this.finishHorizontal(e, c);
  };
  destroy(): void {
    this.node.removeEventListener('pointerdown', this.down, true);
    this.node.removeEventListener('pointermove', this.move, true);
    this.node.removeEventListener('pointerup', this.up, true);
    this.node.removeEventListener('pointercancel', this.reset, true);
    this.reset();
  }
}
export function terminalSwipe(node: HTMLElement, options: SwipeOptions): { destroy: () => void } {
  const ctl = new TerminalSwipeController(node, options);
  return { destroy: () => ctl.destroy() };
}
