// Where the page is, and that its address, Back and Forward agree with it.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import { entries } from './page/plain';
import { pass, useClock } from './page/clock';
import { FakeHost, Refusal, session, type FakeSession } from './page/host';

const { Pages } = await import('../web/src/pages.svelte.ts');
const { Fleet } = await import('../web/src/fleet.svelte.ts');
const { Deck } = await import('../web/src/deck.svelte.ts');
const { treeOrder } = await import('../web/src/tree-order');
const { wentBack } = await import('../web/src/route');

useClock();
let pages: InstanceType<typeof Pages>;
let fleet: InstanceType<typeof Fleet>;
let deck: InstanceType<typeof Deck>;
let mac: FakeHost;
let wide = false;
let turns = false;
let log: string[] = [];
window.addEventListener('popstate', () => {
  pages.traveled();
});

beforeEach(() => {
  wide = turns = false;
  log = [];
  localStorage.clear();
});
afterEach(() => {
  pages.stop();
  fleet.stop();
  FakeHost.all.clear();
});

const TWO = { mac: [session('%1'), session('%2'), session('%3')], mini: [session('%1')] };

async function start(url = '/', sessions: Record<string, FakeSession[]> = TWO): Promise<void> {
  entries.start(url);
  // The page begins here, not where the last one ended.
  wentBack();
  const hosts = Object.entries(sessions).map(([name, list], i) => new FakeHost(name, i ? `https://${name}` : '', list));
  mac = hosts[0]!;
  const none = (): null => null;
  fleet = new Fleet({
    selected: () => pages?.selected ?? none(),
    listVisible: () => true,
    statsVisible: () => false,
    focused: () => true,
    counting: () => false,
    touch: true,
    apart: () => false,
  });
  const rows = (): { h: { name: string; url: string }; s: never; live: boolean }[] =>
    fleet.hosts.flatMap((h) => (fleet.sessions[h.name]?.sessions ?? []).map((s) => ({ h, s: s as never, live: true })));
  const navigation = (): ReturnType<typeof rows> => treeOrder(rows(), fleet.hosts, 'machine') as never;
  const index = (): number =>
    navigation().findIndex(
      ({ h, s }) => h.name === pages.selected?.host.name && (s as FakeSession).pane === pages.selected.pane,
    );
  deck = new Deck(fleet, { selected: () => pages.selected, navigation, index });
  pages = new Pages({
    fleet,
    deck,
    navigation,
    index,
    wide: () => wide,
    turns: () => turns,
    left: (from, switching) => {
      if (from) log.push(`${from.pane} ${switching ? 'switched' : 'left'}`);
    },
    listed: () => log.push('list'),
    dialogClosed: () => log.push('dialog closed'),
  });
  fleet.add(hosts.map(({ name, url }) => ({ name, url })));
  fleet.askAll();
  await pass(10);
  pages.follow(true);
}
const open = (pane: string, host = 'mac'): void => {
  pages.open(fleet.byName(host)!, pane);
};
/** The terminal in front and the address, which name the same one. */
const at = (): string => {
  const { selected } = pages;
  const id = selected ? `/t/${selected.host.name}/${selected.pane.slice(1)}` : '/';
  assert.equal(entries.url.split('?')[0], id, 'the address and the page agree');
  return entries.url;
};
const NOTES = { path: '/repo/notes.md', line: 0, preview: false };

test('a terminal is opened, read, and left again by Back', async () => {
  await start('/', { mac: [session('%1', { unseen: true }), session('%2')] });
  open('%1');
  assert.equal(at(), '/t/mac/1');
  assert.equal(fleet.sessions['mac']!.sessions[0]!.unseen, false);
  open('%2');
  history.back();
  assert.equal(at(), '/t/mac/1');
  history.back();
  assert.equal(at(), '/');
  assert.deepEqual(log, ['%1 switched', '%2 switched', '%1 left', 'list']);
});

test('a phone opened on a terminal goes back to the list, a desk to where it was before', async () => {
  await start('/t/mac/1');
  assert.deepEqual([at(), entries.length], ['/t/mac/1', 2]);
  history.back();
  assert.equal(at(), '/');
  wide = true;
  await start('/t/mac/1');
  assert.deepEqual([at(), entries.length], ['/t/mac/1', 1]);
});

test('an address that names no host leads to the list', async () => {
  await start('/t/gone/1');
  assert.equal(pages.selected, null);
});

test('Home shows the list at once past the terminals before, and opens none that was not asked for', async () => {
  await start();
  open('%1');
  open('%2');
  pages.back();
  assert.equal(at(), '/');
  open('%2');
  await pass(1100);
  assert.equal(at(), '/t/mac/2', 'a terminal opened soon after stays open');
});

test('Home shows the list also where the browser takes its time to go back', async () => {
  await start();
  open('%1');
  open('%2');
  entries.steps = [];
  pages.back();
  await pass(150);
  for (const step of entries.steps) step();
  assert.equal(at(), '/');
  open('%1');
  pages.back();
  await pass(1000);
  assert.equal(at(), '/', 'or does not go at all');
});

test('Back closes the settings, and leaves the terminal behind them', async () => {
  await start();
  open('%1');
  open('%2');
  pages.settings = true;
  history.back();
  assert.deepEqual([pages.dialogOpen, at()], [false, '/t/mac/2']);
});

test('Forward goes on from under the settings, and the address and the page agree', async () => {
  await start();
  for (const pane of ['%1', '%2', '%3']) open(pane);
  history.back();
  pages.settings = true;
  history.forward();
  assert.deepEqual([pages.dialogOpen, at()], [false, '/t/mac/3']);
});

test('a file stays open beside its terminal while others are in front', async () => {
  await start();
  open('%1');
  pages.showFile(pages.selected!, NOTES);
  assert.equal(at(), '/t/mac/1?file=%2Frepo%2Fnotes.md');
  open('%2');
  assert.deepEqual([at(), pages.file], ['/t/mac/2', null]);
  pages.turn(-1);
  assert.equal(at(), '/t/mac/1?file=%2Frepo%2Fnotes.md');
  pages.showFile({ host: fleet.byName('mac')!, pane: '%2' }, null);
  assert.ok(pages.file, 'one behind has no say');
  pages.showDrawer(pages.selected!, { tab: 'files', dir: '', diff: '' });
  open('%2');
  open('%1');
  assert.deepEqual([at(), pages.file, pages.drawer], ['/t/mac/1', null, null]);
});

test('a file opened from a folder returns to it when it is closed', async () => {
  await start('/t/mac/1?drawer=files&dir=src');
  const dir = (): string | undefined => pages.drawer?.dir;
  assert.equal(dir(), 'src');
  pages.showFile(pages.selected!, NOTES);
  assert.equal(dir(), undefined);
  pages.showFile(pages.selected!, { ...NOTES, line: 3 }, true);
  pages.showFile(pages.selected!, null);
  assert.equal(at(), '/t/mac/1?drawer=files&dir=src');
  assert.equal(dir(), 'src');
});

test('a swipe goes the way of the finger, round the end of the list', async () => {
  await start('/', { mac: TWO.mac });
  open('%1');
  deck.drag(pages.selected!, 200, 390, true);
  assert.deepEqual(
    deck.pages.map((p) => p.pane),
    ['%1', '%3'],
  );
  pages.turn(-1);
  assert.equal(at(), '/t/mac/3');
  pages.turn(1);
  assert.equal(at(), '/t/mac/1');
});

test('a terminal chosen from the list turns to the front, and faces it in the end', async () => {
  await start();
  turns = true;
  open('%1');
  deck.node = { clientWidth: 400 } as HTMLDivElement;
  open('%2');
  const [target, from] = [pages.selected!, { ...pages.selected!, pane: '%1' }];
  await pass(120);
  const offset = deck.rotationOffset(from)!;
  assert.ok(offset < 0 && offset > -400, String(offset));
  assert.equal(deck.rotationOffset(target), offset + 400);
  deck.arrived(target);
  await pass(200);
  assert.deepEqual(
    [deck.rotationOffset(target), deck.parked(from), deck.slideDragging(target)],
    [undefined, true, false],
  );
  open('%3');
  deck.node = { clientWidth: 300 } as HTMLDivElement;
  deck.resized();
  assert.equal(deck.rotationOffset(pages.selected!), undefined, 'a turn made for another size ends');
});

const NEW = { request_id: 'r', kind: 'pane' as const, target: '%1', cwd: '/repo' };

test('a new pane is opened, and one that failed leaves everything as it was', async () => {
  await start();
  open('%1');
  assert.equal(pages.askToCreate(undefined, 'pane', null), false);
  pages.askToCreate(fleet.byName('mac'), 'pane', null);
  mac.answers['/api/terminal-create'] = () => new Refusal(400, 'no such directory');
  const refused = pages.create(NEW);
  assert.equal(pages.selected, null, 'the terminal gives its size back first');
  await assert.rejects(refused, /no such directory/);
  assert.equal(at(), '/t/mac/1');
  assert.ok(pages.dialogOpen);
  mac.answers['/api/terminal-create'] = () => ({ pane: '%3' });
  await pages.create(NEW);
  assert.deepEqual([at(), pages.dialogOpen], ['/t/mac/3', false]);
});

test('a pane that is ready after somebody went elsewhere does not call them back', async () => {
  await start();
  let ready = (): void => {};
  const made = new Promise<void>((resolve) => (ready = resolve));
  mac.answers['/api/terminal-create'] = async () => {
    await made;
    return { pane: '%2' };
  };
  pages.askToCreate(fleet.byName('mac'), 'pane', null);
  const creating = pages.create(NEW);
  pages.closeDialog();
  open('%1', 'mini');
  ready();
  await creating;
  assert.equal(at(), '/t/mini/1');
});

test('a notification leads to its terminal, but not away from a file on a page of its own', async () => {
  await start();
  pages.settings = true;
  assert.equal(pages.openPath('/t/mac/2'), true);
  assert.deepEqual([at(), pages.dialogOpen], ['/t/mac/2', false]);
  assert.equal(pages.openPath('/t/gone/2'), false);
  await start('/f/mac?file=%2Frepo%2Fnotes.md');
  assert.equal(pages.openPath('/t/mac/2'), false);
});

test('a file on a page of its own leads to others, and to the list when it is closed', async () => {
  await start('/f/mac?file=%2Frepo%2Fnotes.md');
  assert.deepEqual([pages.alone?.file, pages.selected], [NOTES, null]);
  pages.turnPage({ ...NOTES, preview: true }, true);
  assert.deepEqual([entries.url, entries.length], ['/f/mac?file=%2Frepo%2Fnotes.md&preview=1', 1]);
  pages.turnPage({ ...NOTES, path: '/repo/b.md' });
  assert.equal(pages.alone?.file.path, '/repo/b.md');
  history.back();
  assert.equal(pages.alone?.file.path, '/repo/notes.md');
  pages.closePage();
  assert.deepEqual([pages.alone, at()], [null, '/']);
});
