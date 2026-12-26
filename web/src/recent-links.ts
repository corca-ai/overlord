import type { RecentLink } from './protocol';

export interface RailLink extends RecentLink {
  pinned: boolean;
}

const PIN_STORAGE_KEY = 'overlord:pinned-links:v1';
const MAX_SCOPES = 40;
const MAX_PINS_PER_SCOPE = 50;

export function itemKey(item: RecentLink): string {
  return `${item.kind}:${item.target}`;
}

export function baseName(path: string): string {
  const clean = path.replace(/\/+$/, '');
  const idx = clean.lastIndexOf('/');
  return idx >= 0 ? clean.slice(idx + 1) : clean;
}

function parentAndBase(path: string): string {
  const clean = path.replace(/\/+$/, '');
  const parts = clean.split('/').filter(Boolean);
  return parts.length >= 2 ? `${parts.at(-2)}/${parts.at(-1)}` : clean;
}

export function countDuplicateBases(links: readonly RecentLink[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const item of links) {
    if (item.kind !== 'file') continue;
    const b = baseName(item.target);
    counts.set(b, (counts.get(b) ?? 0) + 1);
  }
  return counts;
}

export function formatChipLabel(item: RecentLink, dupBases: ReadonlyMap<string, number>): string {
  if (item.kind === 'file') {
    const b = baseName(item.target);
    return (dupBases.get(b) ?? 0) > 1 ? parentAndBase(item.target) : b;
  }
  try {
    const u = new URL(item.target);
    const host = u.hostname.replace(/^www\./, '');
    const path = u.pathname === '/' ? '' : u.pathname;
    const full = host + path;
    if (full.length <= 30) return full;
    const segs = path.split('/').filter(Boolean);
    return segs.length >= 2 ? `${host}/…/${segs.at(-2)}/${segs.at(-1)}` : full;
  } catch {
    return item.target;
  }
}

export function formatSubPath(item: RecentLink): string {
  if (item.kind === 'url') {
    return item.target.replace(/^https?:\/\//, '');
  }
  const clean = item.target.replace(/\/+$/, '');
  const idx = clean.lastIndexOf('/');
  return idx > 0 ? clean.slice(0, idx) : clean;
}

function isStoredLink(v: unknown): v is RecentLink {
  if (!v || typeof v !== 'object') return false;
  const r = v as Record<string, unknown>;
  return (r['kind'] === 'file' || r['kind'] === 'url') && typeof r['target'] === 'string' && r['target'].length > 0;
}

function readPinStore(): Record<string, RecentLink[]> {
  try {
    const raw = localStorage.getItem(PIN_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const out: Record<string, RecentLink[]> = {};
    for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
      if (!Array.isArray(v)) continue;
      const items = v.filter(isStoredLink).map((x) => ({ kind: x.kind, target: x.target }));
      if (items.length > 0) out[k] = items.slice(0, MAX_PINS_PER_SCOPE);
    }
    return out;
  } catch {
    return {};
  }
}

const pinWatchers = new Set<() => void>();

/** Tells of pins changed by another terminal of this page, or by another page. */
export function watchPinnedLinks(changed: () => void): () => void {
  const stored = (e: StorageEvent): void => {
    if (e.key === PIN_STORAGE_KEY) changed();
  };
  pinWatchers.add(changed);
  window.addEventListener('storage', stored);
  return () => {
    pinWatchers.delete(changed);
    window.removeEventListener('storage', stored);
  };
}

export function loadPinnedLinks(scope: string): RecentLink[] {
  if (!scope) return [];
  return readPinStore()[scope] ?? [];
}

export function savePinnedLinks(scope: string, items: readonly RecentLink[]): void {
  if (!scope) return;
  try {
    const store = readPinStore();
    delete store[scope];
    if (items.length > 0) {
      store[scope] = items.slice(0, MAX_PINS_PER_SCOPE).map((x) => ({ kind: x.kind, target: x.target }));
    }
    const keys = Object.keys(store);
    while (keys.length > MAX_SCOPES) {
      const oldest = keys.shift();
      if (oldest) delete store[oldest];
    }
    localStorage.setItem(PIN_STORAGE_KEY, JSON.stringify(store));
    for (const changed of pinWatchers) changed();
  } catch {
    /* localStorage unavailable */
  }
}

export function togglePinnedLink(pinned: readonly RecentLink[], item: RecentLink): RecentLink[] {
  const key = itemKey(item);
  if (pinned.some((p) => itemKey(p) === key)) {
    return pinned.filter((p) => itemKey(p) !== key);
  }
  return [{ kind: item.kind, target: item.target }, ...pinned].slice(0, MAX_PINS_PER_SCOPE);
}

export function mergeRailLinks(pinned: readonly RecentLink[], recent: readonly RecentLink[]): RailLink[] {
  const recentByKey = new Map(recent.map((r) => [itemKey(r), r]));
  const seen = new Set<string>();
  const out: RailLink[] = [];
  for (const p of pinned) {
    const key = itemKey(p);
    if (seen.has(key)) continue;
    seen.add(key);
    const live = recentByKey.get(key);
    out.push({ kind: p.kind, target: p.target, ...(live?.currentTurn ? { currentTurn: true } : {}), pinned: true });
  }
  for (const r of recent) {
    const key = itemKey(r);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ ...r, pinned: false });
  }
  return out;
}

export function matchesLinkQuery(item: RecentLink, query: string): boolean {
  const tokens = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return true;
  const target = item.target.toLowerCase();
  return tokens.every((tok) => target.includes(tok));
}

export function partitionLinks(
  pinned: readonly RecentLink[],
  recent: readonly RecentLink[],
  query: string,
): { pinned: RailLink[]; recent: RailLink[] } {
  const merged = mergeRailLinks(pinned, recent).filter((item) => matchesLinkQuery(item, query));
  return {
    pinned: merged.filter((item) => item.pinned),
    recent: merged.filter((item) => !item.pinned),
  };
}

export function formatInsertedTarget(target: string): string {
  if (!/\s/.test(target)) return `${target} `;
  return `'${target.replaceAll("'", "'\\''")}' `;
}

export function isPointInDropTarget(
  x: number,
  y: number,
  rect: { left: number; right: number; top: number; bottom: number },
  padTop = 8,
): boolean {
  return x >= rect.left && x <= rect.right && y >= rect.top - padTop && y <= rect.bottom;
}

export function clampMenuPosition(x: number, y: number, vw: number, vh: number): { left: number; top: number } {
  const menuW = 204;
  const menuH = 148;
  const left = Math.max(8, Math.min(x - menuW / 2, vw - menuW - 8));
  const preferTop = y - menuH - 10;
  const top = preferTop >= 8 ? preferTop : Math.max(8, Math.min(y + 10, vh - menuH - 8));
  return { left, top };
}
