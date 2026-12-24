// Choosing a part of an image and copying it. An area is kept in the image's own pixels, so it
// stays on the same part of the picture while that is magnified or its frame changes size.
import type { Zoom } from './zoom';

export interface Size {
  width: number;
  height: number;
}
export interface Area extends Size {
  x: number;
  y: number;
}
interface Point {
  x: number;
  y: number;
}
/** Where the image's corner lies in its frame, and how many CSS pixels one of its own takes. */
export interface Placement {
  left: number;
  top: number;
  scale: number;
}
/** What a drag changes: the edges it names, the whole area, or a new one in its place. */
export const GRIPS = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'] as const;
export type Grip = (typeof GRIPS)[number] | 'move' | 'draw';

export function placement(frame: Size, laid: Size, natural: Size, zoom: Zoom): Placement {
  const width = laid.width * zoom.scale,
    height = laid.height * zoom.scale;
  return {
    left: (frame.width - width) / 2 + zoom.x,
    top: (frame.height - height) / 2 + zoom.y,
    scale: width / natural.width,
  };
}

const clamp = (value: number, max: number): number => Math.min(max, Math.max(0, value));

/** Whole pixels between two ends given in any order: at least one, all inside `room`. */
function span(a: number, b: number, room: number): [start: number, length: number] {
  const start = Math.min(room - 1, Math.round(clamp(Math.min(a, b), room)));
  return [start, Math.max(1, Math.round(clamp(Math.max(a, b), room)) - start)];
}

function between(a: Point, b: Point, natural: Size): Area {
  const [x, width] = span(a.x, b.x, natural.width),
    [y, height] = span(a.y, b.y, natural.height);
  return { x, y, width, height };
}

/** The area `start` becomes when `grip` is dragged from one point of the image to another.
 *  An edge pulled past the opposite one turns the area over. */
export function dragArea(start: Area, grip: Grip, [from, to]: readonly [Point, Point], natural: Size): Area {
  if (grip === 'draw') return between(from, to, natural);
  const dx = to.x - from.x,
    dy = to.y - from.y;
  if (grip === 'move') {
    const x = Math.round(clamp(start.x + dx, natural.width - start.width)),
      y = Math.round(clamp(start.y + dy, natural.height - start.height));
    return { ...start, x, y };
  }
  const pulled = (edge: string, by: number): number => (grip.includes(edge) ? by : 0);
  return between(
    { x: start.x + pulled('w', dx), y: start.y + pulled('n', dy) },
    { x: start.x + start.width + pulled('e', dx), y: start.y + start.height + pulled('s', dy) },
    natural,
  );
}

/** The middle of what can be seen of the image, for a finger to adjust. */
export function middleArea(frame: Size, at: Placement, natural: Size): Area {
  const seen = (start: number, room: number, length: number): [number, number] => {
    const from = clamp(-start / at.scale, length),
      to = clamp((room - start) / at.scale, length),
      margin = (to - from) * 0.15;
    return [from + margin, to - margin];
  };
  const [left, right] = seen(at.left, frame.width, natural.width),
    [top, bottom] = seen(at.top, frame.height, natural.height);
  return between({ x: left, y: top }, { x: right, y: bottom }, natural);
}

interface AreaDrag {
  placement: () => Placement | null;
  natural: () => Size;
  area: () => Area | null;
  change: (area: Area) => void;
  /** A drag begins, by a finger or pen (`touch`) or by a mouse. */
  begin: (touch: boolean) => void;
}

/** A press that moves less than this does not replace the area there is. */
const DRAW_FROM = 5;
const NOTHING: Area = { x: 0, y: 0, width: 0, height: 0 };

class DragController {
  private readonly down = new Set<number>();
  private drag: { id: number; grip: Grip; start: Area | null; from: Point; x: number; y: number } | null = null;
  private readonly node: HTMLElement;
  private readonly options: AreaDrag;

  constructor(node: HTMLElement, options: AreaDrag) {
    this.node = node;
    this.options = options;
  }

  private imagePoint(e: PointerEvent): Point | null {
    const at = this.options.placement(),
      box = this.node.getBoundingClientRect();
    return at && { x: (e.clientX - box.left - at.left) / at.scale, y: (e.clientY - box.top - at.top) / at.scale };
  }

  readonly press = (e: PointerEvent): void => {
    if (e.button !== 0) return;
    this.down.add(e.pointerId);
    if (this.down.size > 1) {
      if (this.drag?.start) this.options.change(this.drag.start);
      this.drag = null;
      return;
    }
    const from = this.imagePoint(e);
    if (!from) return;
    const held = e.target instanceof Element ? e.target.closest<HTMLElement>('[data-grip]') : null;
    const grip = (held?.dataset['grip'] ?? 'draw') as Grip;
    this.drag = { id: e.pointerId, grip, start: this.options.area(), from, x: e.clientX, y: e.clientY };
    this.options.begin(e.pointerType !== 'mouse');
  };

  readonly move = (e: PointerEvent): void => {
    const { drag, options } = this;
    if (drag?.id !== e.pointerId) return;
    const to = this.imagePoint(e);
    const near = Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < DRAW_FROM;
    if (!to || (drag.grip === 'draw' && near)) return;
    options.change(dragArea(drag.start ?? NOTHING, drag.grip, [drag.from, to], options.natural()));
  };

  readonly release = (e: PointerEvent): void => {
    this.down.delete(e.pointerId);
    if (this.drag?.id === e.pointerId) this.drag = null;
  };
}

/** One pointer changes the area. A second one ends that: two fingers magnify the image. */
export function attachAreaDrag(node: HTMLElement, options: AreaDrag): () => void {
  const drag = new DragController(node, options);
  const listeners = new AbortController();
  const { signal } = listeners;
  node.addEventListener('pointerdown', drag.press, { signal });
  node.addEventListener('pointermove', drag.move, { signal });
  for (const end of ['pointerup', 'pointercancel'] as const) node.addEventListener(end, drag.release, { signal });
  return () => listeners.abort();
}

/** The most pixels Safari gives a canvas on a phone. */
const MAX_PIXELS = 16_777_216;

/** The size of the copy: the image's own pixels, or as sharp as it is on screen (`sharp`)
 *  for a drawing, which has none; and no more than a canvas can hold. */
export function copySize(area: Size, sharp = 1): Size {
  const scale = Math.min(Math.max(1, sharp), Math.sqrt(MAX_PIXELS / (area.width * area.height)));
  const side = (length: number): number => Math.max(1, Math.floor(length * scale));
  return { width: side(area.width), height: side(area.height) };
}

function cut(image: HTMLImageElement, area: Area, size: Size): Promise<Blob> {
  const canvas = Object.assign(document.createElement('canvas'), size);
  const { x, y, width, height } = area;
  canvas.getContext('2d')?.drawImage(image, x, y, width, height, 0, 0, size.width, size.height);
  return new Promise((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (blob) resolve(blob);
      else reject(new Error('the image could not be drawn'));
    }, 'image/png');
  });
}

/** Copies that part of the image as a PNG. The write begins at once and its content follows:
 *  Safari refuses one that begins after the press that asked for it. */
export async function copyArea(image: HTMLImageElement, area: Area, sharp?: number): Promise<void> {
  const png = cut(image, area, copySize(area, sharp));
  await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
}
