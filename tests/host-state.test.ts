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
  sortSessionRows,
  STATE_ORDER,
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
    recentLinks: [],
    unseen: false,
    latestRequest: '',
    latestResponse: '',
    activity: '',
    tool: '',
    message: '',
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

test('sortSessionRows orders live before offline, by STATE_ORDER, then state_at, reversed without mutating input', () => {
  assert.equal(STATE_ORDER['needs_you'], 0);
  const rows = [
    { h: 'a', s: makeSession({ pane: '%1', state: 'idle', state_at: 100 }), live: true },
    { h: 'b', s: makeSession({ pane: '%2', state: 'needs_you', state_at: 50 }), live: true },
    { h: 'c', s: makeSession({ pane: '%3', state: 'working', state_at: 200 }), live: true },
    { h: 'd', s: makeSession({ pane: '%4', state: 'working', state_at: 300 }), live: true },
    { h: 'e', s: makeSession({ pane: '%5', state: 'needs_you', state_at: 500 }), live: false },
  ];
  const before = rows.map((r) => r.s.pane);
  const sorted = sortSessionRows(rows);
  assert.deepEqual(
    rows.map((r) => r.s.pane),
    before,
  );
  // Pre-reverse priority: %2 (live needs_you), %4 (live working 300), %3 (live working 200), %1 (live idle), %5 (offline)
  // Reversed: %5, %1, %3, %4, %2
  assert.deepEqual(
    sorted.map((r) => r.s.pane),
    ['%5', '%1', '%3', '%4', '%2'],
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
    assert.deepEqual(await fetchHostSessions('', 'old', false), { data: null, etag: 'old' });
    globalThis.fetch = async () => Response.json({ sessions: [] });
    assert.deepEqual(await fetchHostSessions('', 'old', false), { data: { sessions: [] }, etag: '' });
  } finally {
    globalThis.fetch = original;
  }
});
