// Zooming and panning an image inside a frame. `x`,`y` move the image's centre
// away from the frame's centre, in CSS pixels; at scale 1 the image is shown as
// laid out (fitted to the frame). Pure, so it can be unit tested.
export interface Zoom {
  scale: number;
  x: number;
  y: number;
}
/** The frame, the image as laid out at scale 1, and how far it may be magnified. */
export interface Frame {
  width: number;
  height: number;
  image: { width: number; height: number };
  max: number;
}
export const FIT: Zoom = { scale: 1, x: 0, y: 0 };

/** Never smaller than fitted, never past `max`, and never dragged off: an image
 *  smaller than the frame stays centred, a larger one keeps the frame covered. */
export function clampZoom(zoom: Zoom, frame: Frame): Zoom {
  const scale = Math.min(Math.max(1, frame.max), Math.max(1, zoom.scale));
  const reach = (shown: number, room: number): number => Math.max(0, (shown * scale - room) / 2);
  const x = reach(frame.image.width, frame.width),
    y = reach(frame.image.height, frame.height);
  return { scale, x: Math.min(x, Math.max(-x, zoom.x)), y: Math.min(y, Math.max(-y, zoom.y)) };
}
/** Magnifies by `factor` keeping the image point under `at` (from the frame's centre) where it is. */
export function zoomAt(zoom: Zoom, factor: number, at: { x: number; y: number }, frame: Frame): Zoom {
  const scale = Math.min(Math.max(1, frame.max), Math.max(1, zoom.scale * factor)),
    ratio = scale / zoom.scale;
  return clampZoom({ scale, x: at.x - (at.x - zoom.x) * ratio, y: at.y - (at.y - zoom.y) * ratio }, frame);
}
export const panBy = (zoom: Zoom, dx: number, dy: number, frame: Frame): Zoom =>
  clampZoom({ scale: zoom.scale, x: zoom.x + dx, y: zoom.y + dy }, frame);
/** How far a fitted image can usefully be magnified: to four times its own pixels, and at least four times the fit. */
export const maxZoom = (natural: number, shown: number): number => Math.max(4, shown > 0 ? (natural / shown) * 4 : 4);

type Point = { x: number; y: number };

interface ZoomState {
  node: HTMLElement;
  pointers: Map<number, Point>;
  moved: boolean;
  tapped: { at: number; x: number; y: number };
  getZoom: () => Zoom;
  setZoom: (next: Zoom) => void;
  held: () => boolean;
}

function imageFrame(node: HTMLElement): Frame | null {
  const image = node.querySelector('img');
  if (!image?.naturalWidth) return null;
  return {
    width: node.clientWidth,
    height: node.clientHeight,
    image: { width: image.clientWidth, height: image.clientHeight },
    max: maxZoom(image.naturalWidth, image.clientWidth),
  };
}

function centredPoint(node: HTMLElement, x: number, y: number): Point {
  const box = node.getBoundingClientRect();
  return { x: x - box.left - box.width / 2, y: y - box.top - box.height / 2 };
}

function pinchZoom(node: HTMLElement, zoom: Zoom, move: { last: Point; now: Point; other: Point }, frame: Frame): Zoom {
  const { last, now, other } = move;
  const before = Math.hypot(last.x - other.x, last.y - other.y);
  const after = Math.hypot(now.x - other.x, now.y - other.y);
  const mid = centredPoint(node, (now.x + other.x) / 2, (now.y + other.y) / 2);
  const scaled = before > 0 ? zoomAt(zoom, after / before, mid, frame) : zoom;
  return panBy(scaled, (now.x - last.x) / 2, (now.y - last.y) / 2, frame);
}

function handleZoomDown(s: ZoomState, e: PointerEvent): void {
  if (e.button !== 0) return;
  e.preventDefault();
  s.pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  s.moved = s.pointers.size > 1;
  try {
    s.node.setPointerCapture(e.pointerId);
  } catch {
    /* synthetic pointer */
  }
}

function handleZoomMove(s: ZoomState, e: PointerEvent): void {
  const last = s.pointers.get(e.pointerId);
  const frame = imageFrame(s.node);
  if (!last || !frame) return;
  const now = { x: e.clientX, y: e.clientY };
  s.pointers.set(e.pointerId, now);
  if (Math.hypot(now.x - last.x, now.y - last.y) > 3) s.moved = true;
  const other = [...s.pointers].find(([id]) => id !== e.pointerId)?.[1];
  if (!other) {
    if (!s.held()) s.setZoom(panBy(s.getZoom(), now.x - last.x, now.y - last.y, frame));
    return;
  }
  s.setZoom(pinchZoom(s.node, s.getZoom(), { last, now, other }, frame));
}

function handleZoomUp(s: ZoomState, e: PointerEvent): void {
  // Where the pointer was last seen: WebKit can end a touch without a position.
  const at = s.pointers.get(e.pointerId);
  if (!at || !s.pointers.delete(e.pointerId) || s.pointers.size || s.moved || e.type === 'pointercancel' || s.held())
    return;
  const frame = imageFrame(s.node);
  const again = e.timeStamp - s.tapped.at < 350 && Math.hypot(at.x - s.tapped.x, at.y - s.tapped.y) < 30;
  s.tapped = again ? { at: -Infinity, x: 0, y: 0 } : { at: e.timeStamp, x: at.x, y: at.y };
  if (!again || !frame) return;
  const cur = s.getZoom();
  s.setZoom(cur.scale > 1 ? FIT : zoomAt(FIT, Math.min(frame.max, 2.5), centredPoint(s.node, at.x, at.y), frame));
}

function handleZoomWheel(s: ZoomState, e: WheelEvent): void {
  const frame = imageFrame(s.node);
  if (!frame) return;
  e.preventDefault();
  // A trackpad pinch arrives as a wheel with Ctrl held, in finer steps.
  const factor = Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0018) * (e.deltaMode === 1 ? 30 : 1));
  s.setZoom(zoomAt(s.getZoom(), factor, centredPoint(s.node, e.clientX, e.clientY), frame));
}

function handleZoomLost(s: ZoomState, e: PointerEvent): void {
  if (e.target === s.node) s.pointers.delete(e.pointerId);
}

/** Wheel and pinch magnify about the pointer; drag pans a magnified image; double-tap toggles zoom.
 *  While `held`, one pointer alone does neither: it has something else to do. */
export function attachImageZoom(
  node: HTMLElement,
  getZoom: () => Zoom,
  setZoom: (next: Zoom) => void,
  held: () => boolean = () => false,
): { destroy: () => void } {
  const s: ZoomState = {
    node,
    pointers: new Map(),
    moved: false,
    tapped: { at: -Infinity, x: 0, y: 0 },
    getZoom,
    setZoom,
    held,
  };
  const ctrl = new AbortController();
  const { signal } = ctrl;
  node.addEventListener('pointerdown', handleZoomDown.bind(null, s), { signal });
  node.addEventListener('pointermove', handleZoomMove.bind(null, s), { signal });
  node.addEventListener('pointerup', handleZoomUp.bind(null, s), { signal });
  node.addEventListener('pointercancel', handleZoomUp.bind(null, s), { signal });
  node.addEventListener('lostpointercapture', handleZoomLost.bind(null, s), { signal });
  node.addEventListener('wheel', handleZoomWheel.bind(null, s), { passive: false, signal });
  return { destroy: () => ctrl.abort() };
}
