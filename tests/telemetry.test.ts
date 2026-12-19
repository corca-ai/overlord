import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createHost } from '../web/src/host-state';
import { MetricsPoller } from '../web/src/metrics-poll';
import { bucket, diskGauge, diskLabel, interpolate, merge, parseMetrics, type Sample } from '../web/src/metrics';
import {
  bankedText,
  codexAccountNumbers,
  expiresIn,
  parseQuotas,
  quotaColors,
  quotaHeadroom,
  quotaRows,
  quotaSummary,
  quotaWindow,
  resetIn,
} from '../web/src/quotas';

const sample = (seq: number, cpu: number | null): Sample => ({ seq, at: seq * 5000, cpu, gpu: null, mem: 50 });

test('incremental history, restart, capacity, spike-preserving buckets', () => {
  const first = parseMetrics({ capacity: 4, mem_total: 8, samples: [sample(1, 10), sample(2, 20)] });
  const updated = merge(first, { disk: null, capacity: 4, memTotal: 16, samples: [] });
  assert.equal(updated.memTotal, 16, 'metadata can change between samples');
  assert.deepEqual(updated.samples, first.samples);
  const next = merge(
    first,
    parseMetrics({ capacity: 4, mem_total: 8, samples: [sample(3, 30), sample(4, 40), sample(5, 50)] }),
  );
  assert.deepEqual(
    next.samples.map((s) => s.seq),
    [2, 3, 4, 5],
    'one hour cap',
  );
  const restarted = merge(next, parseMetrics({ capacity: 4, mem_total: 8, samples: [sample(1, 99)] }));
  assert.deepEqual(
    restarted.samples.map((s) => s.seq),
    [1],
    'daemon restart replaces history',
  );
  assert.throws(() => parseMetrics({ capacity: 4, mem_total: 8, samples: [{ seq: 'x' }] }));
  assert.deepEqual(parseMetrics({ capacity: 4, mem_total: 8, samples: [{ ...sample(1, 250) }] }).samples[0]?.cpu, 100);
  const samples = [sample(1, 5), sample(2, 90), sample(3, null), sample(4, 10)];
  assert.deepEqual(bucket(samples, 'cpu', 2, 4, 20000), [90, 10], 'short spike survives downsampling, gap ignored');
  assert.deepEqual(bucket(samples.slice(2), 'cpu', 2, 4, 20000), [null, 10], 'partial history is right-aligned');
});

test('wall-clock buckets preserve sleep gaps and align hosts even while offline', () => {
  const samples = [sample(1, 10), { ...sample(2, 90), at: 25000 }];
  assert.deepEqual(bucket(samples, 'cpu', 6, 6, 30000), [10, null, null, null, 90, null]);
  assert.deepEqual(bucket(samples, 'cpu', 6, 6, 40000), [null, null, 90, null, null, null]);
  assert.deepEqual(bucket(samples, 'cpu', 6, 6, 60000), [null, null, null, null, null, null]);
});

test('interpolate linearly fills short interior missing runs while preserving longer, leading, and trailing gaps', () => {
  assert.deepEqual(interpolate([]), []);
  assert.deepEqual(interpolate([null, null, null]), [null, null, null]);
  assert.deepEqual(interpolate([null, 50, null]), [null, 50, null]);
  assert.deepEqual(interpolate([10, null, null, 40, null]), [10, 20, 30, 40, null]);
  assert.deepEqual(interpolate([10, null, null, null, 90, null]), [10, null, null, null, 90, null]);
  assert.deepEqual(interpolate([null, 0, null, 100, null, null, 40, null, null, null, 80, null]), [
    null,
    0,
    50,
    100,
    80,
    60,
    40,
    null,
    null,
    null,
    80,
    null,
  ]);
});

const now = 1700000000000;
const account = (id: string, provider = 'codex', updated_at = now) => ({
  id,
  provider,
  updated_at,
  error: null,
  banked: 2,
  banked_expires_at: now / 1000 + 86400,
  windows: [{ label: '7d', remaining: 9, resets_at: now / 1000 + 3600 }],
});
const snapshot = (accounts: unknown[]) => parseQuotas({ updated_at: now, accounts });

test('quota snapshots survive localStorage serialization and reload without losing account metadata', () => {
  const parsed = snapshot([account('one', 'google')]);
  assert.deepEqual(parseQuotas(JSON.parse(JSON.stringify(parsed))), parsed);
});

test('shared quotas remain visible across host addresses without changing the host account badge', () => {
  const parsed = parseQuotas({
    updated_at: now,
    accounts: [account('z-local')],
    shared_accounts: [account('a-remote'), account('google', 'google'), account('go', 'go')],
  });
  const restored = parseQuotas(JSON.parse(JSON.stringify(parsed)));
  assert.deepEqual(restored, parsed);
  assert.deepEqual(codexAccountNumbers({ local: restored }, now), { local: 2 });
  assert.equal(quotaRows([restored], now).find((row) => row.label === 'Google')!.account!.id, 'google');
  assert.equal(quotaRows([restored], now).find((row) => row.label === 'Go')!.account!.id, 'go');
});

test('host account badges use the same account numbering as the quota header, including shared and cached identities', () => {
  const snapshots = {
    hostA: snapshot([account('z-shared')]),
    hostB: snapshot([{ ...account('z-shared'), windows: [], error: 'usage unavailable' }]),
    hostC: snapshot([account('a-second')]),
    unknown: snapshot([account('claude', 'claude')]),
  };
  assert.deepEqual(codexAccountNumbers(snapshots, now), { hostA: 2, hostB: 2, hostC: 1 });
  const numbers = codexAccountNumbers(snapshots, now);
  const header = quotaRows(Object.values(snapshots), now);
  for (const [host, n] of Object.entries(numbers)) {
    assert.equal(header[n - 1]!.account!.id, snapshots[host as keyof typeof snapshots].accounts[0]!.id);
  }
  assert.deepEqual(codexAccountNumbers({ ambiguous: snapshot([account('one'), account('two')]) }, now), {});
  assert.deepEqual(codexAccountNumbers({}, now), {});
});

test('a newer failed reading from another host cannot replace a usable reading of the same subscription', () => {
  const good = snapshot([account('google-one', 'google', now)]);
  const failed = snapshot([
    { ...account('google-one', 'google', now + 1000), windows: [], error: 'usage unavailable' },
  ]);
  const rows = quotaRows([good, failed], now);
  assert.equal(rows.find((r) => r.label === 'Google')!.account!.windows.length, 1);
  assert.equal(quotaRows([failed, good], now).find((r) => r.label === 'Google')!.account!.error, '');
});

test('five subscription rows merge identical accounts across hosts and retain two different Codex accounts', () => {
  const rows = quotaRows([
    snapshot([account('same'), account('claude', 'claude')]),
    snapshot([account('same', 'codex', now + 1), account('other'), account('go', 'go')]),
  ]);
  assert.equal(rows.length, 5);
  assert.equal(rows.filter((r) => r.account?.provider === 'codex').length, 2);
  assert.equal(rows.find((r) => r.account?.id === 'same')!.account!.updatedAt, now + 1);
  assert.equal(rows.find((r) => r.label === 'Google')!.account, null);
});

test('each banked reset retains its own expiry; 72 hours is included in hour display', () => {
  const expiry = (hours: number) => now / 1000 + hours * 3600;
  const a = snapshot([{ ...account('one'), banked_expiries: [expiry(24), expiry(240)] }]).accounts[0]!;
  assert.equal(bankedText(a, now), '24h, 10d');
  assert.equal(expiresIn(expiry(72), now), '72h');
  assert.equal(expiresIn(expiry(72) + 1, now), '3d');
  assert.equal(expiresIn(expiry(1.1), now), '2h');
  assert.equal(expiresIn(null, now), '–');
  assert.equal(bankedText({ ...a, bankedExpiries: [null, expiry(240)] }, now), '–, 10d');
  assert.equal(bankedText({ ...a, bankedExpiries: [] }, now), '–');
  assert.equal(bankedText({ ...a, banked: 0 }, now), '–');
  assert.equal(bankedText({ ...a, banked: null }, now), '–');
  const old = snapshot([account('legacy')]).accounts[0]!;
  assert.equal(bankedText(old, now), '24h, –');
});

test('uniform period columns choose the tightest current window without using expired windows', () => {
  const a = snapshot([
    {
      ...account('one'),
      windows: [
        { label: '5h', remaining: 20, resets_at: now / 1000 + 3600 },
        { label: '5h', remaining: 5, resets_at: now / 1000 + 7200 },
        { label: '5h', remaining: 0, resets_at: now / 1000 - 1 },
      ],
    },
  ]).accounts[0]!;
  assert.equal(quotaWindow(a, '5h', now)?.remaining, 5);
  assert.equal(quotaWindow(a, '7d', now), null);
});

test('unknown banked resets stay unknown and expired windows are never shown as a fresh allowance', () => {
  const a = snapshot([{ ...account('one'), banked: null }]).accounts[0]!;
  assert.equal(a.banked, null);
  assert.equal(quotaSummary(a, now), '7d 9% ↻ 60m');
  assert.equal(quotaSummary(a, now + 3600001), 'refresh pending');
  assert.equal(quotaSummary({ ...a, error: 'login required', windows: [] }, now), 'login required');
  assert.equal(resetIn(null, now), '–');
  assert.equal(resetIn(now / 1000 + 65, now), '2m');
  for (const bad of [{ remaining: 101 }, { remaining: -1 }, { remaining: '9' }]) {
    assert.throws(() => snapshot([{ ...account('bad'), windows: [{ label: '7d', resets_at: null, ...bad }] }]));
  }
  assert.throws(() => snapshot([{ ...account('bad'), banked: 1.5 }]));
});

test('reset countdown uses minutes through two hours and hours through two days', () => {
  const after = (hours: number) => now / 1000 + hours * 3600;
  assert.equal(resetIn(after(2), now), '120m');
  assert.equal(resetIn(after(2) + 1, now), '2h');
  assert.equal(resetIn(after(48), now), '48h');
  assert.equal(resetIn(after(48) + 1, now), '2d');
  assert.equal(resetIn(now / 1000 - 1, now), '0m');
  assert.equal(expiresIn(after(60), now), '60h');
});

test('pace colors classify into three discrete steps: fast, on-pace, and slow', () => {
  const fast = { label: '7d', remaining: 35, resetsAt: now / 1000 + 3.5 * 86400 };
  const onPace = { label: '7d', remaining: 50, resetsAt: now / 1000 + 3.5 * 86400 };
  const slow = { label: '7d', remaining: 70, resetsAt: now / 1000 + 3.5 * 86400 };
  assert.equal(quotaHeadroom(fast, now), 0.7);
  assert.equal(quotaHeadroom(onPace, now), 1);
  assert.equal(quotaHeadroom(slow, now), 1.4);
  const color = quotaColors([fast, onPace, slow], now);
  assert.equal(color(fast), 'oklch(0.60 0.085 28)');
  assert.equal(color(onPace), 'oklch(0.56 0.008 250)');
  assert.equal(color(slow), 'oklch(0.60 0.085 225)');
  assert.equal(quotaColors([fast], now)(fast), 'oklch(0.60 0.085 28)');
  assert.equal(color({ ...fast, resetsAt: null }), 'var(--dim)');
  assert.equal(quotaHeadroom({ ...fast, resetsAt: now / 1000 }, now), null);
  const end = Date.UTC(2026, 2, 31) / 1000;
  const start = Date.UTC(2026, 1, 28);
  assert.equal(quotaHeadroom({ label: 'month', remaining: 100, resetsAt: end }, start), 1);
});

test('disk free space updates without new samples and clears on older peers', () => {
  const read = (disk?: unknown) => parseMetrics({ capacity: 4, mem_total: 8, samples: [], disk });
  const first = { ...read({ available: 40, total: 100 }), samples: [sample(1, 50)] };
  const next = merge(first, read({ available: 0, total: 100 }));
  assert.deepEqual(next.disk, { available: 0, total: 100 });
  assert.equal(next.samples, first.samples);
  assert.equal(merge(next, read()).disk, null);
  assert.equal(read([]).disk, null);
  assert.equal(read({ available: 2, total: 1 }).disk, null);
  assert.equal(read({ available: 0, total: 0 }).disk, null);
  assert.deepEqual([0, 42, 500e6, 7.25e9, 642e9, 1.54e12].map(diskLabel), [
    '0 B',
    '<1 MB',
    '500 MB',
    '7.2 GB',
    '642 GB',
    '1.5 TB',
  ]);
});

test('home gauge fills unavailable space and shares quota colors according to remaining space', () => {
  const gauge = (available: number) => diskGauge({ available, total: 100 });
  assert.deepEqual(diskGauge(null), { used: 0, color: 'transparent' });
  assert.deepEqual(gauge(0), { used: 100, color: 'oklch(0.60 0.085 28)' });
  assert.deepEqual(gauge(10), { used: 90, color: gauge(0).color });
  assert.deepEqual(gauge(20), { used: 80, color: 'oklch(0.56 0.008 250)' });
  assert.deepEqual(gauge(25), { used: 75, color: 'oklch(0.60 0.085 225)' });
  assert.deepEqual(gauge(100), { used: 0, color: gauge(25).color });
});

test('a newer peer provider cannot hide a known quota with the same account id', () => {
  const parsed = parseQuotas({
    updated_at: now,
    accounts: [account('one')],
    shared_accounts: [account('one', 'future', now + 1)],
  });
  const restored = parseQuotas(JSON.parse(JSON.stringify(parsed)));
  assert.deepEqual(restored, parsed);
  assert.equal(quotaRows([restored], now).find((row) => row.account)?.account?.provider, 'codex');
  assert.throws(() => snapshot([{ ...account('bad'), provider: 42 }]));
});

test('a gap invalidates home space but keeps samples and their cursor', async (t) => {
  const { host } = createHost({ name: 'local', url: '' });
  const metrics = new MetricsPoller(
    () => true,
    () => true,
  );
  t.after(() => metrics.pause(host));
  const current = () => metrics.readings.get(host.name);
  const disk = { available: 8, total: 100 };
  const read = (...samples: Sample[]) => Response.json({ capacity: 4, mem_total: 8, samples, disk });
  let response = read(sample(3, 40));
  const requests = t.mock.method(globalThis, 'fetch', async () => response);
  await metrics.poll(host);
  assert.deepEqual(current()?.disk, disk);
  response = read(sample(4, 70));
  const pending = metrics.poll(host);
  metrics.pause(host);
  assert.equal(current()?.disk, null);
  await metrics.poll(host);
  await pending;
  assert.equal(current()?.disk, null);
  Object.assign(host, { fails: 3, error: 'offline' });
  response = read(sample(5, 80));
  await metrics.poll(host);
  assert.equal(current()?.disk, null);
  Object.assign(host, { fails: 0, error: null });
  response = read();
  await metrics.poll(host);
  assert.deepEqual(current()?.disk, disk);
  response = new Response(null, { status: 503 });
  await metrics.poll(host);
  assert.equal(current()?.disk, null);
  assert.deepEqual(
    current()?.samples.map((s) => s.cpu),
    [40, 70, 80],
  );
  assert.deepEqual(
    requests.mock.calls.map((call) => call.arguments[0]),
    [0, 3, 4, 5, 5].map((seq) => `/api/metrics?since=${seq}`),
  );
});
