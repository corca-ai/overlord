import { resolveDirection } from './vkb-gesture';

export type Direction = 'Up' | 'Down' | 'Left' | 'Right';
interface Options {
  enabled: () => boolean;
  input: () => HTMLTextAreaElement | undefined;
  shift: () => boolean;
  press: (direction: Direction, shift: boolean) => Promise<boolean>;
  change: (direction: Direction | null, x: number, y: number) => void;
}
interface Contact {
  id: number;
  x: number;
  y: number;
  shift: boolean;
  direction: Direction | null;
  repeatAt: number;
}
const DELAY = 320,
  INTERVAL = 75,
  DEAD_ZONE = 8;
const KEY_NAMES: Readonly<Record<string, Direction>> = {
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
};
class DirectionPadController {
  private readonly node: HTMLButtonElement;
  private readonly options: Options;
  private readonly doc: Document;
  private readonly win: (Window & typeof globalThis) | null;
  private contact: Contact | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private busy = false;
  private disposed = false;

  constructor(node: HTMLButtonElement, options: Options) {
    this.node = node;
    this.options = options;
    this.doc = node.ownerDocument;
    this.win = this.doc.defaultView;
    this.bindListeners();
  }

  private isInactive(): boolean {
    return !this.options.enabled() || this.node.disabled;
  }

  private clearTimer(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  readonly cancel = (): void => {
    this.clearTimer();
    const old = this.contact;
    this.contact = null;
    this.options.change(null, 0, 0);
    if (!old) return;
    try {
      if (this.node.hasPointerCapture(old.id)) this.node.releasePointerCapture(old.id);
    } catch {
      /* contact already ended */
    }
  };

  private scheduleRepeat(contact: Contact): void {
    this.timer = setTimeout(
      () => {
        this.timer = undefined;
        if (!this.contact) return;
        this.contact.repeatAt = performance.now() + INTERVAL;
        void this.fire();
      },
      Math.max(0, contact.repeatAt - performance.now()),
    );
  }

  private async fire(): Promise<void> {
    if (this.busy || this.disposed || !this.contact?.direction) return;
    if (this.isInactive()) {
      this.cancel();
      return;
    }
    const current = this.contact,
      sentDirection = current.direction!;
    this.busy = true;
    const sent = await this.options.press(sentDirection, current.shift || this.options.shift()).catch(() => false);
    this.busy = false;
    this.afterPress(current, sentDirection, sent);
  }

  private afterPress(current: Contact, sentDirection: Direction, sent: boolean): void {
    if (this.disposed || !this.contact?.direction) return;
    if (this.isInactive()) {
      this.cancel();
      return;
    }
    if (this.contact !== current || this.contact.direction !== sentDirection) {
      if (!sent && this.contact === current) {
        this.cancel();
        return;
      }
      void this.fire();
      return;
    }
    if (!sent) {
      this.cancel();
      return;
    }
    this.scheduleRepeat(this.contact);
  }

  private readonly down = (e: PointerEvent): void => {
    if (e.button !== 0 || this.isInactive()) return;
    if (this.contact) {
      this.cancel();
      return;
    }
    e.preventDefault();
    this.contact = {
      id: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      shift: !!(e.shiftKey || this.options.shift()),
      direction: null,
      repeatAt: 0,
    };
    if (this.doc.activeElement !== this.options.input()) this.options.input()?.focus({ preventScroll: true });
    try {
      this.node.setPointerCapture(e.pointerId);
    } catch {
      /* synthetic event */
    }
    this.options.change(null, 0, 0);
  };

  private readonly move = (e: PointerEvent): void => {
    const c = this.contact;
    if (!c || c.id !== e.pointerId) return;
    e.preventDefault();
    if (this.isInactive()) {
      this.cancel();
      return;
    }
    if (e.pointerType !== 'touch') c.shift = e.shiftKey;
    const dx = e.clientX - c.x,
      dy = e.clientY - c.y,
      next = resolveDirection(dx, dy, c.direction, { deadZone: DEAD_ZONE });
    this.options.change(next, Math.max(-4, Math.min(4, dx / 5)), Math.max(-4, Math.min(4, dy / 5)));
    if (next === c.direction) return;
    this.clearTimer();
    c.direction = next;
    c.repeatAt = performance.now() + DELAY;
    if (next) void this.fire();
  };

  private readonly up = (e: PointerEvent): void => {
    if (this.contact?.id === e.pointerId) {
      e.preventDefault();
      this.cancel();
    }
  };

  private readonly lost = (e: PointerEvent): void => {
    if (e.target === this.node && this.contact?.id === e.pointerId) this.cancel();
  };

  private readonly prevent = (e: Event): void => {
    if (this.options.enabled()) e.preventDefault();
  };

  private readonly visibility = (): void => {
    if (this.doc.hidden) this.cancel();
  };

  private readonly focusOut = (e: FocusEvent): void => {
    if (e.target === this.options.input()) this.cancel();
  };

  private readonly modifier = (e: KeyboardEvent): void => {
    if (this.contact && e.key === 'Shift') this.contact.shift = e.type === 'keydown' || e.shiftKey;
  };

  private readonly keyboard = (e: KeyboardEvent): void => {
    const key = KEY_NAMES[e.key];
    if (!key || this.isInactive()) return;
    e.preventDefault();
    e.stopPropagation();
    void this.options.press(key, e.shiftKey || this.options.shift()).catch(() => false);
  };

  private bindListeners(): void {
    const { node, doc, win } = this;
    node.addEventListener('pointerdown', this.down);
    node.addEventListener('pointermove', this.move);
    node.addEventListener('pointerup', this.up);
    node.addEventListener('pointercancel', this.up);
    node.addEventListener('lostpointercapture', this.lost);
    node.addEventListener('mousedown', this.prevent);
    node.addEventListener('touchstart', this.prevent, { passive: false });
    node.addEventListener('touchmove', this.prevent, { passive: false });
    node.addEventListener('touchend', this.prevent, { passive: false });
    node.addEventListener('click', this.prevent);
    node.addEventListener('contextmenu', this.prevent);
    node.addEventListener('keydown', this.keyboard);
    doc.addEventListener('visibilitychange', this.visibility);
    doc.addEventListener('focusout', this.focusOut);
    win?.addEventListener('blur', this.cancel);
    win?.addEventListener('pagehide', this.cancel);
    win?.addEventListener('resize', this.cancel);
    win?.addEventListener('keydown', this.modifier, true);
    win?.addEventListener('keyup', this.modifier, true);
    win?.visualViewport?.addEventListener('resize', this.cancel);
  }

  destroy(): void {
    this.disposed = true;
    this.cancel();
    const { node, doc, win } = this;
    node.removeEventListener('pointerdown', this.down);
    node.removeEventListener('pointermove', this.move);
    node.removeEventListener('pointerup', this.up);
    node.removeEventListener('pointercancel', this.up);
    node.removeEventListener('lostpointercapture', this.lost);
    node.removeEventListener('mousedown', this.prevent);
    node.removeEventListener('touchstart', this.prevent);
    node.removeEventListener('touchmove', this.prevent);
    node.removeEventListener('touchend', this.prevent);
    node.removeEventListener('click', this.prevent);
    node.removeEventListener('contextmenu', this.prevent);
    node.removeEventListener('keydown', this.keyboard);
    doc.removeEventListener('visibilitychange', this.visibility);
    doc.removeEventListener('focusout', this.focusOut);
    win?.removeEventListener('blur', this.cancel);
    win?.removeEventListener('pagehide', this.cancel);
    win?.removeEventListener('resize', this.cancel);
    win?.removeEventListener('keydown', this.modifier, true);
    win?.removeEventListener('keyup', this.modifier, true);
    win?.visualViewport?.removeEventListener('resize', this.cancel);
  }
}
/** A captured drag acts as a four-way joystick. One acknowledged key at a
 * time prevents repeat backlog, and a direction change replaces pending intent. */
export function directionPad(node: HTMLButtonElement, options: Options): { cancel: () => void; destroy: () => void } {
  const ctl = new DirectionPadController(node, options);
  return { cancel: ctl.cancel, destroy: () => ctl.destroy() };
}
