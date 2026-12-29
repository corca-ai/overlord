// A daemon as the page sees it: it answers requests, streams a pane's screen, and keeps
// a log of what it was asked to do. It needs no page: a module that asks a host can have one alone.
import { readFileSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import type { Size } from '../../web/src/protocol';

export interface Asked {
  path: string;
  body: Record<string, unknown>;
}

export interface FakeSession {
  pane: string;
  agent: string;
  state: string;
  cwd: string;
  [field: string]: unknown;
}

type Answer = (body: Record<string, unknown>, query: URLSearchParams) => unknown;

export class Refusal {
  readonly status: number;
  readonly error: string;
  constructor(status: number, error: string) {
    this.status = status;
    this.error = error;
  }
}

/** Not a clock a test has stopped. */
const { setImmediate: later } = globalThis;
const VIEWER = 'a'.repeat(32);

export function session(pane: string, more: Partial<FakeSession> = {}): FakeSession {
  const index = pane.slice(1);
  return {
    pane,
    target: `work:${index}.0`,
    tmux_session: 'work',
    window_index: index,
    pane_index: '0',
    window_name: 'zsh',
    agent: 'claude',
    cwd: `/repo/project${index}`,
    state: 'idle',
    state_at: Date.now(),
    ...more,
  };
}

/** A live stream, of one pane or of the session list, as far as a page has one open. */
export class Stream {
  static readonly open = new Set<Stream>();
  readonly url: string;
  private readonly heard: [name: string, act: (e: { data: string }) => void][] = [];
  onerror: (() => void) | null = null;
  /** The lines of the screen it sent last. */
  sent: string[] | null = null;
  constructor(url: string) {
    this.url = url;
    Stream.open.add(this);
    later(() => FakeHost.of(url)?.connected(this));
  }
  get pane(): string {
    return new URL(this.url, 'http://localhost').searchParams.get('pane') ?? '';
  }
  send(name: string, data: unknown): void {
    if (!Stream.open.has(this)) return;
    for (const [on, act] of this.heard) if (on === name) act({ data: JSON.stringify(data) });
  }
  addEventListener(name: string, act: (e: { data: string }) => void): void {
    this.heard.push([name, act]);
  }
  close(): void {
    Stream.open.delete(this);
  }
}

export class FakeHost {
  static readonly all = new Map<string, FakeHost>();
  static of(url: string): FakeHost | undefined {
    return FakeHost.all.get(/^https?:\/\/[^/]+/.exec(url)?.[0] ?? '');
  }
  readonly name: string;
  readonly url: string;
  readonly asked: Asked[] = [];
  readonly text = new Map<string, string>();
  sessions: FakeSession[];
  online = true;
  /** Sends its sessions as they change. A daemon from before that is asked again and again. */
  feeds = false;
  size: Size = { cols: 120, rows: 40 };
  peers: { name: string; url: string }[] = [];
  answers: Record<string, Answer>;

  constructor(name: string, url: string, sessions: FakeSession[]) {
    this.name = name;
    this.url = url;
    this.sessions = sessions;
    this.answers = {
      '/api/peers': () => ({ self: this.name, peers: this.peers }),
      '/api/sessions': () => ({ host: this.name, sessions: this.sessions }),
      '/api/sessions/keep': () => (this.feeds ? { ok: true } : new Refusal(404, 'not found')),
      '/api/screen': (_, query) => this.screen(query.get('pane') ?? ''),
      '/api/viewport': (body) => this.resize(body),
      '/api/seen': (body) => {
        this.sessions = this.sessions.map((s) => (s.pane === body['pane'] ? { ...s, unseen: false } : s));
        return { ok: true };
      },
      '/api/keys': () => ({ ok: true }),
      '/api/pointer': () => ({ ok: true }),
      '/api/pane-move': () => ({ ok: true }),
    };
    FakeHost.all.set(url, this);
  }

  screen(pane: string): Record<string, unknown> {
    const { cols: width, rows: height } = this.size;
    const text = this.text.get(pane) ?? `screen of ${pane}`;
    return { pane, text, width, height, mouse: false, mode: '', cursor: { x: 0, y: 0, visible: true } };
  }

  /** Puts new text on a pane's screen and tells who watches it. */
  show(pane: string, text: string): void {
    this.text.set(pane, text);
    this.redraw();
  }

  stream(pane: string): Stream | undefined {
    return [...Stream.open].find((s) => FakeHost.of(s.url) === this && s.pane === pane);
  }

  /** The stream of the session list. */
  feed(): Stream | undefined {
    return [...Stream.open].find((s) => FakeHost.of(s.url) === this && s.url.includes('/api/sessions/live'));
  }

  /** The sessions change, and whoever follows them is told. */
  update(sessions: FakeSession[]): void {
    this.sessions = sessions;
    this.feed()?.send('sessions', { sessions });
  }

  connected(stream: Stream): void {
    const feed = stream === this.feed();
    if (!this.online || (feed && !this.feeds)) {
      stream.onerror?.();
      return;
    }
    if (feed) {
      this.update(this.sessions);
      return;
    }
    stream.send('viewer', { viewer: VIEWER });
    this.draw(stream);
  }

  private redraw(): void {
    for (const s of Stream.open) if (FakeHost.of(s.url) === this && s.pane) this.draw(s);
  }

  /** Whole at first, then as the lines that changed, like a daemon that is asked for them. */
  private draw(stream: Stream): void {
    const screen = this.screen(stream.pane),
      now = String(screen['text']).split('\n'),
      was = stream.sent;
    stream.sent = now;
    if (!was) {
      stream.send('screen', screen);
      return;
    }
    let head = 0,
      tail = 0;
    while (head < Math.min(was.length, now.length) && was[head] === now[head]) head++;
    while (tail < Math.min(was.length, now.length) - head && was.at(-1 - tail) === now.at(-1 - tail)) tail++;
    const lines = now.slice(head, now.length - tail);
    stream.send('screen', { ...screen, text: undefined, head, tail, lines });
  }

  private resize(body: Record<string, unknown>): unknown {
    const { cols, rows } = body;
    if (typeof cols !== 'number' || typeof rows !== 'number') return { size: null };
    this.size = { cols, rows };
    later(() => this.redraw());
    return { size: this.size };
  }

  /** The bodies sent to a path, in order. */
  sent(path: string): Record<string, unknown>[] {
    return this.asked.filter((a) => a.path === path).map((a) => a.body);
  }

  /** What was typed into a pane: text as it is, keys in angle brackets. */
  typed(pane: string): string {
    return this.sent('/api/keys')
      .filter((k) => k['pane'] === pane)
      .map((k) => `${String(k['text'] ?? '')}${k['key'] ? `<${String(k['key'])}>` : ''}${k['submit'] ? '<Enter>' : ''}`)
      .join('');
  }

  async answer(url: URL, init: RequestInit): Promise<Response> {
    if (!this.online) throw new TypeError('Failed to fetch');
    const { body: sent } = init;
    const file = sent instanceof Blob ? { type: sent.type, size: sent.size } : {};
    const body = (typeof sent === 'string' ? JSON.parse(sent) : file) as Record<string, unknown>;
    this.asked.push({ path: url.pathname, body });
    const found = (await this.answers[url.pathname]?.(body, url.searchParams)) ?? new Refusal(404, 'not found');
    if (found instanceof Response) return found;
    if (found instanceof Refusal) return Response.json({ error: found.error }, { status: found.status });
    return Response.json(found);
  }
}

const ENGINE = '/vendor/ghostty-web-0.4.0/ghostty-vt.wasm';
const engine = (): Response =>
  new Response(gunzipSync(readFileSync(new URL(`../../web${ENGINE}.gz`, import.meta.url))), {
    headers: { 'Content-Type': 'application/wasm' },
  });
globalThis.fetch = async (input, init = {}) => {
  if (input === ENGINE) return engine();
  const url = String(input instanceof Request ? input.url : input);
  const host = FakeHost.of(url);
  if (!host) throw new TypeError(`Failed to fetch ${url}`);
  await Promise.resolve();
  init.signal?.throwIfAborted();
  return host.answer(new URL(url, 'http://localhost:7377'), init);
};
globalThis.EventSource = Stream as unknown as typeof EventSource;
