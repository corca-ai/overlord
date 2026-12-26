import { isPointInDropTarget, type RailLink } from './recent-links';

export interface DragVisual {
  label: string;
  x: number;
  y: number;
  overDrop: boolean;
}

export interface ChipGestureCallbacks {
  onDragChange: (state: DragVisual | null) => void;
  onDrop: (item: RailLink) => void;
  onLongPress: (item: RailLink, x: number, y: number) => void;
}

export interface ChipGestureController {
  start: (e: PointerEvent, item: RailLink, label: string) => void;
  consumeClick: () => boolean;
  destroy: () => void;
}

const LONG_PRESS_MS = 450;

function findDropTarget(x: number, y: number): HTMLElement | null {
  const vkb = document.querySelector<HTMLElement>('.vkb-dock');
  if (vkb) {
    return isPointInDropTarget(x, y, vkb.getBoundingClientRect(), 10) ? vkb : null;
  }
  // Terminals that are kept open behind it have surfaces too.
  const surface = document.querySelector<HTMLElement>('#detail:not(.parked) .terminal-surface');
  return surface && isPointInDropTarget(x, y, surface.getBoundingClientRect(), 6) ? surface : null;
}

function setDropHighlight(prev: HTMLElement | null, next: HTMLElement | null): HTMLElement | null {
  if (prev === next) return prev;
  prev?.removeAttribute('data-chip-drop');
  next?.setAttribute('data-chip-drop', 'true');
  return next;
}

class ChipGesture implements ChipGestureController {
  private cb: ChipGestureCallbacks;
  private activeId: number | null = null;
  private activeItem: RailLink | null = null;
  private activeLabel = '';
  private pointerType = 'mouse';
  private startX = 0;
  private startY = 0;
  private dragging = false;
  private suppressClick = false;
  private dropTarget: HTMLElement | null = null;
  private holdTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(cb: ChipGestureCallbacks) {
    this.cb = cb;
  }

  private onMove = (e: PointerEvent): void => {
    if (e.pointerId !== this.activeId || !this.activeItem) return;
    const dx = e.clientX - this.startX;
    const dy = e.clientY - this.startY;
    if (Math.hypot(dx, dy) > 8) this.clearHold();
    if (!this.dragging && !this.tryBeginDrag(dx, dy)) return;
    this.dropTarget = setDropHighlight(this.dropTarget, findDropTarget(e.clientX, e.clientY));
    this.cb.onDragChange({ label: this.activeLabel, x: e.clientX, y: e.clientY, overDrop: this.dropTarget !== null });
  };

  private onEnd = (e: PointerEvent): void => {
    if (e.pointerId !== this.activeId) return;
    const dropped = this.dragging && e.type === 'pointerup' && this.dropTarget !== null ? this.activeItem : null;
    if (this.dragging) this.suppressClick = true;
    this.destroy();
    if (dropped) this.cb.onDrop(dropped);
  };

  private clearHold(): void {
    clearTimeout(this.holdTimer);
    this.holdTimer = undefined;
  }

  private tryBeginDrag(dx: number, dy: number): boolean {
    const isTouch = this.pointerType !== 'mouse';
    if (isTouch && Math.abs(dx) > 10 && Math.abs(dx) >= dy) {
      this.destroy();
      return false;
    }
    const begin = isTouch ? dy > 14 && dy > Math.abs(dx) * 1.15 : Math.hypot(dx, dy) > 8;
    if (!begin) return false;
    this.dragging = true;
    return true;
  }

  private armHold(): void {
    this.holdTimer = setTimeout(() => {
      if (!this.activeItem || this.dragging) return;
      const held = this.activeItem;
      const { startX, startY } = this;
      this.suppressClick = true;
      navigator.vibrate?.(10);
      this.destroy();
      this.cb.onLongPress(held, startX, startY);
    }, LONG_PRESS_MS);
  }

  start(e: PointerEvent, item: RailLink, label: string): void {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    this.destroy();
    this.activeId = e.pointerId;
    this.activeItem = item;
    this.activeLabel = label;
    this.pointerType = e.pointerType;
    this.startX = e.clientX;
    this.startY = e.clientY;
    this.suppressClick = false;
    if (this.pointerType !== 'mouse') this.armHold();
    window.addEventListener('pointermove', this.onMove, { passive: true });
    window.addEventListener('pointerup', this.onEnd);
    window.addEventListener('pointercancel', this.onEnd);
  }

  consumeClick(): boolean {
    if (!this.suppressClick) return false;
    this.suppressClick = false;
    return true;
  }

  destroy(): void {
    this.clearHold();
    this.dropTarget = setDropHighlight(this.dropTarget, null);
    window.removeEventListener('pointermove', this.onMove);
    window.removeEventListener('pointerup', this.onEnd);
    window.removeEventListener('pointercancel', this.onEnd);
    this.activeId = null;
    this.activeItem = null;
    this.dragging = false;
    this.cb.onDragChange(null);
  }
}

export function createChipGesture(cb: ChipGestureCallbacks): ChipGestureController {
  return new ChipGesture(cb);
}

export function portalToBody(node: HTMLElement): { destroy: () => void } {
  document.body.appendChild(node);
  return {
    destroy() {
      node.remove();
    },
  };
}
