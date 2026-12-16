import { HEADROOM_COLORS } from './headroom-colors';
import { number, record } from './protocol';
export interface Sample {
  seq: number;
  at: number;
  cpu: number | null;
  gpu: number | null;
  mem: number | null;
}
interface Disk {
  available: number;
  total: number;
}
export interface Metrics {
  disk: Disk | null;
  capacity: number;
  memTotal: number;
  samples: Sample[];
}
function parseDisk(value: unknown): Disk | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  const { available, total } = record(value);
  if (typeof available !== 'number' || typeof total !== 'number') return null;
  if (!Number.isFinite(total) || total <= 0 || !(available >= 0 && available <= total)) return null;
  return { available, total };
}
export function diskGauge(disk: Disk | null): { used: number; color: string } {
  if (!disk) return { used: 0, color: 'transparent' };
  const free = disk.available / disk.total;
  const color = free <= 0.1 ? HEADROOM_COLORS.low : free >= 0.25 ? HEADROOM_COLORS.high : HEADROOM_COLORS.normal;
  return { used: ((disk.total - disk.available) / disk.total) * 100, color };
}
export function diskLabel(bytes: number): string {
  if (bytes === 0) return '0 B';
  if (bytes < 1e6) return '<1 MB';
  const [size, unit] = bytes >= 1e12 ? [bytes / 1e12, 'TB'] : bytes >= 1e9 ? [bytes / 1e9, 'GB'] : [bytes / 1e6, 'MB'];
  const precision = size < 10 ? 10 : 1;
  return Math.floor(size * precision) / precision + ' ' + unit;
}
const percent = (v: unknown): number | null => (v == null ? null : Math.max(0, Math.min(100, number(v))));
export function parseMetrics(v: unknown): Metrics {
  const r = record(v),
    list = r['samples'];
  if (!Array.isArray(list)) throw new Error('invalid samples');
  // Capacity bounds how much history is kept; never let a peer's value disable the trim.
  const capacity = Math.max(1, Math.min(100_000, Math.floor(number(r['capacity']))));
  return {
    capacity,
    disk: parseDisk(r['disk']),
    memTotal: number(r['mem_total']),
    samples: list.map((item): Sample => {
      const s = record(item);
      return {
        seq: number(s['seq']),
        at: number(s['at']),
        cpu: percent(s['cpu']),
        gpu: percent(s['gpu']),
        mem: percent(s['mem']),
      };
    }),
  };
}
/** Appends an incremental response. A daemon restart resets seq, so its history replaces ours. */
export function merge(old: Metrics | null, next: Metrics): Metrics {
  if (old && next.samples.length === 0 && old.capacity === next.capacity) {
    return old.memTotal === next.memTotal &&
      old.disk?.available === next.disk?.available &&
      old.disk?.total === next.disk?.total
      ? old
      : { ...next, samples: old.samples };
  }
  const first = next.samples[0];
  const restarted = !old || (first !== undefined && first.seq <= (old.samples.at(-1)?.seq ?? 0));
  const samples = restarted ? next.samples : [...old.samples, ...next.samples];
  return { ...next, samples: samples.slice(-next.capacity) };
}
/** Max per bucket: a short spike must stay visible after downsampling to the sparkline width. */
export function bucket(
  ...[samples, key, points, capacity, now]: [
    samples: readonly Sample[],
    key: 'cpu' | 'gpu' | 'mem',
    points: number,
    capacity: number,
    now: number,
  ]
): (number | null)[] {
  const out: (number | null)[] = Array.from({ length: points }, () => null);
  const duration = capacity * 5000;
  const start = Math.floor(now / 5000) * 5000 - duration + 5000;
  samples.forEach((s) => {
    const v = s[key],
      at = Math.floor(((s.at - start) * points) / duration);
    if (v !== null && at >= 0 && at < points) out[at] = Math.max(out[at] ?? 0, v);
  });
  return out;
}
function fillLinear(out: (number | null)[], left: number, right: number): void {
  const start = out[left];
  const end = out[right];
  if (start == null || end == null) return;
  const span = right - left;
  for (let j = left + 1; j < right; j++) out[j] = start + ((end - start) * (j - left)) / span;
}
/** Linearly interpolates short interior missing runs (up to `maxGap` buckets), keeping longer gaps unshaded. */
export function interpolate(values: readonly (number | null)[], maxGap = 2): (number | null)[] {
  const out = [...values];
  let prev = -1;
  for (let i = 0; i < out.length; i++) {
    if (out[i] == null) continue;
    const gap = i - prev - 1;
    if (prev >= 0 && gap > 0 && gap <= maxGap) fillLinear(out, prev, i);
    prev = i;
  }
  return out;
}
