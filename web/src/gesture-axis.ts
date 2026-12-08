export type GestureAxis = 'pending' | 'horizontal' | 'vertical';
/** Ignore tap jitter, then lock by the initial angle. Near 45°, wait a little
 * longer to avoid letting a single noisy sample choose the wrong axis. */
export function gestureAxis(dx: number, dy: number): GestureAxis {
  const x = Math.abs(dx),
    y = Math.abs(dy),
    distance = Math.hypot(x, y);
  if (distance < 12) return 'pending';
  if (x > y * 1.2) return 'horizontal';
  if (y > x * 1.2) return 'vertical';
  if (distance < 24) return 'pending';
  return x > y ? 'horizontal' : 'vertical';
}
