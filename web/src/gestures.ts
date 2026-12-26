import { gestureAxis, type GestureAxis } from './gesture-axis';
import { historyEdge } from './browser-gesture';
import type { Cell, Gesture, Snapshot } from './protocol';
import { errorMessage } from './protocol';
interface Options {
  rowHeight?: () => number;
  enabled: () => boolean;
  snapshot: () => Snapshot | null;
  cellAt: (x: number, y: number) => Cell | null;
  send: (gesture: Gesture) => Promise<void>;
  error: (message: string) => void;
  /** A link under a new contact (`touch`: found with a fingertip's tolerance) and
   *  what activating it does, given where and whether a modifier key was held. A
   *  tap activates it and is not passed on to the pane; a `hold` link is activated
   *  only by a long press, and a tap on it is an ordinary tap. */
  link?: (cell: Cell, touch: boolean) => LinkAction | null;
  /** The pane was sent the release of a button. Called inside the browser's own event. */
  released?: () => void;
  /** Selects text on this page, by a mouse drag that the pane has no use for, or by one
   *  with Shift held, which takes it from the pane as in any terminal. */
  select?: {
    begin: (clientX: number, clientY: number) => void;
    extend: (clientX: number, clientY: number) => void;
    finish: () => void;
    clear: () => void;
  };
}
interface LinkAction {
  hold: boolean;
  act: (clientX: number, modifier: boolean) => void;
}
const LONG_PRESS = 500;
/** How far the mouse moves, in pixels, before a press becomes a selection. */
const SELECT_AFTER = 4;
interface Contact {
  width: number;
  height: number;
  id: number;
  startX: number;
  startY: number;
  x: number;
  y: number;
  lastY: number;
  cell: Cell;
  dragging: boolean;
  swiping: boolean;
  axis: GestureAxis;
  rowHeight: number;
  browserEdge: boolean;
  nativeInput: boolean;
  link: LinkAction | null;
  held: boolean;
  /** Not for the pane: moving selects text. */
  local: boolean;
  selecting: boolean;
}
function canCoalesce(last: Gesture | undefined, gesture: Gesture): last is Gesture {
  return (
    last?.action === gesture.action &&
    (gesture.action === 'move' || gesture.action === 'wheel') &&
    last.width === gesture.width &&
    last.height === gesture.height
  );
}
function releasePoint(e: PointerEvent, c: Contact): { x: number; y: number } {
  // WebKit can end a touch with a pointerup that carries no position (0,0): the
  // finger is then where it was last seen, not in the corner of the screen.
  const blank = e.pointerType !== 'mouse' && e.clientX === 0 && e.clientY === 0;
  return { x: blank ? c.x : e.clientX, y: blank ? c.y : e.clientY };
}
class GesturesController {
  private readonly node: HTMLElement;
  private readonly options: Options;
  private contact: Contact | null = null;
  private hold: ReturnType<typeof setTimeout> | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private busy = false;
  private disposed = false;
  private wheelRemainder = 0;
  private queue: Gesture[] = [];
  private linkTapAt = -Infinity;

  constructor(node: HTMLElement, options: Options) {
    this.node = node;
    this.options = options;
    node.addEventListener('pointerdown', this.down);
    node.addEventListener('pointermove', this.move);
    node.addEventListener('pointerup', this.up);
    node.addEventListener('pointercancel', this.cancel);
    node.addEventListener('lostpointercapture', this.lostCapture);
    node.addEventListener('wheel', this.wheel, { passive: false });
    node.addEventListener('touchend', this.touchEnd, { passive: false });
  }

  private scheduleDrain(): void {
    if (!this.timer && !this.busy)
      this.timer = setTimeout(() => {
        this.timer = undefined;
        void this.drain();
      }, 50);
  }

  private emit(action: Gesture['action'], cell: Cell, delta = 0): void {
    const screen = this.contact ?? this.options.snapshot();
    if (!screen || this.disposed) return;
    if (action === 'wheel' && !delta) return;
    const gesture: Gesture = { action, ...cell, delta, width: screen.width, height: screen.height };
    const last = this.queue.at(-1);
    if (canCoalesce(last, gesture)) {
      gesture.delta = last.delta + delta;
      this.queue[this.queue.length - 1] = gesture;
      if (action === 'wheel' && !gesture.delta) this.queue.pop();
    } else if (this.queue.length < 32) this.queue.push(gesture);
    else {
      this.queue = [{ ...gesture, action: 'reset', delta: 0 }];
      this.contact = null;
      clearTimeout(this.hold);
    }
    this.scheduleDrain();
  }

  private takeNextGesture(): Gesture | null {
    const pending = this.queue[0];
    if (!pending) return null;
    const next = { ...pending };
    if (pending.action === 'wheel') {
      next.delta = Math.max(-10, Math.min(10, pending.delta));
      pending.delta -= next.delta;
      if (!pending.delta) this.queue.shift();
    } else this.queue.shift();
    return next;
  }

  private resolveGestureForScreen(next: Gesture): Gesture {
    const screen = this.options.snapshot();
    if (next.action === 'reset' || !screen || (next.width === screen.width && next.height === screen.height)) {
      return next;
    }
    clearTimeout(this.hold);
    this.contact = null;
    this.queue = [];
    return { ...next, action: 'reset', width: 0, height: 0, x: 0, y: 0 };
  }

  private handleDrainError(sent: Gesture, e: unknown): void {
    // The dropped queue may hold the release of a button the pane already saw
    // pressed. Ask for a reset instead; a failed reset is not retried.
    const pressed = (g: Gesture): boolean => g.action === 'down' || g.action === 'move' || g.action === 'up';
    const held =
      sent.action !== 'reset' && (this.contact?.dragging === true || pressed(sent) || this.queue.some(pressed));
    this.queue = held ? [{ action: 'reset', x: 0, y: 0, delta: 0, width: 0, height: 0 }] : [];
    if (held) {
      clearTimeout(this.hold);
      this.contact = null;
    }
    if (!this.disposed) this.options.error(errorMessage(e));
  }

  private async drain(): Promise<void> {
    if (this.busy || this.disposed) return;
    const next = this.takeNextGesture();
    if (!next) return;
    this.busy = true;
    let sent = next;
    try {
      sent = this.resolveGestureForScreen(next);
      await this.options.send(sent);
    } catch (e) {
      this.handleDrainError(sent, e);
    } finally {
      this.busy = false;
      if (!this.disposed && this.queue.length) this.scheduleDrain();
    }
  }

  readonly cancel = (): void => {
    clearTimeout(this.hold);
    if (this.contact?.dragging) this.emit('up', this.contact.cell);
    if (this.contact?.selecting) this.options.select?.clear();
    this.contact = null;
  };

  private capture(id: number): void {
    try {
      if (!this.node.hasPointerCapture?.(id)) this.node.setPointerCapture(id);
    } catch {
      /* synthetic or already-ended pointer */
    }
  }

  private readonly lostCapture = (e: PointerEvent): void => {
    // A child textarea loses its implicit touch capture when this surface takes
    // it over. That bubbling event is not a cancellation of our own capture.
    if (e.target === this.node && this.contact?.id === e.pointerId) this.cancel();
  };

  private scrollTo(c: Contact, y: number): void {
    const lines = Math.trunc((c.lastY - y) / c.rowHeight);
    if (lines) {
      this.emit('wheel', c.cell, lines);
      c.lastY -= lines * c.rowHeight;
    }
  }

  private reportsMouse(): boolean {
    const screen = this.options.snapshot();
    return !!screen?.mouse && !screen.mode;
  }

  private selects(e: PointerEvent): boolean {
    return !!this.options.select && e.pointerType === 'mouse' && (e.shiftKey || !this.reportsMouse());
  }

  private armDownAction(e: PointerEvent, cell: Cell, link: LinkAction | null): void {
    // A link is tapped, not pressed: the pane sees neither the button nor a hold. A
    // touch that moves still scrolls, and a mouse that moves drags after all.
    if (link?.hold) {
      const x = e.clientX;
      // Still down and still in place after a while: the press is for the link.
      this.hold = setTimeout(() => {
        if (this.contact?.link === link && !this.contact.swiping) {
          this.contact.held = true;
          this.linkTapAt = performance.now();
          link.act(x, false);
        }
      }, LONG_PRESS);
      return;
    }
    if (link || this.contact?.local || !this.reportsMouse()) return;
    if (e.pointerType === 'mouse') {
      if (this.contact) this.contact.dragging = true;
      this.emit('down', cell);
      return;
    }
    this.hold = setTimeout(() => {
      if (this.contact && !this.contact.swiping) {
        this.contact.dragging = true;
        this.capture(this.contact.id);
        this.emit('down', this.contact.cell);
      }
    }, 350);
  }

  private makeContact(
    e: PointerEvent,
    screen: Snapshot,
    press: Pick<Contact, 'cell' | 'browserEdge' | 'nativeInput' | 'link' | 'local'>,
  ): Contact {
    return {
      ...press,
      width: screen.width,
      height: screen.height,
      id: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      x: e.clientX,
      y: e.clientY,
      lastY: e.clientY,
      dragging: false,
      swiping: false,
      axis: 'pending',
      rowHeight: Math.max(1, this.options.rowHeight?.() ?? 12),
      held: false,
      selecting: false,
    };
  }

  /** Decides what of a press is left to the browser. */
  private claimPress(e: PointerEvent, press: Pick<Contact, 'browserEdge' | 'nativeInput' | 'link' | 'local'>): void {
    if (press.browserEdge) return;
    if (!press.nativeInput) {
      e.preventDefault();
      this.capture(e.pointerId);
    }
    // A press on a link must not move focus into the editor (and raise a phone's
    // keyboard). At the screen edge the press stays Safari's, for its back swipe;
    // a tap there is still kept from focusing by its touchend.
    else if (press.link && !press.link.hold) e.preventDefault();
    else if (press.local) {
      // The browser would select the editor's own hidden text along with the drag, and
      // the next key would replace it. Focus is all the press should have done.
      e.preventDefault();
      (e.target as HTMLElement).focus?.({ preventScroll: true });
    }
  }

  private readonly down = (e: PointerEvent): void => {
    if (!this.options.enabled() || e.button !== 0) return;
    if (this.contact) {
      this.cancel();
      return;
    } // second finger never becomes an accidental tap
    const cell = this.options.cellAt(e.clientX, e.clientY);
    if (!cell) return;
    this.options.select?.clear();
    const browserEdge = historyEdge(this.node, e);
    const nativeInput = (e.target as { tagName?: string } | null)?.tagName === 'TEXTAREA';
    const local = this.selects(e);
    const link = local && e.shiftKey ? null : (this.options.link?.(cell, e.pointerType !== 'mouse') ?? null);
    this.claimPress(e, { browserEdge, nativeInput, local, link });
    const screen = this.options.snapshot();
    if (!screen) return;
    this.contact = this.makeContact(e, screen, { cell, browserEdge, nativeInput, link, local });
    this.armDownAction(e, cell, link);
  };

  private advanceSwipe(c: Contact, dx: number, dy: number, distance: number): boolean {
    if (distance < 8 && !c.swiping) return false;
    clearTimeout(this.hold);
    c.swiping = true;
    if (c.axis === 'pending') c.axis = gestureAxis(dx, dy);
    if (!c.browserEdge) return true;
    if (c.axis === 'vertical') {
      c.browserEdge = false;
      return true;
    }
    return false; // Safari owns horizontal edge gestures and their defaults.
  }

  private dragSelection(c: Contact, distance: number): void {
    if (!c.selecting) {
      if (distance < SELECT_AFTER) return;
      c.selecting = true;
      this.capture(c.id);
      this.options.select?.begin(c.startX, c.startY);
    }
    this.options.select?.extend(c.x, c.y);
  }

  /** The pane has not seen the button yet if the mouse was pressed on a link. */
  private dragFromLink(c: Contact, distance: number): boolean {
    if (distance < SELECT_AFTER) return false;
    c.dragging = true;
    this.capture(c.id);
    this.emit('down', c.cell);
    return true;
  }

  private startMoving(e: PointerEvent, c: Contact, dx: number, dy: number): boolean {
    const distance = Math.hypot(dx, dy);
    return e.pointerType === 'mouse' ? this.dragFromLink(c, distance) : this.advanceSwipe(c, dx, dy, distance);
  }

  private readonly move = (e: PointerEvent): void => {
    const c = this.contact;
    if (!c || c.id !== e.pointerId) return;
    if (!this.options.enabled() || letGo(e)) {
      this.cancel();
      return;
    }
    c.x = e.clientX;
    c.y = e.clientY;
    const dx = e.clientX - c.startX,
      dy = e.clientY - c.startY,
      distance = Math.hypot(dx, dy);
    if (c.local) {
      this.dragSelection(c, distance);
      return;
    }
    if (!c.dragging && !this.startMoving(e, c, dx, dy)) return;
    if (c.nativeInput && distance >= 8) this.capture(c.id);
    e.preventDefault();
    c.cell = this.options.cellAt(e.clientX, e.clientY) ?? c.cell;
    if (c.dragging) {
      this.emit('move', c.cell);
      return;
    }
    if (c.axis !== 'vertical') return;
    // Finger down = wheel up (older output), matching native content scrolling.
    this.scrollTo(c, e.clientY);
  };

  private release(action: 'up' | 'tap', cell: Cell): void {
    this.emit(action, cell);
    this.options.released?.();
  }

  private endDrag(c: Contact): boolean {
    if (c.selecting) this.options.select?.finish();
    else if (c.dragging) this.release('up', c.cell);
    return c.selecting || c.dragging;
  }

  private finishTap(c: Contact, x: number, tapped: boolean, modifier: boolean): void {
    // The release of a long press that opened its link is nothing more.
    if (c.held) this.linkTapAt = performance.now();
    else if (tapped) {
      this.linkTapAt = performance.now();
      c.link?.act(x, modifier);
    } else if (!c.local && this.reportsMouse()) this.release('tap', c.cell);
  }

  private readonly up = (e: PointerEvent): void => {
    const c = this.contact;
    if (!c || c.id !== e.pointerId) return;
    clearTimeout(this.hold);
    const { x, y } = releasePoint(e, c);
    const moved = Math.hypot(x - c.startX, y - c.startY) >= 8;
    if (c.browserEdge && !c.dragging && moved) {
      this.contact = null;
      return;
    }
    // Preserve native focus/click for taps on the terminal editor.
    const tapped = c.link !== null && !c.link.hold;
    if (!c.nativeInput || tapped || c.held || c.swiping || moved) e.preventDefault();
    const dragged = this.endDrag(c);
    if (!dragged && c.axis === 'vertical') this.scrollTo(c, y);
    else if (!dragged && !c.swiping && !moved && this.options.enabled())
      this.finishTap(c, x, tapped, e.metaKey || e.ctrlKey);
    this.contact = null;
  };

  // A touch's focus and click come from its touchend, after the pointer events.
  private readonly touchEnd = (e: TouchEvent): void => {
    if (performance.now() - this.linkTapAt < 500 && e.cancelable) e.preventDefault();
  };

  private readonly wheel = (e: WheelEvent): void => {
    if (!this.options.enabled() || e.ctrlKey) return;
    const cell = this.options.cellAt(e.clientX, e.clientY);
    if (!cell) return;
    e.preventDefault();
    this.wheelRemainder +=
      e.deltaY * (e.deltaMode === 1 ? 1 : e.deltaMode === 2 ? (this.options.snapshot()?.height ?? 24) : 1 / 30);
    const lines = Math.trunc(this.wheelRemainder);
    if (lines) {
      this.emit('wheel', cell, lines);
      this.wheelRemainder -= lines;
    }
  };

  readonly isDragging = (): boolean => this.contact?.dragging ?? false;

  readonly follow = (): void => {
    this.cancel();
    this.emit('follow', { x: 0, y: 0 });
  };

  destroy(): void {
    this.cancel();
    this.disposed = true;
    clearTimeout(this.timer);
    clearTimeout(this.hold);
    this.queue = [];
    this.node.removeEventListener('pointerdown', this.down);
    this.node.removeEventListener('pointermove', this.move);
    this.node.removeEventListener('pointerup', this.up);
    this.node.removeEventListener('pointercancel', this.cancel);
    this.node.removeEventListener('lostpointercapture', this.lostCapture);
    this.node.removeEventListener('wheel', this.wheel);
    this.node.removeEventListener('touchend', this.touchEnd);
  }
}
/** The button of a mouse may have been let go where this page could not see it. */
const letGo = (e: PointerEvent): boolean => e.pointerType === 'mouse' && e.buttons === 0;

// Pointer Events work with iOS touch, a desktop mouse and a stylus. Fast swipes
// retain their accumulated distance; each POST carries at most ten wheel steps.
export function gestures(
  node: HTMLElement,
  options: Options,
): { destroy: () => void; cancel: () => void; isDragging: () => boolean; follow: () => void } {
  const ctl = new GesturesController(node, options);
  return { cancel: ctl.cancel, isDragging: ctl.isDragging, follow: ctl.follow, destroy: () => ctl.destroy() };
}
