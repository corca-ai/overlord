// Keys in pages beside each other: a finger draws the row aside, by one page at most.
import type { Pager } from './char-keys.svelte.ts';
import { boundedDragOffset, stepSnapIndex } from './vkb-gesture';

export class PageRow implements Pager {
  page = $state(0);
  /** How far the row is drawn to the left, in pixels. */
  x = $state(0);
  dragging = $state(false);
  /** Where each page is all in sight, as wide as things are now. */
  stops: () => readonly number[] = () => [0];

  constructor(page = 0) {
    this.page = page;
  }

  readonly index = (): number => this.page;

  /** The page it is at is all in sight, unless a finger is on it. */
  readonly settle = (): void => {
    if (!this.dragging) this.x = this.stops()[this.page] ?? 0;
  };

  turnTo(page: number): void {
    this.dragging = false;
    this.page = Math.max(0, Math.min(this.stops().length - 1, page));
    this.settle();
  }

  begin(): void {
    this.dragging = true;
  }

  drag(from: number, dx: number): void {
    this.x = boundedDragOffset(from, dx, this.stops());
  }

  end(from: number, dx: number): void {
    this.turnTo(stepSnapIndex(from, dx, this.stops().length));
  }

  cancel(): void {
    this.dragging = false;
    this.settle();
  }
}

/** Keeps the row in place while the box around it changes its size. */
export function keepSettled(row: PageRow, box: () => Element | undefined): () => void {
  const node = box();
  if (!node) return () => {};
  row.settle();
  const observer = new ResizeObserver(row.settle);
  observer.observe(node);
  return () => {
    observer.disconnect();
  };
}
