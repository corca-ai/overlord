// The terminals as faces of a turning block: the one in front, the one a finger or a click
// is turning to, and a few that were left and are kept warm behind them.
import { tick } from 'svelte';
import type { Fleet, Selection } from './fleet.svelte.ts';
import type { Peer, Session } from './protocol';
import { cubeEase } from './swipe-motion';
import { loopNeighbor } from './tree-order';
import { mergeVisiblePages, touchWarmPanes } from './warm-panes';

type Direction = -1 | 0 | 1;
interface Swipe {
  target: Selection;
  direction: -1 | 1;
  offset: number;
  width: number;
  dragging: boolean;
  committed: boolean;
}
interface Turn {
  from: Selection;
  target: Selection;
  direction: -1 | 1;
  width: number;
  offset: number;
  complete: boolean;
  ready: boolean;
}
interface Place {
  selected: () => Selection | null;
  /** The panes in the order of the list, and where the one in front is in it. */
  navigation: () => readonly { h: Peer; s: Session }[];
  index: () => number;
}
const TURN_MS = 220;

export const same = (a: Selection | null, b: Selection | null): boolean =>
  !!a && !!b && a.host.name === b.host.name && a.pane === b.pane;

export class Deck {
  /** Where the terminal in front came from. */
  entry = $state<Direction>(0);
  node = $state<HTMLDivElement>();
  private swipe = $state<Swipe | null>(null);
  private turn = $state<Turn | null>(null);
  private warm = $state<Selection[]>([]);
  private frame = 0;
  private version = 0;
  private readonly fleet: Fleet;
  private readonly place: Place;
  private readonly visible = $derived.by((): Selection[] => {
    if (this.turn) return [this.turn.from, this.turn.target];
    const selected = this.place.selected();
    if (!selected) return [];
    return [selected, ...(this.swipe && !same(selected, this.swipe.target) ? [this.swipe.target] : [])];
  });
  readonly pages = $derived.by(() => (this.place.selected() ? mergeVisiblePages(this.visible, this.warm) : []));

  constructor(fleet: Fleet, place: Place) {
    this.fleet = fleet;
    this.place = place;
  }

  cancelTurn(): void {
    cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.version++;
    this.turn = null;
  }

  /** The deck was given another size, for which a turn under way was not made. */
  resized(): void {
    if (this.turn && this.node && Math.abs(this.node.clientWidth - this.turn.width) > 1) this.cancelTurn();
  }

  neighbor(direction: -1 | 1): Selection | null {
    const row = loopNeighbor(this.place.navigation(), this.place.index(), direction);
    const host = row && this.fleet.byName(row.h.name);
    return host ? { host, pane: row.s.pane } : null;
  }

  drag(from: Selection, offset: number, width: number, dragging: boolean): void {
    if (!same(from, this.place.selected())) return;
    const direction = offset < 0 ? 1 : -1;
    const target = dragging && offset && this.place.index() >= 0 ? this.neighbor(direction) : null;
    this.swipe = target && { target, direction, offset, width, dragging: true, committed: false };
  }

  /** The finger let go far enough: what it dragged in becomes the terminal in front. */
  commit(next: Selection): void {
    if (this.swipe && same(this.swipe.target, next)) this.swipe = { ...this.swipe, committed: true, dragging: false };
  }

  /** Another terminal, or none, is in front now. */
  enter(next: Selection | null, direction: Direction): void {
    this.cancelTurn();
    if (!direction || (this.swipe && !same(this.swipe.target, next))) this.swipe = null;
    this.entry = direction;
    if (next) this.warm = touchWarmPanes(this.warm, next);
  }

  arrived(target: Selection): void {
    if (this.turn && same(this.turn.target, target)) {
      if (this.turn.complete) this.cancelTurn();
      else this.turn = { ...this.turn, ready: true };
    }
    if (this.swipe?.committed && same(this.swipe.target, target)) this.swipe = null;
  }

  turnTo(from: Selection, target: Selection, direction: -1 | 1): void {
    const width = this.node?.clientWidth ?? 0;
    if (width <= 0) return;
    this.turn = { from, target, direction, width, offset: 0, complete: false, ready: false };
    const version = this.version;
    let start: number | null = null;
    const step = (time: number): void => {
      if (version !== this.version || !this.turn) return;
      start ??= time;
      const progress = Math.min(1, (time - start) / TURN_MS);
      this.turn = { ...this.turn, offset: -direction * width * cubeEase(progress), complete: progress === 1 };
      if (progress < 1) this.frame = requestAnimationFrame(step);
      else if (this.turn.ready) this.cancelTurn();
    };
    void tick().then(() => {
      if (version === this.version && this.turn) this.frame = requestAnimationFrame(step);
    });
  }

  // How a terminal stands on the block right now. One answer per question, not one object of
  // them all: that would be new in every frame of a turn, and with it all that a terminal shows.

  current(target: Selection): boolean {
    return same(target, this.place.selected());
  }

  private turning(target: Selection): boolean {
    return this.turn !== null && (same(target, this.turn.from) || same(target, this.turn.target));
  }

  /** It is the one coming in. */
  sliding(target: Selection): boolean {
    return same(target, (this.turn ?? this.swipe)?.target ?? null);
  }

  preview(target: Selection): boolean {
    return !this.current(target) && (this.turning(target) || this.sliding(target));
  }

  parked(target: Selection): boolean {
    return !this.current(target) && !this.preview(target);
  }

  entryDirection(target: Selection): Direction {
    return this.sliding(target) ? ((this.turn ?? this.swipe)?.direction ?? 0) : this.entry;
  }

  rotationOffset(target: Selection): number | undefined {
    const { turn } = this;
    if (!turn || !this.turning(target)) return undefined;
    return same(target, turn.from) ? turn.offset : turn.direction * turn.width + turn.offset;
  }

  slideOffset(target: Selection): number {
    const { swipe } = this;
    return swipe && !swipe.committed && this.sliding(target) ? swipe.direction * swipe.width + swipe.offset : 0;
  }

  slideDragging(target: Selection): boolean {
    return this.turn !== null || (this.sliding(target) && this.swipe?.dragging === true);
  }
}
