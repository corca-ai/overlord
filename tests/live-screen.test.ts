import assert from 'node:assert/strict';
import { test } from 'node:test';
import { watchScreen, wholeScreen } from '../web/src/live-screen';
import { record } from '../web/src/protocol';

test('push, fallback, recovery, watchdog and late viewport/pointer cleanup', async () => {
  let clock = 0,
    seq = 0;
  const timers = new Map<number, { fn: () => void; at: number }>();
  const originals = new Map(
    ['setTimeout', 'clearTimeout', 'EventSource', 'fetch'].map((key) => [
      key,
      Object.getOwnPropertyDescriptor(globalThis, key),
    ]),
  );
  const replace = (key: string, value: unknown): void => {
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  };
  replace('setTimeout', (fn: () => void, ms: number) => {
    const id = ++seq;
    timers.set(id, { fn, at: clock + ms });
    return id;
  });
  replace('clearTimeout', (id: number) => timers.delete(id));
  const settle = async (): Promise<void> => {
    for (let i = 0; i < 30; i++) await Promise.resolve();
  };
  async function tick(ms: number): Promise<void> {
    const end = clock + ms;
    for (;;) {
      const next = [...timers].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
      if (!next) break;
      clock = next[1].at;
      timers.delete(next[0]);
      next[1].fn();
      await settle();
    }
    clock = end;
    await settle();
  }
  class FakeSource {
    static all: FakeSource[] = [];
    handlers = new Map<string, (e: MessageEvent<string>) => void>();
    closed = false;
    onerror: (() => void) | null = null;
    constructor() {
      FakeSource.all.push(this);
    }
    addEventListener(k: string, fn: (e: MessageEvent<string>) => void): void {
      this.handlers.set(k, fn);
    }
    close(): void {
      this.closed = true;
    }
    emit(k: string, data: unknown = {}): void {
      this.handlers.get(k)?.(new MessageEvent(k, { data: JSON.stringify(data) }));
    }
    fail(): void {
      this.onerror?.();
    }
  }
  replace('EventSource', FakeSource);
  const latest = (): FakeSource => {
    const s = FakeSource.all.at(-1);
    assert(s);
    return s;
  };
  const screen = (text: string): object => ({ pane: '%1', width: 95, height: 24, text, mouse: true, mode: '' });
  let fetches = 0;
  globalThis.fetch = async () => {
    fetches++;
    return Response.json(screen('fallback'));
  };
  const frames: string[] = [],
    copies: string[] = [],
    statuses: string[] = [];
  const create = (): ReturnType<typeof watchScreen> =>
    watchScreen({
      url: 'https://host',
      pane: '%1',
      onCopy: (text) => copies.push(text),
      onScreen: (s) => {
        frames.push(s.text);
      },
      onStatus: (s) => {
        statuses.push(s);
      },
    });
  try {
    const watcher = create(),
      first = latest();
    first.emit('screen', screen('fresh'));
    for (let i = 0; i < 5; i++) {
      await tick(20_250);
      first.emit('ping');
    }
    assert.equal(fetches, 0);
    assert.deepEqual(statuses, ['connecting', 'live']);
    watcher.refresh();
    await settle();
    assert.equal(fetches, 0);
    first.fail();
    await settle();
    assert(first.closed);
    assert.equal(frames.at(-1), 'fallback');
    await tick(500);
    const second = latest();
    assert.notEqual(second, first);
    second.emit('screen', screen('reconnected'));
    const n = fetches;
    first.emit('screen', screen('late stale response'));
    assert.equal(frames.at(-1), 'reconnected');
    second.emit('copy', { text: 'copied' });
    second.emit('copy', { text: 7 });
    first.emit('copy', { text: 'stale' });
    assert.deepEqual(copies, ['copied']);
    assert(!second.closed, 'a malformed copy does not cost the screen');
    await tick(5000);
    second.emit('ping');
    assert.equal(fetches, n);
    await tick(30_001);
    assert(second.closed, 'a missing heartbeat still triggers recovery');
    watcher.close();
    const count = frames.length;
    second.emit('screen', screen('after close'));
    await tick(60000);
    assert.equal(frames.length, count);
    assert.equal(timers.size, 0);
    const silent = create();
    await tick(10000);
    assert(latest().closed);
    silent.close();
    await settle();
    assert.equal(timers.size, 0);
    // Reject malformed snapshots at the unknown -> typed protocol boundary.
    const malformed = create();
    latest().emit('screen', { pane: '%1', text: 'no dimensions' });
    assert(latest().closed);
    malformed.close();
    await settle();
    let activeSize: unknown = null,
      finishResize: (() => void) | undefined,
      held = false,
      finishPointer: (() => void) | undefined;
    globalThis.fetch = async (url, options) => {
      assert.equal(typeof options?.body, 'string');
      const body = record(JSON.parse(String(options?.body)));
      if (String(url).endsWith('/api/viewport')) {
        if (body['cols']) {
          await new Promise<void>((resolve) => {
            finishResize = resolve;
          });
          activeSize = [body['cols'], body['rows']];
        } else activeSize = null;
      }
      if (String(url).endsWith('/api/pointer')) {
        if (body['action'] === 'down') {
          await new Promise<void>((resolve) => {
            finishPointer = resolve;
          });
          held = true;
        } else if (body['action'] === 'reset') held = false;
      }
      return Response.json({ ok: true });
    };
    const mobile = create(),
      mobileSource = latest();
    mobileSource.emit('viewer', { viewer: 'a'.repeat(32) });
    mobileSource.emit('screen', screen('mobile'));
    mobile.setViewport({ cols: 95, rows: 50 });
    await settle();
    const pointer = mobile.pointer({ action: 'down', x: 2, y: 3, delta: 0, width: 95, height: 24 });
    await settle();
    mobile.close();
    await settle();
    assert.equal(activeSize, null);
    assert.equal(held, false);
    assert(finishResize);
    assert(finishPointer);
    finishResize();
    finishPointer();
    await pointer;
    await settle();
    assert.equal(activeSize, null, 'late resize cannot outlive a viewer');
    assert.equal(held, false, 'late mouse down is released');
    assert.equal(timers.size, 0);
  } finally {
    for (const [key, descriptor] of originals) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  }
});

test('stale geometry releases held input and refreshes screen without replaying the click', async () => {
  const originalSource = Object.getOwnPropertyDescriptor(globalThis, 'EventSource'),
    originalFetch = globalThis.fetch;
  let current: { emit: (name: string, data: unknown) => void } | undefined;
  class Source {
    handlers = new Map<string, (e: MessageEvent<string>) => void>();
    onerror: (() => void) | null = null;
    constructor() {
      current = this;
    }
    addEventListener(name: string, handler: (e: MessageEvent<string>) => void): void {
      this.handlers.set(name, handler);
    }
    emit(name: string, data: unknown): void {
      this.handlers.get(name)?.(new MessageEvent(name, { data: JSON.stringify(data) }));
    }
    close(): void {}
  }
  Object.defineProperty(globalThis, 'EventSource', { configurable: true, writable: true, value: Source });
  const actions: string[] = [],
    screens: number[] = [];
  let refreshed = 0;
  globalThis.fetch = async (resource, init) => {
    const path = String(resource);
    if (path.includes('/api/pointer')) {
      const body = record(JSON.parse(String(init?.body)));
      actions.push(String(body['action']));
      return body['action'] === 'tap'
        ? Response.json({ error: 'terminal size changed; retry gesture', code: 'stale_geometry' }, { status: 409 })
        : Response.json({ ok: true });
    }
    if (path.includes('/api/screen')) {
      refreshed++;
      if (refreshed === 2)
        current?.emit('screen', { pane: '%1', width: 95, height: 30, text: 'newer', mouse: true, mode: '' });
      if (refreshed === 3)
        return Response.json({ pane: '%2', width: 95, height: 35, text: 'other', mouse: true, mode: '' });
      return Response.json({ pane: '%1', width: 95, height: 25, text: 'fresh', mouse: true, mode: '' });
    }
    return Response.json({ ok: true });
  };
  const watch = watchScreen({
    url: 'https://resize-host',
    pane: '%1',
    onScreen: (s) => {
      screens.push(s.height);
    },
    onStatus: () => {},
  });
  try {
    current?.emit('viewer', { viewer: 'b'.repeat(32) });
    current?.emit('screen', { pane: '%1', width: 95, height: 40, text: 'old', mouse: true, mode: '' });
    await watch.pointer({ action: 'tap', x: 1, y: 1, width: 95, height: 40, delta: 0 });
    assert.deepEqual(actions, ['tap', 'reset']);
    assert.equal(refreshed, 1);
    assert.deepEqual(screens, [40, 25]);
    for (const height of [25, 30]) {
      await watch.pointer({ action: 'tap', x: 1, y: 1, width: 95, height, delta: 0 });
    }
    assert.deepEqual(screens, [40, 25, 30], 'late refreshes and other panes cannot replace the live frame');
  } finally {
    watch.close();
    await Promise.resolve();
    globalThis.fetch = originalFetch;
    if (originalSource) Object.defineProperty(globalThis, 'EventSource', originalSource);
    else Reflect.deleteProperty(globalThis, 'EventSource');
  }
});

test('obsolete resize errors preserve the latest size; external geometry and retired ownership settle once', async () => {
  const originalSource = Object.getOwnPropertyDescriptor(globalThis, 'EventSource'),
    native = globalThis.fetch;
  let current: Source | undefined;
  class Source {
    handlers = new Map<string, (e: MessageEvent<string>) => void>();
    onerror: (() => void) | null = null;
    constructor() {
      current = this;
    }
    addEventListener(name: string, fn: (e: MessageEvent<string>) => void): void {
      this.handlers.set(name, fn);
    }
    emit(name: string, data: unknown): void {
      this.handlers.get(name)?.(new MessageEvent(name, { data: JSON.stringify(data) }));
    }
    close(): void {}
  }
  Object.defineProperty(globalThis, 'EventSource', { configurable: true, writable: true, value: Source });
  const requests: { cols: number; rows: number }[] = [],
    errors: string[] = [];
  let finish: ((r: Response) => void) | undefined;
  const settle = async (): Promise<void> => {
    for (let i = 0; i < 50; i++) await Promise.resolve();
  };
  globalThis.fetch = async (r, i) => {
    const body = record(JSON.parse(String(i?.body)));
    if (String(r).endsWith('/api/viewport') && typeof body['cols'] === 'number') {
      requests.push({ cols: body['cols'], rows: Number(body['rows']) });
      if (requests.length === 1)
        return await new Promise<Response>((resolve) => {
          finish = resolve;
        });
      return Response.json({ ok: true, size: requests.length === 2 ? [80, 40] : null });
    }
    return Response.json({ ok: true });
  };
  const watch = watchScreen({
    url: 'https://tablet-size-host',
    pane: '%1',
    onScreen: () => {},
    onStatus: () => {},
    onViewportError: (e) => {
      errors.push(e);
    },
  });
  try {
    current?.emit('viewer', { viewer: 'd'.repeat(32) });
    watch.setViewport({ cols: 95, rows: 40 });
    await settle();
    watch.setViewport({ cols: 80, rows: 40 });
    finish!(Response.json({ error: 'old size failed' }, { status: 409 }));
    await settle();
    assert.deepEqual(requests, [
      { cols: 95, rows: 40 },
      { cols: 80, rows: 40 },
    ]);
    assert.deepEqual(errors, [], 'a stale failure must not disable tablet sizing');
    current?.emit('screen', { pane: '%1', width: 100, height: 40, text: 'desktop edit', mouse: true, mode: '' });
    await settle();
    assert.equal(requests.length, 3, 'geometry drift rechecks the lease');
    assert.deepEqual(errors, [''], 'superseded ownership quietly enables read-only fallback');
    current?.emit('screen', { pane: '%1', width: 100, height: 40, text: 'more output', mouse: true, mode: '' });
    await settle();
    assert.equal(requests.length, 3);
  } finally {
    watch.close();
    await settle();
    globalThis.fetch = native;
    if (originalSource) Object.defineProperty(globalThis, 'EventSource', originalSource);
    else Reflect.deleteProperty(globalThis, 'EventSource');
  }
});

test('a dropped viewport request is retried; only repeated failure or a refusal disables sizing', async () => {
  const names = ['setTimeout', 'clearTimeout', 'EventSource', 'fetch'] as const;
  const originals = new Map(names.map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]));
  const replace = (key: string, value: unknown): void => {
    Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  };
  let seq = 0;
  const timers = new Map<number, { fn: () => void; ms: number }>();
  replace('setTimeout', (fn: () => void, ms: number) => {
    const id = ++seq;
    timers.set(id, { fn, ms });
    return id;
  });
  replace('clearTimeout', (id: number) => timers.delete(id));
  const settle = async (): Promise<void> => {
    for (let i = 0; i < 50; i++) await Promise.resolve();
  };
  // Fire the pending retry, if any, and report its delay.
  const retry = async (): Promise<number | null> => {
    const next = [...timers].find(([, t]) => t.ms === 1000 || t.ms === 2000);
    if (!next) return null;
    timers.delete(next[0]);
    next[1].fn();
    await settle();
    return next[1].ms;
  };
  let current: Source | undefined;
  class Source {
    handlers = new Map<string, (e: MessageEvent<string>) => void>();
    onerror: (() => void) | null = null;
    constructor() {
      current = this;
    }
    addEventListener(name: string, fn: (e: MessageEvent<string>) => void): void {
      this.handlers.set(name, fn);
    }
    emit(name: string, data: unknown): void {
      this.handlers.get(name)?.(new MessageEvent(name, { data: JSON.stringify(data) }));
    }
    close(): void {}
  }
  replace('EventSource', Source);
  let attempts = 0,
    outcomes: ('drop' | 'ok' | 'refuse')[] = [];
  const errors: string[] = [];
  replace('fetch', async (resource: unknown, init?: RequestInit) => {
    const body = record(JSON.parse(String(init?.body)));
    if (!String(resource).endsWith('/api/viewport') || typeof body['cols'] !== 'number')
      return Response.json({ ok: true });
    const outcome = outcomes[attempts++] ?? 'ok';
    if (outcome === 'drop') throw new TypeError('network connection was lost');
    return outcome === 'ok'
      ? Response.json({ ok: true, size: [body['cols'], body['rows']] })
      : Response.json({ error: 'desktop layout changed' }, { status: 409 });
  });
  const open = (host: string): ReturnType<typeof watchScreen> => {
    const watch = watchScreen({
      url: host,
      pane: '%1',
      onScreen: () => {},
      onStatus: () => {},
      onViewportError: (e) => {
        errors.push(e);
      },
    });
    current?.emit('viewer', { viewer: 'e'.repeat(32) });
    return watch;
  };
  try {
    outcomes = ['drop', 'ok'];
    const rotated = open('https://rotated-host');
    rotated.setViewport({ cols: 95, rows: 50 });
    await settle();
    rotated.setViewport({ cols: 80, rows: 40 });
    await settle();
    assert.equal(await retry(), null, 'a new size cancels retries for the old one');
    rotated.close();
    await settle();
    attempts = 0;
    outcomes = ['drop', 'drop', 'ok'];
    const flaky = open('https://flaky-host');
    flaky.setViewport({ cols: 95, rows: 50 });
    await settle();
    assert.equal(attempts, 1);
    assert.deepEqual(errors, [], 'one lost request is not a refusal');
    // The pane is still at its desktop size while the retry waits; frames of a busy
    // agent must not turn the backoff into three immediate attempts.
    for (let i = 0; i < 5; i++) {
      current?.emit('screen', { pane: '%1', width: 200, height: 45, text: 'output ' + i, mouse: true, mode: '' });
      await settle();
    }
    assert.equal(attempts, 1, 'frames do not bypass the retry delay');
    assert.deepEqual(errors, []);
    assert.equal(await retry(), 1000);
    assert.equal(await retry(), 2000);
    assert.equal(attempts, 3);
    assert.deepEqual(errors, []);
    assert.equal(await retry(), null, 'success ends the retries');
    flaky.close();
    await settle();
    attempts = 0;
    outcomes = ['drop', 'drop', 'drop'];
    const down = open('https://down-host');
    down.setViewport({ cols: 95, rows: 50 });
    await settle();
    await retry();
    await retry();
    assert.equal(attempts, 3);
    assert.deepEqual(errors, ['viewport request failed'], 'a host that stays unreachable falls back to local reflow');
    down.close();
    await settle();
    attempts = 0;
    outcomes = ['refuse'];
    errors.length = 0;
    const refused = open('https://refusing-host');
    refused.setViewport({ cols: 95, rows: 50 });
    await settle();
    assert.equal(attempts, 1);
    assert.deepEqual(errors, ['desktop layout changed'], 'an answer from the daemon is final');
    assert.equal(await retry(), null);
    attempts = 0;
    outcomes = ['drop'];
    errors.length = 0;
    const closed = open('https://closing-host');
    closed.setViewport({ cols: 95, rows: 50 });
    await settle();
    closed.close();
    await settle();
    assert.equal(await retry(), null, 'closing cancels a pending retry');
    assert.deepEqual(errors, []);
    refused.close();
    await settle();
  } finally {
    for (const [key, descriptor] of originals) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else Reflect.deleteProperty(globalThis, key);
    }
  }
});

test('a screen that comes as its changed lines builds on the one before it, or is refused', () => {
  const change = { pane: '%1', head: 1, tail: 1, lines: ['x', 'y'] };
  assert.equal(wholeScreen(change, 'a\nb\nc')['text'], 'a\nx\ny\nc');
  assert.equal(wholeScreen({ ...change, lines: [] }, 'a\nb\nc')['text'], 'a\nc');
  assert.equal(wholeScreen({ ...change, head: 0, tail: 0 }, '')['text'], 'x\ny');
  assert.deepEqual(wholeScreen({ text: 'whole' }, 'a'), { text: 'whole' });
  assert.throws(() => wholeScreen(change, null));
  assert.throws(() => wholeScreen(change, 'a'));
});
