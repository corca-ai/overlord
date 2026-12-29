// Space, and the menu of the keyboard that a finger swiped up from it chooses from.
import type { HeldKeys } from './held-keys';
import {
  ARC_CANCEL_TAP_DIST,
  buildArcGeometry,
  detectSwipeUpHand,
  evaluateArcPointer,
  followArcPointer,
  type ArcMenuGeometry,
  type ArcMenuId,
} from './vkb-arc-menu';
import type { Touch } from './vkb-touch';

interface Options {
  held: HeldKeys;
  disabled: () => boolean;
  press: () => void;
  menu: (id: ArcMenuId) => void;
}

export class SpaceKey {
  active = $state(false);
  /** Where the menu lies, while it is open. */
  arc = $state.raw<ArcMenuGeometry | null>(null);
  chosen = $state(-1);
  /** The finger has left the menu, and chooses nothing. */
  out = $state(false);
  readonly popped = false;
  private contact: {
    id: number;
    startX: number;
    startY: number;
    about: 'tap' | 'arc' | 'nothing';
  } | null = null;
  private readonly on: Options;

  constructor(options: Options) {
    this.on = options;
  }

  readonly reset = (): void => {
    this.on.held.drop(this.release);
    this.contact = null;
    this.active = this.out = false;
    this.arc = null;
    this.chosen = -1;
  };

  /** With its menu open, Space waits for the finger that chooses from it. */
  private readonly release = (): void => {
    if (this.contact?.about !== 'tap') return;
    this.reset();
    if (!this.on.disabled()) this.on.press();
  };

  down(at: Touch): void {
    // The other thumb may still be on this very key.
    this.on.held.settle();
    this.reset();
    this.on.held.press(this.release);
    this.contact = {
      id: at.pointerId,
      startX: at.clientX,
      startY: at.clientY,
      about: 'tap',
    };
    this.active = true;
  }

  private follow(arc: ArcMenuGeometry, { clientX, clientY }: Touch): void {
    this.arc = followArcPointer(arc, clientX, clientY, window.innerWidth);
    const { activeIndex, outOfTrack } = evaluateArcPointer(this.arc, clientX, clientY);
    this.chosen = activeIndex;
    this.out = outOfTrack;
  }

  move(at: Touch): boolean {
    const { contact } = this;
    if (contact?.id !== at.pointerId || contact.about === 'nothing') return false;
    if (this.arc) {
      this.follow(this.arc, at);
      return true;
    }
    const { startX, startY } = contact,
      dx = at.clientX - startX,
      dy = at.clientY - startY;
    const swiped = detectSwipeUpHand(dx, dy, startX, window.innerWidth);
    if (swiped) {
      contact.about = 'arc';
      this.follow(buildArcGeometry({ x: startX, y: startY }, swiped.theta, swiped.hand, window.innerWidth), at);
    } else if (Math.hypot(dx, dy) >= ARC_CANCEL_TAP_DIST) {
      contact.about = 'nothing';
      this.active = false;
    }
    return true;
  }

  up(at: Touch): boolean {
    const { contact } = this;
    if (contact?.id !== at.pointerId) return false;
    if (contact.about === 'tap') {
      this.release();
      return true;
    }
    const id = this.out ? undefined : this.arc?.items[this.chosen]?.item.id;
    this.reset();
    if (id && !this.on.disabled()) this.on.menu(id);
    return true;
  }

  cancel(at: Touch): void {
    if (this.contact?.id === at.pointerId) this.reset();
  }
}
