// A key with a name instead of a letter: a modifier that can be tapped or held, a shortcut, or the key
// of the language. Some have more to choose from when they are swiped up.
import type { Pager } from './char-keys.svelte.ts';
import type { Modifier } from './typist.svelte.ts';
import { evalVerticalStack, flipVerticalAxis, POPUP_DELAY_MS } from './vkb-char';
import { middleDragAxis, swipeDownFirst, swipeUpCancelled, swipeUpShift } from './vkb-gesture';
import type { Touch } from './vkb-touch';

interface ModAlt {
  label: string;
  smile?: boolean;
  run: () => void;
}
export interface ModOptions {
  press: () => void;
  alts?: readonly ModAlt[];
  /** What it is while it is held. */
  modifier?: Modifier;
  /** The row it lies in can be drawn aside by it. */
  pager?: Pager;
  /** The keyboard was drawn down by this key. */
  dismiss: () => void;
  disabled: () => boolean;
}
interface Contact {
  id: number;
  startX: number;
  startY: number;
  keyHeight: number;
  startSnap: number;
  axis: 'pending' | 'horizontal' | 'up' | 'down' | 'dismiss';
  held: boolean;
  swipedUp: boolean;
  altIndex: number;
  cancelled: boolean;
}

export class ModKey {
  active = $state(false);
  private popVisible = $state(false);
  menuOpen = $state(false);
  menuIndex = $state(0);
  swipedDown = $state(false);
  readonly spent = $derived.by(() => this.on.modifier?.spent ?? false);
  readonly popped = $derived(!this.spent && (this.popVisible || this.menuOpen));
  private contact: Contact | null = null;
  private popping: ReturnType<typeof setTimeout> | undefined;
  private holding = false;
  private readonly on: ModOptions;

  constructor(options: ModOptions) {
    this.on = options;
  }

  get alts(): readonly ModAlt[] | undefined {
    return this.on.alts;
  }

  private letGo(): void {
    if (!this.holding) return;
    this.holding = false;
    this.on.modifier?.hold(false);
  }

  private clear(): void {
    this.active = this.popVisible = this.menuOpen = this.swipedDown = false;
  }

  readonly reset = (): void => {
    clearTimeout(this.popping);
    this.contact = null;
    this.clear();
    this.letGo();
  };

  down(at: Touch, keyHeight: number): void {
    this.reset();
    this.holding = true;
    this.on.modifier?.hold(true);
    const contact: Contact = {
      id: at.pointerId,
      startX: at.clientX,
      startY: at.clientY,
      keyHeight,
      startSnap: 0,
      axis: 'pending',
      held: false,
      swipedUp: false,
      altIndex: 0,
      cancelled: false,
    };
    this.popping = setTimeout(() => {
      if (this.contact !== contact || contact.cancelled || this.spent) return;
      if (contact.axis !== 'pending' && contact.axis !== 'up') return;
      contact.held = true;
      this.popVisible = true;
    }, POPUP_DELAY_MS);
    this.contact = contact;
    this.active = true;
  }

  private lock(contact: Contact, axis: 'up' | 'down'): void {
    contact.axis = axis;
    this.letGo();
  }

  private dismissed(contact: Contact): true {
    contact.axis = 'dismiss';
    this.on.dismiss();
    return true;
  }

  private moveHeld(contact: Contact, clientY: number, dx: number, dy: number): boolean {
    const { keyHeight, startY } = contact;
    if (swipeUpCancelled(dx, dy, keyHeight)) {
      contact.cancelled = true;
      clearTimeout(this.popping);
      this.clear();
      this.letGo();
      return true;
    }
    if (this.alts && swipeUpShift(startY, clientY, false, keyHeight)) this.lock(contact, 'up');
    else if (this.alts && swipeDownFirst(startY, clientY, false, keyHeight)) this.lock(contact, 'down');
    else if (middleDragAxis(dx, dy, keyHeight) === 'down') return this.dismissed(contact);
    return false;
  }

  private aside(contact: Contact, pager: Pager): void {
    clearTimeout(this.popping);
    contact.axis = 'horizontal';
    this.clear();
    this.letGo();
    contact.startSnap = pager.index();
    pager.begin();
  }

  private resolveAxis(contact: Contact, clientY: number, dx: number, dy: number): boolean {
    const next = middleDragAxis(dx, dy, contact.keyHeight),
      { pager } = this.on;
    if (next === 'horizontal' && pager && !contact.held && !contact.swipedUp) this.aside(contact, pager);
    else if (next === 'up' && this.alts) this.lock(contact, 'up');
    else if (
      this.alts &&
      swipeDownFirst(contact.startY, clientY, false, contact.keyHeight) &&
      Math.abs(dy) >= Math.abs(dx)
    )
      this.lock(contact, 'down');
    else if (next === 'down') return this.dismissed(contact);
    return false;
  }

  private choose(contact: Contact, clientY: number, dx: number, dy: number): void {
    const { alts } = this;
    if (!alts) return;
    const { keyHeight: kh, startY, axis } = contact;
    if (axis === 'up' || axis === 'down') contact.axis = flipVerticalAxis(axis, startY, clientY, kh);
    const { next, nextAlt } = evalVerticalStack({
      axis: contact.axis,
      startY,
      clientY,
      altCount: alts.length,
      kh,
      wasSwiped: contact.swipedUp,
    });
    const cancelled = (next || contact.held) && swipeUpCancelled(dx, dy, kh, contact.axis === 'up' ? alts.length : 0);
    const same = next === contact.swipedUp && nextAlt === contact.altIndex && cancelled === contact.cancelled;
    if (same && contact.axis === axis) return;
    Object.assign(contact, { swipedUp: next, altIndex: nextAlt, cancelled });
    this.show(contact);
  }

  private show(contact: Contact): void {
    if (contact.cancelled) {
      this.clear();
      return;
    }
    const down = contact.axis === 'down';
    this.active = true;
    if (down) this.popVisible = false;
    else if (contact.held) this.popVisible = true;
    this.menuOpen = !down && contact.swipedUp;
    this.menuIndex = contact.altIndex;
    this.swipedDown = down && contact.swipedUp;
  }

  move(at: Touch): boolean {
    const { contact } = this;
    if (contact?.id !== at.pointerId) return false;
    if (this.spent) return true;
    const dx = at.clientX - contact.startX,
      dy = at.clientY - contact.startY;
    if (contact.held && contact.axis === 'pending' && this.moveHeld(contact, at.clientY, dx, dy)) return true;
    if (contact.axis === 'pending' && this.resolveAxis(contact, at.clientY, dx, dy)) return true;
    if (contact.axis === 'horizontal') this.on.pager?.drag(contact.startSnap, dx);
    else this.choose(contact, at.clientY, dx, dy);
    return true;
  }

  private release(at: Touch): Contact | null {
    const { contact } = this;
    if (contact?.id !== at.pointerId) return null;
    clearTimeout(this.popping);
    this.contact = null;
    this.clear();
    return contact;
  }

  up(at: Touch): boolean {
    const contact = this.release(at);
    if (!contact) return false;
    const { spent } = this;
    this.letGo();
    if (contact.axis === 'horizontal') this.on.pager?.end(contact.startSnap, at.clientX - contact.startX);
    else if (!this.on.disabled() && contact.axis !== 'dismiss' && !contact.cancelled && !spent) {
      if (contact.swipedUp && this.alts) this.alts[contact.altIndex]?.run();
      else this.on.press();
    }
    return true;
  }

  cancel(at: Touch): void {
    const contact = this.release(at);
    if (!contact) return;
    this.letGo();
    if (contact.axis === 'horizontal') this.on.pager?.cancel();
  }
}
