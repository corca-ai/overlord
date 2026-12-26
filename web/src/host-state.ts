import { clock, STORE } from './format';
import { api, number, parsePeers, parseSessions, record } from './protocol';
import type { Peer, Session, Sessions, TailPeer } from './protocol';
import { parseQuotas } from './quotas';
import type { Quotas } from './quotas';

export interface Host extends Peer {
  lastRaw: string;
  etag: string;
  connected: boolean;
  savedAt: number;
  fails: number;
  error: string | null;
  timer: ReturnType<typeof setTimeout> | undefined;
  polling: boolean;
  mutation: number;
  metricsTimer: ReturnType<typeof setTimeout> | undefined;
  metricsBusy: boolean;
}

export const STATE_ORDER: Readonly<Record<string, number>> = {
  needs_you: 0,
  error: 1,
  working: 2,
  running: 3,
  idle: 4,
};

const BACKOFF = [5000, 10000, 20000, 30000];

export function backoffMs(fails: number): number {
  return BACKOFF[Math.max(0, Math.min(fails, BACKOFF.length) - 1)] ?? 30000;
}

export function isHostFailed(host: { error: string | null; fails: number }): boolean {
  return !!host.error && host.fails >= 3;
}

export function isHostOnline(host: { error: string | null; fails: number; connected: boolean }): boolean {
  return !isHostFailed(host) && host.connected;
}

function failureReason(error: string | null, peer?: TailPeer): string {
  if (peer?.online === false) {
    return `asleep/offline${peer.last_seen ? ' since ' + clock(Date.parse(peer.last_seen)) : ''}`;
  }
  if (peer?.online === true) return `on tailnet, overlord not responding (${error})`;
  return `unreachable (${error})`;
}

export function hostConnectionNotice(
  host: { name: string; error: string | null; fails: number; connected?: boolean; savedAt: number },
  peer?: TailPeer,
  lastOk?: number,
): string {
  if (!isHostFailed(host)) return '';
  const last = lastOk || host.savedAt;
  const reason = failureReason(host.error, peer);
  return `${host.name}: ${reason}${last ? ` · data ${clock(last)}` : ''} · retry ${backoffMs(host.fails) / 1000}s`;
}

export function sortSessionRows<H>(rows: { h: H; s: Session; live: boolean }[]): { h: H; s: Session; live: boolean }[] {
  return [...rows]
    .sort(
      (a, b) =>
        Number(b.live) - Number(a.live) ||
        (STATE_ORDER[a.s.state] ?? 9) - (STATE_ORDER[b.s.state] ?? 9) ||
        b.s.state_at - a.s.state_at,
    )
    .reverse();
}

function isSessionUnread(s: Session): boolean {
  return s.unseen || s.state === 'needs_you' || s.pendingQuestions > 0;
}

export function countUnreadSessions(
  hosts: readonly { online: boolean; sessions?: readonly Session[] | undefined }[],
): number {
  return hosts.reduce((n, h) => n + (h.online ? (h.sessions?.filter(isSessionUnread).length ?? 0) : 0), 0);
}

export function sessionPollInterval(opts: {
  listVisible: boolean;
  focused: boolean;
  hasActive: boolean;
  anyBusy?: boolean;
}): number {
  if (!opts.listVisible && !opts.hasActive) return 15_000;
  if (!opts.focused) return 12_000;
  return opts.anyBusy === false ? 10_000 : 5000;
}

export function hasActiveSessions(sessions?: readonly Session[]): boolean {
  return sessions?.some((s) => s.state === 'working' || s.state === 'needs_you' || s.pendingQuestions > 0) ?? true;
}

export async function fetchHostSessions(
  url: string,
  etag: string,
  /** How long ago whoever is at this page did something, or null if nobody is. */
  idle: number | null,
): Promise<{ data: Sessions | null; etag: string }> {
  const params: string[] = [];
  if (idle !== null) params.push('active=1', `idle=${idle}`);
  if (etag) params.push(`etag=${encodeURIComponent(etag)}`);
  const path = params.length ? `/api/sessions?${params.join('&')}` : '/api/sessions';
  const ctl = new AbortController();
  const timer = setTimeout(() => {
    ctl.abort();
  }, 6000);
  try {
    const res = await fetch(url + path, { signal: ctl.signal });
    const nextTag = res.headers.get('ETag');
    if (res.status === 304) return { data: null, etag: nextTag ?? etag };
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return { data: parseSessions(await res.json()), etag: nextTag ?? '' };
  } finally {
    clearTimeout(timer);
  }
}

/** The daemon keeps every sample, so asking less often only delays the graphs. */
export function metricsPollInterval(focused: boolean, touch: boolean): number {
  if (touch) return 30_000;
  return focused ? 5000 : 20_000;
}

export function hasShortRunningTask(rows: readonly { live: boolean; s: Session }[], now: number): boolean {
  return rows.some(
    (r) => r.live && r.s.task !== null && r.s.task.finished_at === null && now - r.s.task.started_at < 60_000,
  );
}

export function saveCachedSessions(name: string, data: Sessions, lastOk: number): void {
  try {
    localStorage.setItem(STORE + name, JSON.stringify({ data, lastOk }));
  } catch {
    /* quota */
  }
}

export function saveCachedQuotas(name: string, data: Quotas): void {
  try {
    localStorage.setItem(STORE + 'quotas:' + name, JSON.stringify(data));
  } catch {
    /* quota */
  }
}

export function createHost(peer: Peer): { host: Host; data: Sessions | null } {
  const host: Host = {
    ...peer,
    lastRaw: '',
    etag: '',
    connected: false,
    savedAt: 0,
    fails: 0,
    error: null,
    timer: undefined,
    polling: false,
    mutation: 0,
    metricsTimer: undefined,
    metricsBusy: false,
  };
  let data: Sessions | null = null;
  try {
    const v = record(JSON.parse(localStorage.getItem(STORE + peer.name) ?? 'null'));
    data = parseSessions(v['data']);
    host.savedAt = number(v['lastOk']);
  } catch {
    /* stale or malformed metadata is expendable */
  }
  return { host, data };
}

export function loadCachedQuotas(name: string): Quotas | null {
  try {
    return parseQuotas(JSON.parse(localStorage.getItem(STORE + 'quotas:' + name) ?? 'null'));
  } catch {
    return null;
  }
}

export async function loadInitialPeers(isStopped: () => boolean): Promise<Peer[]> {
  // One lost request (a cold daemon, a network blip) must not leave a single-host
  // dashboard until the next manual reload: ask a few times before settling for it.
  for (let attempt = 0; attempt < 3 && !isStopped(); attempt++) {
    try {
      return parsePeers(await api('', '/api/peers'));
    } catch {
      if (attempt < 2) {
        await new Promise((resolve) => {
          setTimeout(resolve, 1000);
        });
      }
    }
  }
  return [{ name: location.hostname.split('.')[0] ?? 'local', url: '' }];
}
