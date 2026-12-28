import assert from 'node:assert/strict';
import { test } from 'node:test';
import { clock } from '../web/src/format';
import {
  backoffMs,
  countUnreadSessions,
  fetchHostSessions,
  hasShortRunningTask,
  hostConnectionNotice,
  isHostFailed,
  isHostOnline,
  metricsPollInterval,
  sessionPollInterval,
} from '../web/src/host-state';
import type { Session } from '../web/src/protocol';

function makeSession(overrides: Partial<Session> = {}): Session {
  return {
    pane: '%1',
    target: 'dev:0.0',
    tmuxSession: 'dev',
    windowIndex: '0',
    windowName: 'main',
    paneIndex: '0',
    agent: 'codex',
    cwd: '/tmp',
    branch: 'main',
    position: { top: 0, left: 0 },
    task: null,
    state: 'idle',
    state_at: 1000,
    state_approx: false,
    pendingQuestions: 0,
    headless: false,
    recentLinks: [],
    unseen: false,
    latestRequest: '',
    latestResponse: '',
    activity: '',
    tool: '',
    message: '',
    name: '',
    project: '',
    nameDuplicate: false,
    labelProblem: '',
    unread: 0,
    waiting: false,
    ...overrides,
  };
}

test('backoffMs clamps failure count into schedule', () => {
  assert.equal(backoffMs(0), 5000);
  assert.equal(backoffMs(1), 5000);
  assert.equal(backoffMs(2), 10000);
  assert.equal(backoffMs(3), 20000);
  assert.equal(backoffMs(4), 30000);
  assert.equal(backoffMs(99), 30000);
});

test('isHostFailed and isHostOnline enforce three-failure threshold', () => {
  assert.equal(isHostFailed({ error: null, fails: 5 }), false);
  assert.equal(isHostFailed({ error: 'timeout', fails: 2 }), false);
  assert.equal(isHostFailed({ error: 'timeout', fails: 3 }), true);

  assert.equal(isHostOnline({ error: null, fails: 0, connected: true }), true);
  assert.equal(isHostOnline({ error: 'timeout', fails: 2, connected: true }), true);
  assert.equal(isHostOnline({ error: 'timeout', fails: 3, connected: true }), false);
  assert.equal(isHostOnline({ error: null, fails: 0, connected: false }), false);
});

test('hostConnectionNotice formats tailnet offline, tailnet no daemon, and unreachable notices', () => {
  assert.equal(hostConnectionNotice({ name: 'mac', error: 'timeout', fails: 2, connected: true, savedAt: 0 }), '');

  const lastSeen = '2026-01-02T03:04:05.000Z';
  const savedAt = 1_700_000_000_000;
  assert.equal(
    hostConnectionNotice(
      { name: 'mac', error: 'timeout', fails: 3, connected: false, savedAt },
      { online: false, last_seen: lastSeen },
    ),
    `mac: asleep/offline since ${clock(Date.parse(lastSeen))} · data ${clock(savedAt)} · retry 20s`,
  );

  assert.equal(
    hostConnectionNotice(
      { name: 'mac', error: 'timeout', fails: 4, connected: false, savedAt: 0 },
      { online: true, last_seen: '' },
    ),
    'mac: on tailnet, overlord not responding (timeout) · retry 30s',
  );

  const lastOk = 1_700_000_123_000;
  assert.equal(
    hostConnectionNotice({ name: 'box', error: 'HTTP 502', fails: 3, connected: false, savedAt }, undefined, lastOk),
    `box: unreachable (HTTP 502) · data ${clock(lastOk)} · retry 20s`,
  );
});

test('countUnreadSessions counts unseen, needs_you, and pendingQuestions only on online hosts', () => {
  const count = countUnreadSessions([
    {
      online: true,
      sessions: [
        makeSession({ pane: '%1', unseen: true }),
        makeSession({ pane: '%2', state: 'needs_you' }),
        makeSession({ pane: '%3', pendingQuestions: 2 }),
        makeSession({ pane: '%4', state: 'idle' }),
        makeSession({ pane: '%5', unseen: true, state: 'needs_you', pendingQuestions: 1 }),
      ],
    },
    {
      online: false,
      sessions: [makeSession({ pane: '%6', unseen: true, state: 'needs_you' })],
    },
    { online: true, sessions: undefined },
  ]);
  assert.equal(count, 4);
});

test('sessionPollInterval and metricsPollInterval reflect visibility, focus, and active host', () => {
  assert.equal(sessionPollInterval({ listVisible: true, focused: true, hasActive: false, anyBusy: true }), 5000);
  assert.equal(sessionPollInterval({ listVisible: true, focused: true, hasActive: false, anyBusy: false }), 10_000);
  assert.equal(sessionPollInterval({ listVisible: true, focused: false, hasActive: false }), 12_000);
  assert.equal(sessionPollInterval({ listVisible: false, focused: true, hasActive: true, anyBusy: true }), 5000);
  assert.equal(sessionPollInterval({ listVisible: false, focused: true, hasActive: true, anyBusy: false }), 10_000);
  assert.equal(sessionPollInterval({ listVisible: false, focused: false, hasActive: true }), 12_000);
  assert.equal(sessionPollInterval({ listVisible: false, focused: true, hasActive: false }), 15_000);

  assert.equal(metricsPollInterval(true, false), 5000);
  assert.equal(metricsPollInterval(false, false), 20_000);
  assert.equal(metricsPollInterval(true, true), 30_000);
});

test('hasShortRunningTask detects live unfinished tasks younger than 60s', () => {
  const now = 100_000;
  assert.equal(
    hasShortRunningTask([{ live: true, s: makeSession({ task: { started_at: 50_000, finished_at: null } }) }], now),
    true,
  );
  assert.equal(
    hasShortRunningTask([{ live: true, s: makeSession({ task: { started_at: 30_000, finished_at: null } }) }], now),
    false,
  );
  assert.equal(
    hasShortRunningTask([{ live: true, s: makeSession({ task: { started_at: 90_000, finished_at: 95_000 } }) }], now),
    false,
  );
  assert.equal(
    hasShortRunningTask([{ live: false, s: makeSession({ task: { started_at: 90_000, finished_at: null } }) }], now),
    false,
  );
});

test('only a 304 can reuse an old session tag when the response lacks one', async () => {
  const original = globalThis.fetch;
  try {
    globalThis.fetch = async () => new Response(null, { status: 304 });
    assert.deepEqual(await fetchHostSessions('', 'old', null), { data: null, etag: 'old' });
    globalThis.fetch = async () => Response.json({ sessions: [] });
    assert.deepEqual(await fetchHostSessions('', 'old', null), { data: { sessions: [], held: [] }, etag: '' });
  } finally {
    globalThis.fetch = original;
  }
});

test('a host that does not answer is told to have timed out', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  t.mock.method(
    globalThis,
    'fetch',
    (_: string, { signal }: { signal: AbortSignal }) =>
      new Promise((_resolve, reject) => {
        signal.addEventListener('abort', () => {
          reject(signal.reason as Error);
        });
      }),
  );
  const asked = assert.rejects(fetchHostSessions('', '', null), { message: 'timeout' });
  t.mock.timers.tick(6000);
  await asked;
});
