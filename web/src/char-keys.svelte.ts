// Fingers on the keys that write a character. A key writes when it is let go, or when the next one is
// pressed. Until then it can be drawn up to its symbols, aside to the next page or, beside the arrow pad, to an arrow.
import type { ArrowPad } from './arrow-pad.svelte.ts';
import type { Typist } from './typist.svelte.ts';
import {
  evalVerticalStack,
  flipVerticalAxis,
  isPendingChar,
  POPUP_DELAY_MS,
  shouldUseCharNub,
  showCharPopup,
  type ActiveChar,
  type CharVisualState,
  type ScrollTarget,
} from './vkb-char';
import { middleDragAxis, swipeDownFirst, swipeUpCancelled, swipeUpShift } from './vkb-gesture';
import type { KeySpec } from './vkb-symbols';
import type { Touch } from './vkb-touch';

/** A row of keys in pages, which a finger on a key draws aside. */
export interface Pager {
  /** The page it is at. */
  index: () => number;
  begin: () => void;
  drag: (from: number, dx: number) => void;
  end: (from: number, dx: number) => void;
  cancel: () => void;
}

/** The key a finger came down on, and the row of pages it is in. */
interface Pressed {
  id: string;
  key: KeySpec;
  scrollTarget: ScrollTarget;
}

const RESTING: CharVisualState = {
  id: '',
  popId: '',
  shiftedId: '',
  downId: '',
  altIndex: 0,
};

export class CharKeys {
  /** Which key looks pressed, and what is shown over it. */
  look = $state<CharVisualState>(RESTING);
  /** A letter under a finger goes with Ctrl or Alt, though that may be let go already. */
  chorded = $state(false);
  pagers: Partial<Record<'num' | 'math', Pager>> = {};
  readonly typist: Typist;
  private readonly arrows: ArrowPad;
  private readonly active = new Map<number, ActiveChar>();

  constructor(typist: Typist, arrows: ArrowPad) {
    this.typist = typist;
    this.arrows = arrows;
  }

  private show(): void {
    const pending = [...this.active.values()].filter(isPendingChar),
      latest = pending.at(-1);
    this.chorded = pending.some(({ chordCtrl, chordAlt }) => chordCtrl || chordAlt);
    const isDown = latest?.axis === 'down' && latest.swipedUp;
    this.look = latest
      ? {
          id: latest.id,
          popId: showCharPopup(latest, isDown) ? latest.id : '',
          shiftedId: latest.swipedUp ? latest.id : '',
          downId: isDown ? latest.id : '',
          altIndex: latest.altIndex,
        }
      : RESTING;
  }

  private forget(): void {
    for (const entry of this.active.values()) clearTimeout(entry.holdTimer);
    this.active.clear();
    this.show();
  }

  reset(): void {
    this.forget();
    for (const pager of Object.values(this.pagers)) pager.cancel();
  }

  /** Other keys come in the place of these. */
  clear(): void {
    const arrows = [...this.active.values()].some((entry) => entry.axis === 'nub');
    this.forget();
    if (arrows) this.arrows.clear();
    this.pagers.math?.cancel();
  }

  /** What is held is written now, before what is pressed next. */
  commit(modifier = false): void {
    for (const entry of this.active.values()) {
      // The arrows a held key has brought up take modifiers, and are no letter.
      if (!isPendingChar(entry) || (modifier && entry.nubZone && entry.held)) continue;
      clearTimeout(entry.holdTimer);
      entry.committed = true;
      this.typist.write(entry);
    }
  }

  private begin(at: Touch, pressed: Pressed, keyHeight: number): ActiveChar {
    const { key, scrollTarget } = pressed;
    return {
      ...pressed,
      ...this.typist.chord(),
      keyHeight,
      startX: at.clientX,
      startY: at.clientY,
      nubZone: this.arrows.near(at, key, keyHeight),
      startSnap: scrollTarget ? (this.pagers[scrollTarget]?.index() ?? 0) : 0,
      axis: 'pending',
      held: false,
      holdTimer: undefined,
      swipedUp: false,
      altIndex: 0,
      cancelled: false,
      committed: false,
      nubDir: null,
    };
  }

  down(at: Touch, pressed: Pressed, keyHeight: number): void {
    this.typist.settle();
    this.typist.spend();
    const entry = this.begin(at, pressed, keyHeight);
    entry.holdTimer = setTimeout(() => {
      if (this.active.get(at.pointerId) !== entry || !isPendingChar(entry)) return;
      entry.held = true;
      if (entry.nubZone && entry.axis === 'pending') this.arrows.show();
      this.show();
    }, POPUP_DELAY_MS);
    this.active.set(at.pointerId, entry);
    this.show();
  }

  /** Whether the finger is one of its own. */
  move(at: Touch): boolean {
    const entry = this.active.get(at.pointerId);
    if (!entry || entry.committed) return false;
    const dx = at.clientX - entry.startX,
      dy = at.clientY - entry.startY;
    if (shouldUseCharNub(entry)) this.toArrow(at.pointerId, entry, dx, dy);
    else if (!this.settleAxis(entry, at.clientY, dx, dy)) {
      if (entry.axis === 'horizontal') this.pager(entry)?.drag(entry.startSnap, dx);
      else this.vertical(entry, at.clientY, dx, dy);
    }
    return true;
  }

  private pager(entry: ActiveChar): Pager | undefined {
    return entry.scrollTarget ? this.pagers[entry.scrollTarget] : undefined;
  }

  /** Decides what a finger that has moved is about; true if that is nothing more. */
  private settleAxis(entry: ActiveChar, clientY: number, dx: number, dy: number): boolean {
    if (entry.held && entry.axis === 'pending' && this.moveHeld(entry, clientY, dx, dy)) return true;
    return entry.axis === 'pending' && this.resolveAxis(entry, clientY, dx, dy);
  }

  private toArrow(pointerId: number, entry: ActiveChar, dx: number, dy: number): void {
    const before = entry.axis;
    const { engaged, direction } = this.arrows.drawn({
      dx,
      dy,
      previous: entry.nubDir,
      keyHeight: entry.keyHeight,
      already: before === 'nub',
      now: () => (this.active.get(pointerId) === entry ? entry.nubDir : null),
    });
    // Drawn aside, but to no arrow: a miss, and no letter. A finger that rests is never quite still.
    entry.cancelled = !engaged && Math.hypot(dx, dy) >= 8;
    if (!engaged) return;
    if (before !== 'nub') {
      clearTimeout(entry.holdTimer);
      entry.axis = 'nub';
      entry.held = entry.swipedUp = false;
      this.show();
    }
    entry.nubDir = direction;
  }

  private cancelled(entry: ActiveChar): true {
    entry.cancelled = true;
    clearTimeout(entry.holdTimer);
    this.show();
    return true;
  }

  private dismissed(entry: ActiveChar): true {
    entry.axis = 'dismiss';
    entry.committed = true;
    this.typist.dismiss();
    return true;
  }

  private stacks({ alts, shift }: KeySpec): boolean {
    return Boolean(alts || (shift && !this.typist.shiftActive));
  }

  private moveHeld(entry: ActiveChar, clientY: number, dx: number, dy: number): boolean {
    const { keyHeight, startY } = entry;
    if (swipeUpCancelled(dx, dy, keyHeight)) return this.cancelled(entry);
    const stacks = this.stacks(entry.key);
    if (stacks && swipeUpShift(startY, clientY, false, keyHeight)) entry.axis = 'up';
    else if (stacks && swipeDownFirst(startY, clientY, false, keyHeight)) entry.axis = 'down';
    else if (middleDragAxis(dx, dy, keyHeight) === 'down') return this.dismissed(entry);
    return false;
  }

  private resolveAxis(entry: ActiveChar, clientY: number, dx: number, dy: number): boolean {
    if (entry.nubZone && !entry.held && Math.hypot(dx, dy) >= 12) {
      entry.nubZone = false;
      clearTimeout(entry.holdTimer);
    }
    const next = middleDragAxis(dx, dy, entry.keyHeight),
      stacks = this.stacks(entry.key);
    if (next === 'horizontal' && !entry.held && !entry.swipedUp && entry.scrollTarget !== null) {
      clearTimeout(entry.holdTimer);
      entry.axis = 'horizontal';
      this.pager(entry)?.begin();
      this.show();
    } else if (next === 'up' && stacks) entry.axis = 'up';
    else if (stacks && swipeDownFirst(entry.startY, clientY, false, entry.keyHeight) && Math.abs(dy) >= Math.abs(dx))
      entry.axis = 'down';
    else if (next === 'down') return this.dismissed(entry);
    return false;
  }

  private vertical(entry: ActiveChar, clientY: number, dx: number, dy: number): void {
    const { keyHeight } = entry;
    if (this.stacks(entry.key)) this.stacked(entry, clientY, dx, dy);
    else if (!entry.cancelled && (swipeUpCancelled(dx, dy, keyHeight) || Math.abs(dy) >= Math.max(28, keyHeight * 0.7)))
      this.cancelled(entry);
  }

  private stacked(entry: ActiveChar, clientY: number, dx: number, dy: number): void {
    const { keyHeight: kh, startY, axis } = entry;
    if (axis === 'up' || axis === 'down') entry.axis = flipVerticalAxis(axis, startY, clientY, kh);
    const altCount = entry.key.alts?.length ?? 0;
    const { next, nextAlt } = evalVerticalStack({
      axis: entry.axis,
      startY,
      clientY,
      altCount,
      kh,
      wasSwiped: entry.swipedUp,
    });
    const cancelled =
      (next || entry.held) && swipeUpCancelled(dx, dy, kh, entry.axis === 'up' ? Math.max(1, altCount) : 0);
    const same = next === entry.swipedUp && nextAlt === entry.altIndex && cancelled === entry.cancelled;
    if (same && entry.axis === axis) return;
    Object.assign(entry, { swipedUp: next, altIndex: nextAlt, cancelled });
    this.show();
  }

  private release(at: Touch): ActiveChar | undefined {
    const entry = this.active.get(at.pointerId);
    if (!entry) return undefined;
    clearTimeout(entry.holdTimer);
    this.active.delete(at.pointerId);
    return entry;
  }

  private released(entry: ActiveChar): void {
    if (entry.axis === 'nub' || (entry.nubZone && entry.held)) this.arrows.clear();
    this.show();
  }

  up(at: Touch): boolean {
    const entry = this.release(at);
    if (!entry) return false;
    if (entry.axis === 'horizontal') this.pager(entry)?.end(entry.startSnap, at.clientX - entry.startX);
    else if (isPendingChar(entry)) this.typist.write(entry);
    this.released(entry);
    return true;
  }

  cancel(at: Touch): void {
    const entry = this.release(at);
    if (!entry) return;
    if (entry.axis === 'horizontal') this.pager(entry)?.cancel();
    this.released(entry);
  }
}
