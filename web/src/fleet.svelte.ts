// Every host the dashboard watches: what is known of it, and asking it again while
// somebody looks. Nothing is asked on a hidden page.
import {
  backoffMs,
  createHost,
  fetchHostSessions,
  hasActiveSessions,
  hostConnectionNotice,
  isHostOnline,
  metricsPollInterval,
  saveCachedSessions,
  sessionPollInterval,
  type Host,
} from './host-state';
import { releaseStickyViewports } from './live-screen';
import { SessionFeed } from './session-feed';
import { Presence } from './presence';
import { merge, parseMetrics, type Metrics } from './metrics';
import type { DropMode } from './pane-drop';
import {
  api,
  errorMessage,
  headers,
  parseSessions,
  parseTailnet,
  record,
  type Peer,
  type Sessions,
  type TailPeer,
} from './protocol';

export interface Selection {
  host: Host;
  pane: string;
}
export interface NewTerminal {
  request_id: string;
  kind: 'window' | 'pane';
  target: string | null;
  cwd: string;
}
/** What the page shows, which decides what is worth asking for. */
interface Looking {
  selected: () => Selection | null;
  listVisible: () => boolean;
  statsVisible: () => boolean;
  focused: () => boolean;
  /** A task young enough to be timed by the second is on the list. */
  counting: () => boolean;
  touch: boolean;
  /** The page shows one file and nothing of the terminals. */
  apart: () => boolean;
}

export class Fleet {
  hosts = $state<Host[]>([]);
  sessions = $state.raw<Record<string, Sessions | null>>({});
  metrics = $state.raw<Record<string, Metrics | null>>({});
  now = $state(Date.now());
  moving = $state(false);
  moveError = $state('');
  stopped = false;
  private tailnet = $state<Record<string, TailPeer>>({});
  private tailnetAt = 0;
  private readonly lastOkAt = new Map<string, number>();
  private readonly feeds = new Map<string, SessionFeed>();
  /** When to try for a stream again at a host that gave none, or whose stream broke. */
  private readonly feedAt = new Map<string, number>();
  private clock: ReturnType<typeof setTimeout> | undefined;
  private moveErrorTimer: ReturnType<typeof setTimeout> | undefined;
  private readonly looking: Looking;
  readonly presence = new Presence((here) => {
    for (const feed of this.feeds.values()) feed.renew();
    if (here) for (const h of this.hosts) this.seeSelected(h);
  });

  constructor(looking: Looking) {
    this.looking = looking;
  }

  add(peers: readonly Peer[]): void {
    this.hosts = peers.map((peer) => {
      const { host, data } = createHost(peer);
      if (data) this.setSessions(host.name, data);
      return host;
    });
  }

  byName(name: string): Host | undefined {
    return this.hosts.find((h) => h.name === name);
  }

  notice(h: Host): string {
    return hostConnectionNotice(h, this.tailnet[h.name], this.lastOkAt.get(h.name));
  }

  private setSessions(name: string, data: Sessions): void {
    this.sessions = { ...this.sessions, [name]: data };
  }

  private async refresh(host: Host): Promise<void> {
    try {
      // An answer that something newer has overtaken is asked for again.
      for (let tries = 0; tries < 3; tries++) {
        host.lastRaw = '';
        host.etag = '';
        const revision = host.mutation,
          data = parseSessions(await api(host.url, '/api/sessions'));
        if (revision !== host.mutation) continue;
        this.setSessions(host.name, data);
        return;
      }
    } catch {
      void this.poll(host);
    }
  }

  private markOk(h: Host): number {
    const okAt = Date.now();
    this.lastOkAt.set(h.name, okAt);
    if (!h.connected) h.connected = true;
    if (h.fails !== 0) h.fails = 0;
    if (h.error !== null) h.error = null;
    return okAt;
  }

  private apply(h: Host, data: Sessions): void {
    const raw = JSON.stringify(data),
      changed = raw !== h.lastRaw || h.error !== null || !h.connected,
      okAt = this.markOk(h);
    if (changed) {
      h.lastRaw = raw;
      h.savedAt = okAt;
      this.now = okAt;
      this.setSessions(h.name, data);
      saveCachedSessions(h.name, data, okAt);
    }
    this.seeSelected(h);
  }

  /** The terminal in front is seen by whoever is at this page. */
  private seeSelected(h: Host): void {
    const selected = this.looking.selected();
    if (selected?.host.name !== h.name || document.hidden || !this.present()) return;
    if (!this.looking.touch && !this.looking.focused()) return;
    const open = this.sessions[h.name]?.sessions.find((s) => s.pane === selected.pane);
    if (open?.unseen) this.markSeen(h, open.pane);
  }

  private pollInterval(h: Host): number {
    if (h.error) return backoffMs(h.fails);
    return this.interest(h, hasActiveSessions(this.sessions[h.name]?.sessions));
  }

  private interest(h: Host, anyBusy: boolean): number {
    return sessionPollInterval({
      listVisible: this.looking.listVisible(),
      focused: this.looking.focused(),
      hasActive: this.looking.selected()?.host.name === h.name,
      anyBusy,
    });
  }

  private present(): boolean {
    return !this.looking.apart() && (this.touched() || this.presence.here());
  }

  /** A device held in the hand locks itself soon after it is left. */
  private touched(): boolean {
    return this.looking.touch || navigator.maxTouchPoints > 0;
  }

  /** Whom the host need not call: how long ago they did something here, or nobody. */
  private person(): number | null {
    return this.present() ? this.idle() : null;
  }

  private idle(): number {
    return this.touched() ? 0 : this.presence.idle();
  }

  /** Keeps a host's sessions current: by a stream, or by asking while there is none. */
  private follow(h: Host): void {
    if (this.stopped || document.hidden) return;
    const feed = this.feeds.get(h.name);
    if (feed) feed.renew();
    else if (h.error || Date.now() < (this.feedAt.get(h.name) ?? 0)) void this.poll(h);
    else this.openFeed(h);
  }

  private openFeed(h: Host): void {
    clearTimeout(h.timer);
    const feed = new SessionFeed({
      url: h.url,
      // The daemon itself slows down while its agents rest.
      every: () => this.interest(h, true),
      active: () => this.present(),
      idle: () => this.idle(),
      onSessions: (data) => {
        // Newer than the answer to anything asked before. The stream would not repeat it.
        h.mutation++;
        this.apply(h, data);
      },
      onAlive: () => {
        this.markOk(h);
      },
      onEnd: (worked) => {
        this.feeds.delete(h.name);
        this.feedAt.set(h.name, Date.now() + (worked ? 5000 : 60_000));
        void this.poll(h);
      },
    });
    this.feeds.set(h.name, feed);
    feed.open();
  }

  private closeFeeds(): void {
    for (const feed of this.feeds.values()) feed.close();
    this.feeds.clear();
  }

  private async ask(h: Host): Promise<void> {
    const revision = h.mutation;
    const current = (): boolean => !this.stopped && revision === h.mutation;
    try {
      const res = await fetchHostSessions(h.url, h.connected ? h.etag : '', this.person());
      if (!current()) return;
      h.etag = res.etag;
      if (res.data) this.apply(h, res.data);
      else this.markOk(h);
    } catch (e) {
      if (!current()) return;
      h.fails++;
      h.error = errorMessage(e);
    }
  }

  private async poll(h: Host): Promise<void> {
    clearTimeout(h.timer);
    h.timer = undefined;
    if (this.stopped || document.hidden || h.polling) return;
    h.polling = true;
    await this.ask(h);
    h.polling = false;
    void this.lookupTailnet();
    if (this.stopped || document.hidden || this.feeds.has(h.name)) return;
    h.timer = setTimeout(() => {
      this.follow(h);
    }, this.pollInterval(h));
  }

  // Load history: one full hour on first contact, then only new 5 s samples.
  // Paused while hidden or while a phone shows a terminal over the list.
  async pollMetrics(h: Host): Promise<void> {
    clearTimeout(h.metricsTimer);
    h.metricsTimer = undefined;
    if (this.stopped || document.hidden || h.metricsBusy || !this.looking.statsVisible()) return;
    h.metricsBusy = true;
    try {
      const since = this.metrics[h.name]?.samples.at(-1)?.seq ?? 0;
      const next = parseMetrics(await api(h.url, `/api/metrics?since=${since}`));
      if (!this.stopped) this.metrics = { ...this.metrics, [h.name]: merge(this.metrics[h.name] ?? null, next) };
    } catch {
      // Host status is reported by session polling. The charts age by themselves, the free space does not.
      const last = this.metrics[h.name];
      if (!this.stopped && last?.disk) this.metrics = { ...this.metrics, [h.name]: { ...last, disk: null } };
    } finally {
      h.metricsBusy = false;
    }
    if (this.stopped || document.hidden || !this.looking.statsVisible()) return;
    const delay = h.error ? backoffMs(h.fails) : metricsPollInterval(this.looking.focused(), this.looking.touch);
    h.metricsTimer = setTimeout(() => void this.pollMetrics(h), delay);
  }

  private async lookupTailnet(): Promise<void> {
    if (this.stopped || Date.now() - this.tailnetAt < 15000 || !this.hosts.some((h) => h.error)) return;
    for (const h of this.hosts.filter(isHostOnline)) {
      try {
        this.tailnetAt = Date.now();
        const value = parseTailnet(await api(h.url, '/api/tailnet'));
        if (!this.stopped) this.tailnet = value;
        return;
      } catch {
        this.tailnetAt = 0;
      }
    }
  }

  markSeen(host: Host, pane: string): void {
    const sessions = this.sessions[host.name]?.sessions;
    if (sessions?.find((s) => s.pane === pane)?.unseen) {
      host.mutation++;
      // An optimistic read changes the local list even if /api/seen fails.
      host.lastRaw = '';
      host.etag = '';
      this.setSessions(host.name, {
        sessions: sessions.map((s) => (s.pane === pane ? { ...s, unseen: false } : s)),
      });
    }
    if (!isHostOnline(host)) return;
    const body = JSON.stringify({ pane });
    void api(host.url, '/api/seen', { method: 'POST', headers, body }).catch(() => {
      // Best effort. But a stream does not repeat what the host still believes.
      if (this.feeds.has(host.name)) void this.refresh(host);
    });
  }

  /** The new terminal's pane. */
  async create(host: Host, options: NewTerminal): Promise<string> {
    host.mutation++;
    const body = JSON.stringify(options);
    const pane = record(await api(host.url, '/api/terminal-create', { method: 'POST', headers, body }))['pane'];
    if (typeof pane !== 'string' || !/^%\d+$/.test(pane)) throw Error('Invalid new pane');
    host.mutation++;
    // Creation has succeeded even if the follow-up metadata fetch is lost.
    await this.refresh(host);
    return pane;
  }

  async move(peer: Peer, move: { source: string; target: string; mode: DropMode }): Promise<boolean> {
    const host = this.byName(peer.name);
    if (!host || !isHostOnline(host) || this.moving) return false;
    this.moving = true;
    this.moveError = '';
    host.mutation++;
    try {
      await api(host.url, '/api/pane-move', { method: 'POST', headers, body: JSON.stringify(move) });
      host.mutation++;
      // The panes have moved. A failed refresh must not report a rejection:
      // repeating a swap would undo it. The regular poll catches up instead.
      await this.refresh(host);
      return true;
    } catch (e) {
      // The notice covers the quota rows; nothing else would ever dismiss it.
      this.moveError = errorMessage(e);
      clearTimeout(this.moveErrorTimer);
      this.moveErrorTimer = setTimeout(() => {
        this.moveError = '';
      }, 6000);
      return false;
    } finally {
      this.moving = false;
    }
  }

  releaseViewports(): void {
    for (const h of this.hosts) if (isHostOnline(h)) releaseStickyViewports(h.url);
  }

  stopClock(): void {
    clearTimeout(this.clock);
    this.clock = undefined;
  }

  scheduleClock(): void {
    this.stopClock();
    if (this.stopped || document.hidden || !this.looking.listVisible()) return;
    const tick = (): void => {
      this.clock = undefined;
      if (this.stopped || document.hidden || !this.looking.listVisible()) return;
      this.now = Date.now();
      this.scheduleClock();
    };
    this.clock = setTimeout(tick, this.looking.counting() ? 1000 : 15_000);
  }

  /** Somebody looks again: everything may be old. */
  askAll(): void {
    this.now = Date.now();
    for (const h of this.hosts) {
      // A stream does not repeat what it told while nobody looked.
      this.seeSelected(h);
      this.follow(h);
      void this.pollMetrics(h);
    }
  }

  /** Nobody looks for now, though the page may still be in sight. */
  lookedAway(): void {
    this.presence.left();
    for (const feed of this.feeds.values()) feed.renew();
  }

  pause(): void {
    this.stopClock();
    this.closeFeeds();
    for (const h of this.hosts) {
      clearTimeout(h.timer);
      clearTimeout(h.metricsTimer);
    }
  }

  stop(): void {
    this.stopped = true;
    clearTimeout(this.moveErrorTimer);
    this.pause();
  }
}
