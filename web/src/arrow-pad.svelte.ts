// The arrows between the keys G, H, V and B: drawn at directly, or from a letter beside them that is held.
import { repeater } from './key-repeat';
import type { Direction } from './direction-pad';
import { POPUP_DELAY_MS } from './vkb-char';
import { spaceDirection } from './vkb-gesture';
import type { KeySpec } from './vkb-symbols';
import type { Touch } from './vkb-touch';

const REPEAT_AFTER = 320,
  REPEAT_EVERY = 75;
const NEIGHBOURS = new Set(['g', 'v', 'b']);

interface Drawn {
  dx: number;
  dy: number;
  previous: Direction | null;
  keyHeight: number;
  /** The letter has brought up the arrows already. */
  already: boolean;
  /** Which way the finger is drawn by the time of a repetition. */
  now: () => Direction | null;
}
const lean = (by: number): number => Math.max(-5, Math.min(5, by / 5));

export class ArrowPad {
  active = $state(false);
  /** The ring of arrows is shown. */
  open = $state(false);
  direction = $state<Direction | null>(null);
  x = $state(0);
  y = $state(0);
  /** Where the middle of the pad is in the window, while it is there at all. */
  centre: () => { x: number; y: number } | null = () => null;
  private contact: { id: number; startX: number; startY: number } | null = null;
  private showing: ReturnType<typeof setTimeout> | undefined;
  private delay: ReturnType<typeof setTimeout> | undefined;
  private ticking: ReturnType<typeof setInterval> | undefined;
  private readonly repeat = repeater();
  private readonly disabled: () => boolean;
  private readonly press: (direction: Direction) => unknown;

  constructor(disabled: () => boolean, press: (direction: Direction) => unknown) {
    this.disabled = disabled;
    this.press = press;
  }

  /** Whether a finger on this key may be meant for the arrows. */
  near(at: Touch, key: KeySpec, keyHeight: number): boolean {
    const centre = NEIGHBOURS.has(key.latin ?? '') ? this.centre() : null;
    if (!centre) return false;
    return Math.hypot(at.clientX - centre.x, at.clientY - centre.y) <= Math.max(26, keyHeight * 0.65);
  }

  private still(): void {
    clearTimeout(this.delay);
    clearInterval(this.ticking);
  }

  clear(): void {
    this.still();
    clearTimeout(this.showing);
    this.contact = null;
    this.active = this.open = false;
    this.direction = null;
    this.x = this.y = 0;
  }

  show(): void {
    this.active = this.open = true;
  }

  private turn(direction: Direction | null, now: () => Direction | null): void {
    this.still();
    this.direction = direction;
    if (!direction) return;
    void this.press(direction);
    this.delay = setTimeout(() => {
      this.ticking = setInterval(() => {
        const current = now();
        if (this.disabled() || !current) this.still();
        else this.repeat(() => this.press(current));
      }, REPEAT_EVERY);
    }, REPEAT_AFTER);
  }

  private follow(dx: number, dy: number): void {
    this.x = lean(dx);
    this.y = lean(dy);
  }

  /** A finger that holds a letter beside the pad was drawn from there. */
  drawn({ dx, dy, previous, keyHeight, already, now }: Drawn): {
    engaged: boolean;
    direction: Direction | null;
  } {
    const direction = spaceDirection(dx, dy, previous, Math.max(16, keyHeight * 0.38));
    if (!already && direction === null) return { engaged: false, direction: previous };
    if (!already) this.active = true;
    this.follow(dx, dy);
    if (direction !== previous) this.turn(direction, now);
    return { engaged: true, direction };
  }

  down(at: Touch): void {
    this.clear();
    const contact = {
      id: at.pointerId,
      startX: at.clientX,
      startY: at.clientY,
    };
    this.contact = contact;
    this.active = true;
    this.showing = setTimeout(() => {
      if (this.contact === contact) this.open = true;
    }, POPUP_DELAY_MS);
  }

  move(at: Touch): boolean {
    const { contact } = this;
    if (contact?.id !== at.pointerId) return false;
    if (this.disabled()) {
      this.clear();
      return true;
    }
    const dx = at.clientX - contact.startX,
      dy = at.clientY - contact.startY;
    const next = spaceDirection(dx, dy, this.direction, 16);
    this.follow(dx, dy);
    if (next) this.open = true;
    if (next !== this.direction) this.turn(next, () => (this.contact ? this.direction : null));
    return true;
  }

  up(at: Touch): boolean {
    if (this.contact?.id !== at.pointerId) return false;
    this.clear();
    return true;
  }
}
