// What is known of every host, how often it is asked, and what counts as seen by whom.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import { hide, looked } from './page/plain';
import { pass, useClock } from './page/clock';
import { FakeHost, Refusal, Stream, session, type FakeSession } from './page/host';
import type { Selection } from '../web/src/fleet.svelte.ts';

const { Fleet } = await import('../web/src/fleet.svelte.ts');

useClock(true);
/** Large steps, as nothing here is timed closer. */
const wait = (ms: number): Promise<void> => pass(ms, 500);
const page = { selected: null as Selection | null, listVisible: true, focused: true, touch: false, apart: false };
let fleet: InstanceType<typeof Fleet>;
let mac: FakeHost;
let leaving: AbortController;

beforeEach(() => {
  Object.assign(page, { selected: null, listVisible: true, focused: true, touch: false, apart: false });
  localStorage.clear();
});
afterEach(() => {
  fleet.stop();
  leaving.abort();
  hide(false);
  looked.focused = true;
  FakeHost.all.clear();
  Stream.open.clear();
});

async function watch(sessions: Record<string, FakeSession[]>, feeds = false): Promise<void> {
  const hosts = Object.entries(sessions).map(
    ([name, list], i) => new FakeHost(name, i ? `https://${name}.example` : '', list),
  );
  for (const host of hosts) host.feeds = feeds;
  mac = hosts[0]!;
  fleet = new Fleet({
    selected: () => page.selected,
    listVisible: () => page.listVisible,
    statsVisible: () => false,
    focused: () => page.focused,
    counting: () => false,
    touch: page.touch,
    apart: () => page.apart,
  });
  fleet.add(hosts.map(({ name, url }) => ({ name, url })));
  leaving = new AbortController();
  fleet.presence.attach(leaving.signal);
  fleet.askAll();
  await pass(20);
}
const select = (pane: string, name = 'mac'): void => {
  page.selected = { host: fleet.byName(name)!, pane };
  fleet.markSeen(page.selected.host, pane);
};
const panes = (name = 'mac'): string[] => fleet.sessions[name]!.sessions.map((s) => s.pane);
const unseen = (pane = '%1'): boolean => fleet.sessions['mac']!.sessions.find((s) => s.pane === pane)!.unseen;
const asked = (): number => mac.sent('/api/sessions').length;
const move = (): boolean => window.dispatchEvent(new Event('pointermove'));

test('what changes on a host appears by itself, and a hidden page asks nothing', async () => {
  await watch({ mac: [session('%1', { state: 'working' })] });
  mac.sessions = [session('%1'), session('%5')];
  await wait(4000);
  assert.deepEqual(panes(), ['%1']);
  await wait(1000);
  assert.deepEqual(panes(), ['%1', '%5']);
  hide(true);
  fleet.pause();
  const before = mac.asked.length;
  await pass(600_000, 10_000);
  assert.equal(mac.asked.length, before);
  hide(false);
  fleet.askAll();
  await pass(5);
  assert.ok(mac.asked.length > before);
});

test('a host that cannot be reached keeps its panes, and is asked less and less often', async () => {
  await watch({ mac: [session('%1', { state: 'working' })] });
  mac.answers['/api/sessions'] = () => new Refusal(500, 'broken');
  const at: number[] = [];
  let last = asked();
  for (let s = 0; s < 80; s++) {
    await wait(1000);
    if (asked() !== last) at.push(s + 1);
    last = asked();
  }
  assert.deepEqual(at, [5, 10, 20, 40, 70]);
  assert.deepEqual(panes(), ['%1']);
  assert.match(fleet.notice(fleet.byName('mac')!), /^mac: unreachable \(HTTP 500\)/);
});

test('a host that sends its sessions is not asked for them', async () => {
  await watch({ mac: [session('%1', { state: 'working' })] }, true);
  assert.match(mac.feed()!.url, /viewer=[0-9a-f]{32}&every=5000&active=1&idle=\d+$/);
  mac.update([session('%1'), session('%5')]);
  assert.deepEqual(panes(), ['%1', '%5']);
  await wait(29_000);
  assert.equal(asked() + mac.sent('/api/sessions/keep').length, 0);
  await wait(1000);
  assert.equal(mac.sent('/api/sessions/keep').length, 1, 'a sign of life');
  fleet.pause();
  await pass(5);
  assert.equal(mac.feed(), undefined);
  assert.equal(mac.sent('/api/sessions/keep').length, 2, 'a goodbye');
  fleet.askAll();
  assert.ok(mac.feed());
});

test('a broken stream is replaced by questions until the host answers again', async () => {
  await watch({ mac: [session('%1')], mini: [session('%1')] }, true);
  const mini = FakeHost.of('https://mini.example')!,
    failed = (): boolean => fleet.notice(fleet.byName('mini')!) !== '';
  mini.online = false;
  // Nothing tells of a host that went to sleep, except that it does not answer.
  await wait(30_000);
  assert.equal(mini.feed(), undefined);
  await wait(16_000);
  assert.ok(failed());
  mini.online = true;
  await wait(20_000);
  assert.ok(!failed());
  await wait(10_000);
  assert.ok(mini.feed(), 'its stream is back');
  assert.ok(mac.feed(), 'the other host was never disturbed');
  assert.equal(asked(), 0);
});

test('a daemon that has no stream of sessions is asked, and only now and then for a stream', async () => {
  await watch({ mac: [session('%1', { state: 'working' })] });
  await wait(15_000);
  assert.equal(asked(), 4);
  mac.feeds = true;
  await wait(40_000);
  assert.equal(mac.feed(), undefined);
  await wait(10_000);
  assert.ok(mac.feed());
});

test('a pane is seen once it is opened, unless its host then says otherwise', async () => {
  await watch({ mac: [session('%1', { unseen: true })] }, true);
  mac.answers['/api/seen'] = () => new Refusal(500, 'disk full');
  select('%1');
  assert.equal(unseen(), false, 'before the host has confirmed it');
  await pass(5);
  assert.equal(unseen(), true);
});

test('an answer that the stream has overtaken does not bring the old state back', async () => {
  await watch({ mac: [session('%1', { unseen: true }), session('%2')] }, true);
  mac.answers['/api/sessions'] = async () => {
    const { sessions } = mac;
    await new Promise((resolve) => setTimeout(resolve, 60));
    return { sessions };
  };
  mac.answers['/api/seen'] = () => new Refusal(503, 'busy');
  select('%1');
  await pass(10);
  assert.equal(asked(), 1);
  mac.update([session('%1'), session('%2', { state: 'needs_you', unseen: true })]);
  await pass(200);
  assert.equal(unseen('%2'), true);
});

test('a page that nobody looks at says so', async () => {
  await watch({ mac: [session('%1')] }, true);
  page.focused = looked.focused = false;
  fleet.lookedAway();
  await pass(5);
  assert.equal(mac.sent('/api/sessions/keep').length, 1);
});

test('a dashboard left in front stops standing for its reader until they are back', async () => {
  await watch({ mac: [session('%1', { state: 'working' })] }, true);
  select('%1');
  let said = '';
  mac.answers['/api/sessions/keep'] = (_, query) => {
    said = query.toString();
    return { ok: true };
  };
  await wait(60_000);
  assert.match(said, /active=1&idle=60\d\d\d$/);
  await wait(60_000);
  assert.match(said, /active=0/, 'nobody did anything for two minutes');
  const before = mac.sent('/api/seen').length;
  mac.update([session('%1', { unseen: true })]);
  assert.equal(mac.sent('/api/seen').length, before, 'the end of the turn was seen by nobody');
  move();
  await pass(5);
  assert.equal(mac.sent('/api/seen').length, before + 1);
  assert.match(said, /active=1&idle=0$/);
});

test('what ended while the window was in the background is read on the return to it', async () => {
  await watch({ mac: [session('%1')] }, true);
  select('%1');
  page.focused = looked.focused = false;
  fleet.lookedAway();
  mac.update([session('%1', { unseen: true })]);
  assert.equal(unseen(), true);
  await wait(200_000);
  page.focused = looked.focused = true;
  fleet.presence.note();
  fleet.askAll();
  assert.equal(unseen(), false);
});

test('who reads a file on a page of its own is not taken to look at the terminals', async () => {
  page.apart = true;
  await watch({ mac: [session('%1')] }, true);
  assert.match(mac.feed()!.url, /active=0/);
  move();
  await wait(30_000);
  assert.equal(
    mac.asked.some(({ path }) => path === '/api/seen'),
    false,
  );
});

test('a moved pane is told to its host once, and a refusal is shown for a while', async () => {
  await watch({ mac: [session('%1'), session('%2')] });
  const host = fleet.byName('mac')!,
    swap = { source: '%1', target: '%2', mode: 'swap' as const };
  const [first, second] = await Promise.all([fleet.move(host, swap), fleet.move(host, swap)]);
  assert.deepEqual([first, second, mac.sent('/api/pane-move')], [true, false, [swap]]);
  mac.answers['/api/pane-move'] = () => new Refusal(409, 'another window');
  assert.equal(await fleet.move(host, swap), false);
  assert.equal(fleet.moveError, 'another window');
  await wait(6000);
  assert.equal(fleet.moveError, '');
});
