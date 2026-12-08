interface Options {
  shift?: () => boolean;
  input: () => HTMLTextAreaElement | undefined;
  activate: (modifiers: { shift: boolean }) => void;
}
interface TouchContact {
  id: number;
  x: number;
  y: number;
  shift: boolean;
}
class ToolbarButtonController {
  private readonly node: HTMLButtonElement;
  private readonly options: Options;
  private touch: TouchContact | null = null;
  private handledAt = -Infinity;
  constructor(node: HTMLButtonElement, options: Options) {
    this.node = node;
    this.options = options;
    node.addEventListener('pointerdown', this.down);
    node.addEventListener('mousedown', this.down);
    node.addEventListener('touchstart', this.start, { passive: true });
    node.addEventListener('touchmove', this.move, { passive: true });
    node.addEventListener('touchend', this.end, { passive: false });
    node.addEventListener('touchcancel', this.cancel);
    node.addEventListener('click', this.click);
  }
  private focused(): boolean {
    return !!this.options.input() && this.node.ownerDocument.activeElement === this.options.input();
  }
  private readonly down = (e: Event): void => {
    if (this.focused()) e.preventDefault();
  };
  private readonly start = (e: TouchEvent): void => {
    const t = e.touches[0];
    this.touch =
      this.focused() && !this.node.disabled && e.touches.length === 1 && t
        ? { id: t.identifier, x: t.clientX, y: t.clientY, shift: !!(e.shiftKey || this.options.shift?.()) }
        : null;
  };
  private readonly move = (e: TouchEvent): void => {
    const t = e.touches[0];
    if (
      !this.touch ||
      !t ||
      e.touches.length !== 1 ||
      t.identifier !== this.touch.id ||
      Math.hypot(t.clientX - this.touch.x, t.clientY - this.touch.y) > 8
    )
      this.touch = null;
  };
  private readonly cancel = (): void => {
    this.touch = null;
  };
  private readonly end = (e: TouchEvent): void => {
    const active = this.touch;
    this.touch = null;
    const t = [...e.changedTouches].find((item) => item.identifier === active?.id);
    if (!active || !t || e.touches.length || Math.hypot(t.clientX - active.x, t.clientY - active.y) > 8) return;
    e.preventDefault();
    this.handledAt = performance.now();
    if (!this.focused()) this.options.input()?.focus({ preventScroll: true });
    if (!this.node.disabled) this.options.activate({ shift: !!(e.shiftKey || active.shift) });
  };
  private readonly click = (e: MouseEvent): void => {
    if (performance.now() - this.handledAt < 700) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    if (!this.node.disabled) this.options.activate({ shift: !!(e.shiftKey || this.options.shift?.()) });
  };
  destroy(): void {
    this.node.removeEventListener('pointerdown', this.down);
    this.node.removeEventListener('mousedown', this.down);
    this.node.removeEventListener('touchstart', this.start);
    this.node.removeEventListener('touchmove', this.move);
    this.node.removeEventListener('touchend', this.end);
    this.node.removeEventListener('touchcancel', this.cancel);
    this.node.removeEventListener('click', this.click);
  }
}
/** iOS can produce touch + compatibility mouse events for one tap. Keep focus
 * on the terminal editor and activate once, without disabling toolbar scrolling. */
export function toolbarButton(node: HTMLButtonElement, options: Options): { destroy: () => void } {
  const ctl = new ToolbarButtonController(node, options);
  return { destroy: () => ctl.destroy() };
}
