import { errorMessage, headers, parseSnapshot, record, responseJSON } from './protocol';
import type { Gesture, Size, Snapshot, StreamStatus } from './protocol';

/** A screen that came as the lines that changed, with the others from the one before it. */
export function wholeScreen(sent: Record<string, unknown>, before: string | null): Record<string, unknown> {
  const { head, tail, lines } = sent;
  if (!Array.isArray(lines)) return sent;
  const kept = before?.split('\n') ?? [];
  if (typeof head !== 'number' || typeof tail !== 'number' || before === null || head + tail > kept.length)
    throw new Error('no screen to change');
  const text = [...kept.slice(0, head), ...(lines as string[]), ...kept.slice(kept.length - tail)].join('\n');
  return { ...sent, text };
}

interface Options {
  url: string;
  pane: string;
  /** The least time in milliseconds between screens of a pane that changes by itself. */
  pace?: number | undefined;
  onScreen: (screen: Snapshot) => void;
  onStatus: (status: StreamStatus) => void;
  onViewportError?: (error: string) => void;
  onViewer?: () => void;
  /** A program in the pane, or in tmux, just copied this. */
  onCopy?: (text: string) => void;
}
export interface ScreenWatch {
  close: (keepSize?: boolean) => void;
  setViewport: (size: Size | null) => void;
  refresh: () => void;
  pointer: (gesture: Gesture) => Promise<void>;
}
export function releaseStickyViewports(url: string): void {
  void fetch(`${url}/api/viewport`, {
    method: 'POST',
    keepalive: true,
    headers,
    body: JSON.stringify({ cols: null, release_all: true }),
  }).catch(() => {});
}
// The daemon pings every 20 seconds. Allow for scheduling and network jitter.
const LIVE_TIMEOUT = 30_000;
type Timer = ReturnType<typeof setTimeout> | undefined;
// A fast pane switch must release its old window before acquiring a new lease.
const releasing = new Map<string, Promise<unknown>>();
class ScreenWatcher {
  private readonly url: string;
  private readonly pane: string;
  private readonly target: string;
  private readonly screenUrl: string;
  private readonly onScreen: (screen: Snapshot) => void;
  private readonly onStatus: (status: StreamStatus) => void;
  private readonly onViewportError: (error: string) => void;
  private readonly onViewer: () => void;
  private readonly onCopy: (text: string) => void;
  private stopped = false;
  private keepOnClose = false;
  private source: EventSource | null = null;
  private retry: Timer;
  private poll: Timer;
  private watchdog: Timer;
  private request: AbortController | null = null;
  private live = false;
  private frameRevision = 0;
  private failures = 0;
  private reconnects = 0;
  private lastStatus: StreamStatus = '';
  private viewer: string | null = null;
  private desiredSize: Size | null = null;
  private lastSize = '';
  private resizing = false;
  private sizeRetry: Timer;
  private sizeFailures = 0;
  /** The screen this stream sent last, on which the next one may build. */
  private lastText: string | null = null;

  constructor(opts: Options) {
    this.url = opts.url;
    this.pane = opts.pane;
    this.target = `${opts.url}/api/live?pane=${encodeURIComponent(opts.pane)}&lines=1${opts.pace ? `&pace=${opts.pace}` : ''}`;
    // Every physical row, or the cell grid no longer matches the pane. Current daemons
    // send them all for ansi=1; `lines` keeps an older peer from truncating to 60.
    this.screenUrl = `${opts.url}/api/screen?pane=${encodeURIComponent(opts.pane)}&lines=500&ansi=1`;
    this.onScreen = opts.onScreen;
    this.onStatus = opts.onStatus;
    this.onViewportError = opts.onViewportError ?? (() => {});
    this.onViewer = opts.onViewer ?? (() => {});
    this.onCopy = opts.onCopy ?? (() => {});
    if (typeof window !== 'undefined') window.addEventListener('online', this.onOnline);
    this.connect();
  }

  private async resetPointer(id: string): Promise<void> {
    try {
      await fetch(`${this.url}/api/pointer`, {
        method: 'POST',
        keepalive: true,
        headers,
        signal: AbortSignal.timeout(2500),
        body: JSON.stringify({ viewer: id, action: 'reset', width: 0, height: 0 }),
      });
    } catch {
      /* server also cleans up on subscription loss */
    }
  }

  private release(id: string | null, keepSize = false): void {
    if (!id) return;
    const ctl = new AbortController(),
      timeout = setTimeout(() => {
        ctl.abort();
      }, 2500);
    const body = keepSize
      ? { viewer: id, cols: null, close: true, keep_size: true }
      : { viewer: id, cols: null, close: true };
    const done = Promise.all([
      this.resetPointer(id),
      fetch(`${this.url}/api/viewport`, {
        method: 'POST',
        keepalive: true,
        signal: ctl.signal,
        // `close`: this viewer's stream is gone, so the daemon can free its slot now
        // instead of when a heartbeat write fails.
        headers,
        body: JSON.stringify(body),
      }).catch(() => {}),
    ]).finally(() => {
      clearTimeout(timeout);
      if (releasing.get(this.url) === done) releasing.delete(this.url);
    });
    releasing.set(this.url, done);
  }

  private isActiveSize(id: string, size: Size | null): boolean {
    return (
      !this.stopped &&
      this.viewer === id &&
      !!size &&
      this.desiredSize?.cols === size.cols &&
      this.desiredSize.rows === size.rows
    );
  }

  private scheduleSizeRetry(id: string): void {
    clearTimeout(this.sizeRetry);
    this.sizeRetry = setTimeout(() => {
      if (!this.stopped && this.viewer === id) {
        this.lastSize = '';
        void this.syncSize();
      }
    }, 1000 * this.sizeFailures);
  }

  private async applyViewportResponse(id: string, size: Size | null, response: Response | null): Promise<void> {
    if (size && !this.isActiveSize(id, size)) return;
    if (!response && size && ++this.sizeFailures < 3) {
      this.scheduleSizeRetry(id);
      return;
    }
    if (!response) throw new Error('viewport request failed');
    this.sizeFailures = 0;
    const result = record(await responseJSON(response));
    // A superseded viewer is read-only. Stop waiting for a grid it cannot own.
    if (result['size'] === null && this.isActiveSize(id, size)) {
      this.desiredSize = null;
      this.onViewportError('');
    }
  }

  private finishSyncSize(id: string, sent: boolean): void {
    this.resizing = false;
    // Late acquires must not resurrect a hidden/closed view's mobile size,
    // while preserving sticky viewports when closed with keepSize=true.
    if (sent && (this.stopped || this.viewer !== id)) this.release(id, this.stopped && this.keepOnClose);
    if (!this.stopped) void this.syncSize();
  }

  private async postViewport(id: string, size: Size | null, signal: AbortSignal): Promise<void> {
    // A timeout or dropped connection is not a refusal: the daemon never judged
    // the size. Giving up on it would leave the pane at desktop width, wrapped
    // locally, until the terminal is reopened. Ask again a few times instead.
    const response = await fetch(`${this.url}/api/viewport`, {
      method: 'POST',
      signal,
      headers,
      body: JSON.stringify({ viewer: id, ...(size ?? { cols: null }) }),
    }).catch(() => null);
    await this.applyViewportResponse(id, size, response);
  }

  private async syncSize(): Promise<void> {
    if (!this.viewer || this.stopped || this.resizing) return;
    const id = this.viewer,
      size = this.desiredSize,
      key = id + JSON.stringify(size);
    if (key === this.lastSize || (!size && !this.lastSize)) return;
    this.lastSize = key;
    this.resizing = true;
    const ctl = new AbortController(),
      timeout = setTimeout(() => {
        ctl.abort();
      }, 5000);
    let sent = false;
    try {
      await releasing.get(this.url);
      if (this.stopped || this.viewer !== id) return;
      sent = true;
      await this.postViewport(id, size, ctl.signal);
    } catch (e) {
      if (this.isActiveSize(id, size)) {
        this.desiredSize = null;
        this.onViewportError(errorMessage(e));
      }
    } finally {
      clearTimeout(timeout);
      this.finishSyncSize(id, sent);
    }
  }

  private status(s: StreamStatus): void {
    if (s !== this.lastStatus) {
      this.lastStatus = s;
      this.onStatus(s);
    }
  }

  private clearSource(explicitClose: boolean, keepSize = false): void {
    clearTimeout(this.sizeRetry);
    this.sizeFailures = 0;
    if (explicitClose) this.release(this.viewer, keepSize);
    this.viewer = null;
    this.lastSize = '';
    this.lastText = null;
    this.source?.close();
    this.source = null;
    clearTimeout(this.watchdog);
  }

  private arm(ms: number, current: EventSource): void {
    clearTimeout(this.watchdog);
    this.watchdog = setTimeout(() => {
      if (this.source === current) this.failed();
    }, ms);
  }

  private async fallback(): Promise<void> {
    if (this.stopped || this.live || this.request) return;
    const ctl = new AbortController();
    this.request = ctl;
    const timeout = setTimeout(() => {
      ctl.abort();
    }, 2500);
    try {
      const r = await fetch(this.screenUrl, { signal: ctl.signal });
      const screen = parseSnapshot(await responseJSON(r));
      if (screen.pane !== this.pane) throw new Error('wrong pane');
      if (!this.stopped && !this.live) {
        this.failures = 0;
        this.onScreen(screen);
      }
    } catch {
      if (!this.stopped && !this.live) this.failures++;
    } finally {
      clearTimeout(timeout);
      this.request = null;
      if (!this.stopped && !this.live)
        this.poll = setTimeout(
          () => {
            void this.fallback();
          },
          Math.min(30000, 2000 * 2 ** Math.min(this.failures, 4)),
        );
    }
  }

  private failed(): void {
    if (this.stopped) return;
    this.clearSource(false);
    this.live = false;
    this.status('polling');
    clearTimeout(this.poll);
    void this.fallback();
    const delay = Math.min(8000, 500 * 2 ** Math.min(this.reconnects++, 4));
    clearTimeout(this.retry);
    this.retry = setTimeout(this.connect, delay);
  }

  private handleViewerEvent(current: EventSource, event: MessageEvent<string>): void {
    if (this.source !== current || this.stopped) return;
    try {
      const id: unknown = record(JSON.parse(event.data))['viewer'];
      if (typeof id === 'string' && /^[a-f0-9]{32}$/.test(id)) {
        this.viewer = id;
        this.onViewer();
        void this.syncSize();
      }
    } catch {
      /* malformed token cannot authorize mutations */
    }
  }

  private recheckExternalResize(screen: Snapshot): void {
    // An external tmux resize may arrive without a DOM resize. Recheck the
    // lease once; a desktop layout edit or ownership handoff disables sizing.
    // Not while a dropped request waits for its retry: every frame of a busy
    // pane would otherwise retry at once and use up the attempts in a blink.
    if (
      this.viewer &&
      this.desiredSize &&
      !this.resizing &&
      !this.sizeFailures &&
      (screen.width !== this.desiredSize.cols || screen.height !== this.desiredSize.rows)
    ) {
      this.lastSize = '';
      void this.syncSize();
    }
  }

  private handleScreenEvent(current: EventSource, event: MessageEvent<string>): void {
    if (this.source !== current || this.stopped) return;
    try {
      const screen = parseSnapshot(wholeScreen(record(JSON.parse(event.data)), this.lastText));
      if (screen.pane !== this.pane) throw new Error('invalid snapshot');
      this.lastText = screen.text;
      this.live = true;
      this.frameRevision++;
      this.failures = 0;
      this.reconnects = 0;
      clearTimeout(this.poll);
      this.request?.abort();
      this.status('live');
      this.onScreen(screen);
      this.arm(LIVE_TIMEOUT, current);
      this.recheckExternalResize(screen);
    } catch {
      this.failed();
    }
  }

  private handleCopyEvent(current: EventSource, event: MessageEvent<string>): void {
    if (this.source !== current || this.stopped) return;
    try {
      const text = record(JSON.parse(event.data))['text'];
      if (typeof text === 'string') this.onCopy(text);
    } catch {
      /* the screen itself is unaffected */
    }
  }

  private attachSource(current: EventSource): void {
    current.addEventListener('viewer', (event: MessageEvent<string>) => {
      this.handleViewerEvent(current, event);
    });
    current.addEventListener('screen', (event: MessageEvent<string>) => {
      this.handleScreenEvent(current, event);
    });
    current.addEventListener('copy', (event: MessageEvent<string>) => {
      this.handleCopyEvent(current, event);
    });
    current.addEventListener('ping', () => {
      if (this.source === current) this.arm(LIVE_TIMEOUT, current);
    });
    current.addEventListener('fault', () => {
      if (this.source === current) this.failed();
    });
    current.onerror = () => {
      if (this.source === current) this.failed();
    };
  }

  private readonly connect = (): void => {
    if (this.stopped) return;
    clearTimeout(this.retry);
    this.clearSource(false);
    if (!this.lastStatus) this.status('connecting');
    if (typeof EventSource === 'undefined') {
      this.failed();
      return;
    }
    let current: EventSource;
    try {
      current = new EventSource(this.target);
    } catch {
      this.failed();
      return;
    }
    this.source = current;
    this.arm(10000, current);
    this.attachSource(current);
  };

  private async handleStaleGeometry(id: string, response: Response): Promise<boolean> {
    if (response.status !== 409) return false;
    const error = record(await response.clone().json());
    if (error['code'] !== 'stale_geometry') return false;
    // Never replay a click at guessed coordinates. Release held input and refresh.
    await this.resetPointer(id);
    if (this.stopped || this.viewer !== id) return true;
    const revision = ++this.frameRevision;
    const fresh = parseSnapshot(await responseJSON(await fetch(this.screenUrl, { signal: AbortSignal.timeout(2500) })));
    if (!this.stopped && this.viewer === id && revision === this.frameRevision && fresh.pane === this.pane)
      this.onScreen(fresh);
    return true;
  }

  private readonly onOnline = (): void => {
    if (!this.stopped && !this.live) {
      this.reconnects = 0;
      this.connect();
    }
  };

  readonly close = (keepSize = false): void => {
    this.stopped = true;
    this.keepOnClose = keepSize;
    if (typeof window !== 'undefined') window.removeEventListener('online', this.onOnline);
    this.clearSource(true, keepSize);
    clearTimeout(this.retry);
    clearTimeout(this.poll);
    this.request?.abort();
  };

  readonly setViewport = (size: Size | null): void => {
    if (this.desiredSize?.cols !== size?.cols || this.desiredSize?.rows !== size?.rows) {
      clearTimeout(this.sizeRetry);
      this.sizeFailures = 0;
    }
    this.desiredSize = size ? { cols: size.cols, rows: size.rows } : null;
    void this.syncSize();
  };

  readonly refresh = (): void => {
    if (!this.live && !this.stopped) {
      clearTimeout(this.poll);
      void this.fallback();
    }
  };

  readonly pointer = async (gesture: Gesture): Promise<void> => {
    if (!this.viewer || !this.live || this.stopped) throw new Error('terminal input needs a live connection');
    const id = this.viewer;
    try {
      const response = await fetch(`${this.url}/api/pointer`, {
        method: 'POST',
        headers,
        signal: AbortSignal.timeout(2500),
        body: JSON.stringify({ viewer: id, ...gesture }),
      });
      if (await this.handleStaleGeometry(id, response)) return;
      await responseJSON(response);
    } finally {
      if (this.stopped || this.viewer !== id) await this.resetPointer(id);
    }
  };
}
export function watchScreen(options: Options): ScreenWatch {
  const watcher = new ScreenWatcher(options);
  return {
    close: watcher.close,
    setViewport: watcher.setViewport,
    refresh: watcher.refresh,
    pointer: watcher.pointer,
  };
}
