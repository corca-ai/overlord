// The sessions of one host, sent by it when they change.
import { api, parseSessions, type Sessions } from './protocol';

interface Options {
  url: string;
  /** The least time between two looks at the sessions, as things are now. */
  every: () => number;
  /** Whether a person is at this page, whom the host need not call by Web Push. */
  active: () => boolean;
  /** How long ago that person last did something here, in milliseconds. */
  idle: () => number;
  onSessions: (data: Sessions) => void;
  /** The host has answered, though it has nothing new. */
  onAlive: () => void;
  /** The stream is over; `worked` if it had ever brought anything. */
  onEnd: (worked: boolean) => void;
}

// The daemon forgets a page that it has not heard of for 45 seconds.
const RENEW = 30_000;
const PATIENCE = 6000;

function randomId(): string {
  return [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, '0')).join('');
}

export class SessionFeed {
  private readonly on: Options;
  private readonly viewer = randomId();
  private source: EventSource | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private worked = false;
  private said = '';
  private saidAt = 0;

  constructor(options: Options) {
    this.on = options;
  }

  private state(): string {
    return `every=${this.on.every()}&active=${this.on.active() ? 1 : 0}`;
  }

  open(): void {
    const state = this.state();
    this.told(state);
    const source = new EventSource(
      `${this.on.url}/api/sessions/live?viewer=${this.viewer}&${state}&idle=${this.on.idle()}`,
    );
    this.source = source;
    source.addEventListener('sessions', (event: MessageEvent<string>) => {
      if (this.source === source) this.receive(event.data);
    });
    // Left alone it would connect again by itself, also to a host that has no such stream.
    source.onerror = () => {
      if (this.source === source) this.end();
    };
    this.timer = setTimeout(() => {
      this.end();
    }, PATIENCE);
  }

  private told(state: string): void {
    this.said = state;
    this.saidAt = Date.now();
  }

  private receive(text: string): void {
    let data: Sessions;
    try {
      data = parseSessions(JSON.parse(text));
    } catch {
      this.end();
      return;
    }
    if (!this.worked) {
      this.worked = true;
      this.schedule();
    }
    this.on.onSessions(data);
  }

  private schedule(): void {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => void this.keep(), RENEW);
  }

  private async keep(): Promise<void> {
    const { source } = this,
      state = this.state();
    this.told(state);
    try {
      await api(this.on.url, `/api/sessions/keep?viewer=${this.viewer}&${state}&idle=${this.on.idle()}`);
    } catch {
      if (this.source === source) this.end();
      return;
    }
    if (this.source !== source) return;
    this.schedule();
    this.on.onAlive();
  }

  /** Somebody looks again, or away: tells the host, unless it has just heard the same. */
  renew(): void {
    if (this.worked && (this.state() !== this.said || Date.now() - this.saidAt > 10_000)) void this.keep();
  }

  private shut(): void {
    clearTimeout(this.timer);
    this.source?.close();
    this.source = null;
  }

  private end(): void {
    this.shut();
    this.on.onEnd(this.worked);
  }

  /** The page goes away. The host learns of a dropped connection only much later. */
  close(): void {
    this.shut();
    void fetch(`${this.on.url}/api/sessions/keep?viewer=${this.viewer}&close=1`, { keepalive: true }).catch(() => {});
  }
}
