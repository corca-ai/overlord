/** --move in shape.css, for motion that runs in script. */
export const MOVE_MS = 200;
export function visibleFraction(offset: number, width: number): number {
  return width > 0 ? Math.max(0, Math.min(1, 1 - Math.abs(offset) / width)) : 0;
}
/** Adjacent faces share a cube center half a page behind the front surface. */
export function cubeTransform(offset: number, width: number, reducedMotion = false): string {
  if (reducedMotion || width <= 0) return `translate3d(${offset}px,0,0)`;
  const angle = Math.max(-1, Math.min(1, offset / width)) * 90;
  return `translateZ(${-width / 2}px) rotateY(${angle}deg) translateZ(${width / 2}px)`;
}

/** CSS ease-out (0,0,.58,1), shared by the outgoing face's WAAPI frames. */
export function cubeEase(t: number): number {
  if (t <= 0 || t >= 1) return Math.max(0, Math.min(1, t));
  let low = 0,
    high = 1;
  for (let i = 0; i < 18; i++) {
    const s = (low + high) / 2,
      x = 3 * (1 - s) * s * s * 0.58 + s * s * s;
    if (x < t) low = s;
    else high = s;
  }
  const s = (low + high) / 2;
  return 3 * (1 - s) * s * s + s * s * s;
}

export function clippedFraction(
  ...[left, right, viewportLeft, viewportRight, width]: [
    left: number,
    right: number,
    viewportLeft: number,
    viewportRight: number,
    width: number,
  ]
): number {
  return width > 0
    ? Math.min(1, Math.max(0, Math.min(right, viewportRight) - Math.max(left, viewportLeft)) / width)
    : 0;
}

/** Defocus each face according to its center's distance behind the front plane. */
export function cubeBlur(offset: number, width: number, reducedMotion = false): number {
  if (reducedMotion || width <= 0) return 0;
  const angle = (Math.min(1, Math.abs(offset) / width) * Math.PI) / 2;
  const depth = (width / 2) * (1 - Math.cos(angle));
  return Math.min(3, depth / 90);
}
