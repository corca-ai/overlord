import assert from 'node:assert/strict';
import { afterEach, mock, test } from 'node:test';
import { sight } from './page/browser';
import { Refusal, session } from './page/host';
import { Page, pause, until } from './page/page';
import { loadGrouping } from '../web/src/tree-order';

let page: Page;
afterEach(async () => {
  mock.timers.reset();
  await page.close();
});

const HOSTS = {
  mac: [session('%1'), session('%2', { state: 'working', activity: 'Run: cargo test' })],
  mini: [session('%1', { state: 'needs_you', unseen: true, message: 'May I?' })],
};

test('the list shows the panes of every host and what they are at', async () => {
  page = new Page({ hosts: HOSTS });
  await until('three rows', () => page.rows().length === 3);
  assert.deepEqual(page.rows(), ['mac|%1', 'mac|%2', 'mini|%1']);
  assert.match(page.row('mac|%2')!.textContent, /project2.*Run: cargo test/s);
  assert.ok(page.row('mac|%2')!.classList.contains('working'));
  assert.ok(page.row('mini|%1')!.classList.contains('ind-unseen'));
  await until('the count of unread panes', () => document.title === '(1) Overlord');
});

test('a host that cannot be reached keeps its panes, marked as old', async () => {
  page = new Page({ hosts: HOSTS });
  await until('all hosts', () => page.rows().length === 3);
  page.hosts['mini']!.online = false;
  for (let failure = 0; failure < 3; failure++) {
    // Coming back to the page asks every host again.
    window.dispatchEvent(new Event('focus'));
    await pause(20);
  }
  await until('the pane marked', () => page.row('mini|%1')!.classList.contains('stale'));
  assert.ok(page.row('mac|%1')!.classList.contains('idle'));
  assert.equal(document.title, 'Overlord');
});

test('what changes on a host appears by itself, and a hidden page asks nothing', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  page = new Page({ hosts: { mac: [session('%1', { state: 'working' })] } });
  const mac = page.hosts['mac']!;
  await until('the row', () => page.row('mac|%1')?.classList.contains('working'));
  mac.sessions = [session('%1'), session('%5')];
  await pause(20);
  assert.equal(page.rows().length, 1);
  mock.timers.tick(5000);
  await until('the new pane', () => page.rows().length === 2);
  assert.ok(page.row('mac|%1')!.classList.contains('idle'));
  page.hide(true);
  await pause(20);
  const before = mac.asked.length;
  mock.timers.tick(600_000);
  await pause(20);
  assert.equal(mac.asked.length, before);
  page.hide(false);
  await until('a question', () => mac.asked.length > before);
});

test('a new pane is created beside the chosen one and opened', async () => {
  page = new Page({ hosts: HOSTS });
  const row = await until('the row', () => page.row('mac|%2'));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await until('the actions', () => page.find('.create-terminal') === null && page.named('New pane'));
  const mac = page.hosts['mac']!;
  mac.answers['/api/terminal-create'] = () => new Refusal(400, 'no such directory');
  const actions = row.closest('.tree-row-slot')!.querySelectorAll('button');
  [...actions].find((b) => b.textContent === 'New pane')!.click();
  const dialog = await until('the dialog', () => page.find('dialog.create-terminal'));
  const submit = (): void => dialog.querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
  submit();
  await until('the reason', () => dialog.textContent.includes('no such directory'));
  mac.answers['/api/terminal-create'] = () => {
    mac.sessions = [...mac.sessions, session('%9')];
    return { pane: '%9' };
  };
  submit();
  await until('the new terminal', () => location.pathname === '/t/mac/9');
  const [first, again] = mac.sent('/api/terminal-create');
  assert.deepEqual([first!['kind'], first!['target'], first!['cwd']], ['pane', '%2', '/repo/project2']);
  // A retry of the same request must not create a second pane.
  assert.equal(first!['request_id'], again!['request_id']);
  assert.equal(page.find('dialog.create-terminal'), null);
});

test('settings reach every host', async () => {
  page = new Page({ hosts: HOSTS });
  await until('all hosts', () => page.rows().length === 3);
  await page.click('Settings');
  const larger = await until('the font size', () => page.find('.settings-backdrop button[aria-label*="ncrease"]'));
  larger.click();
  await until('both hosts told', () =>
    Object.values(page.hosts).every((host) => host.sent('/api/settings').some((body) => 'updated_at' in body)),
  );
  page.press('Escape');
  await until('the dialog closed', () => !page.find('.settings-backdrop'));
});

test('a phone opened on a terminal goes back to the list', async () => {
  page = new Page({ hosts: HOSTS, path: '/t/mac/1' });
  await until('the terminal', () => page.terminal());
  assert.equal(page.list(), 'rail');
  history.back();
  await until('the list', () => location.pathname === '/' && page.list() === 'full');
});

test('a pane is read once it is opened, before its host has confirmed it', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2', { unseen: true })] }, desktop: true });
  const mac = page.hosts['mac']!;
  await until('the unread pane', () => page.row('mac|%2')?.classList.contains('ind-unseen'));
  mac.answers['/api/seen'] = () => new Refusal(500, 'busy');
  await page.click('mac|%2');
  assert.ok(!page.row('mac|%2')!.classList.contains('ind-unseen'));
  assert.equal(document.title, 'Overlord');
});

test('a host that keeps failing is asked less often', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  page = new Page({ hosts: { mac: [session('%1', { state: 'working' })] } });
  const mac = page.hosts['mac']!;
  await until('the row', () => page.row('mac|%1'));
  const asked = (): number => mac.sent('/api/sessions').length;
  mac.answers['/api/sessions'] = () => new Refusal(500, 'broken');
  for (let failure = 0; failure < 5; failure++) {
    const n = asked();
    window.dispatchEvent(new Event('focus'));
    await until('the question', () => asked() > n);
    await pause(20);
  }
  const before = asked();
  mock.timers.tick(15_000);
  await pause(100);
  assert.equal(asked(), before);
  mock.timers.tick(30_000);
  await until('another try', () => asked() > before);
});

test('the quotas of every account are shown and shared', async () => {
  page = new Page({ hosts: { mac: [session('%1')] } });
  const mac = page.hosts['mac']!;
  const window = { label: '7d', remaining: 42, resets_at: Date.now() / 1000 + 86_400 };
  const account = { id: 'a1', provider: 'claude', updated_at: Date.now(), windows: [window] };
  mac.answers['/api/quotas'] = () => ({ updated_at: Date.now(), accounts: [account] });
  mac.answers['/api/quota-cache'] = () => ({ ok: true });
  await until('the rest of the week', () => page.find('.quotas [aria-label="42% remaining"]'));
  await until('the shared copy', () => mac.sent('/api/quota-cache').length === 1);
});

test("a phone's own keyboard stays away: Overlord's types into a field", async () => {
  page = new Page({ hosts: HOSTS });
  const row = await until('the row', () => page.row('mac|%2'));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await until('the actions', () => page.named('New pane'));
  [...row.closest('.tree-row-slot')!.querySelectorAll('button')].find((b) => b.textContent === 'New pane')!.click();
  const field = await until('the field', () => page.named('Directory') as HTMLInputElement | null);
  field.focus();
  field.setSelectionRange(field.value.length, field.value.length);
  await page.tap('a', 'b', 'Backspace');
  await until('the text', () => field.value === '/repo/project2a');
  assert.equal(field.getAttribute('inputmode'), 'none');
});

test('a host that sends its sessions is not asked for them', async () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  page = new Page({ hosts: { mac: [session('%1', { state: 'working' })] }, feeds: true });
  const mac = page.hosts['mac']!;
  await until('the row', () => page.row('mac|%1')?.classList.contains('working'));
  assert.match(mac.feed()!.url, /viewer=[0-9a-f]{32}&every=5000&active=1&idle=\d+$/);
  mac.update([session('%1'), session('%5')]);
  await until('the new pane', () => page.rows().length === 2);
  mock.timers.tick(29_000);
  await pause(20);
  assert.equal(mac.sent('/api/sessions').length + mac.sent('/api/sessions/keep').length, 0);
  mock.timers.tick(1000);
  await until('a sign of life', () => mac.sent('/api/sessions/keep').length === 1);
  page.hide(true);
  assert.equal(mac.feed(), undefined);
  await until('a goodbye', () => mac.sent('/api/sessions/keep').length === 2);
  page.hide(false);
  await until('a new stream', () => mac.feed());
});

test('a broken stream is replaced by questions until the host answers again', async () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: Date.now() });
  page = new Page({ hosts: HOSTS, feeds: true });
  await until('all hosts', () => page.rows().length === 3);
  const mini = page.hosts['mini']!;
  mini.online = false;
  // Nothing tells of a host that went to sleep, except that it does not answer.
  mock.timers.tick(30_000);
  await until('the stream given up', () => !mini.feed());
  for (const wait of [5000, 10_000]) {
    await pause(20);
    mock.timers.tick(wait);
  }
  await until('the pane marked', () => page.row('mini|%1')!.classList.contains('stale'));
  mini.online = true;
  await pause(20);
  mock.timers.tick(20_000);
  await until('the pane back', () => !page.row('mini|%1')!.classList.contains('stale'));
  await pause(20);
  mock.timers.tick(5000);
  await until('its stream back', () => mini.feed());
  assert.ok(page.hosts['mac']!.feed(), 'the other host was never disturbed');
  assert.equal(page.hosts['mac']!.sent('/api/sessions').length, 0);
});

test('a daemon that has no stream of sessions is asked, and only now and then for a stream', async () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: Date.now() });
  page = new Page({ hosts: { mac: [session('%1', { state: 'working' })] } });
  const mac = page.hosts['mac']!;
  await until('the row', () => page.row('mac|%1'));
  for (let asked = 1; asked < 4; asked++) {
    await until('a question', () => mac.sent('/api/sessions').length === asked);
    await pause(10);
    mock.timers.tick(5000);
  }
  assert.equal(mac.feed(), undefined);
  mac.feeds = true;
  await pause(10);
  mock.timers.tick(50_000);
  await until('a stream', () => mac.feed());
});

test('a pane that could not be marked as read is shown unread again', async () => {
  page = new Page({ hosts: { mac: [session('%1', { unseen: true })] }, feeds: true, desktop: true });
  const mac = page.hosts['mac']!;
  await until('an unread row', () => page.row('mac|%1')?.classList.contains('ind-unseen'));
  mac.answers['/api/seen'] = () => new Refusal(500, 'disk full');
  await page.click('mac|%1');
  await until('the host was told', () => mac.sent('/api/seen').length > 0);
  await until('its own view again', () => page.row('mac|%1')!.classList.contains('ind-unseen'));
});

test('a page that nobody looks at says so', async () => {
  page = new Page({ hosts: HOSTS, feeds: true, desktop: true });
  const mac = page.hosts['mac']!;
  await until('all hosts', () => page.rows().length === 3);
  window.dispatchEvent(new Event('blur'));
  await until('told', () => mac.sent('/api/sessions/keep').length === 1);
});

test('the ring of a working agent rests while it is scrolled out of sight', async () => {
  page = new Page({ hosts: HOSTS });
  const ring = await until('a ring', () => page.find('.agent-chip.working'));
  assert.ok(!ring.classList.contains('away'));
  sight(ring, false);
  await until('it rests', () => ring.classList.contains('away'));
  sight(ring, true);
  await until('it turns', () => !ring.classList.contains('away'));
});

test('a dashboard left in front stops standing for its reader until they are back', async () => {
  mock.timers.enable({ apis: ['setTimeout', 'Date'], now: Date.now() });
  page = new Page({
    hosts: { mac: [session('%1', { state: 'working' })] },
    feeds: true,
    desktop: true,
    path: '/t/mac/1',
  });
  const mac = page.hosts['mac']!;
  let said = '';
  mac.answers['/api/sessions/keep'] = (_, query) => {
    said = query.toString();
    return { ok: true };
  };
  const minutes = async (n: number): Promise<void> => {
    for (let i = 0; i < n * 2; i++) {
      mock.timers.tick(30_000);
      await pause(10);
    }
  };
  await until('the row', () => page.row('mac|%1')?.classList.contains('working'));
  await minutes(1);
  assert.match(said, /active=1&idle=60000$/);
  await minutes(1);
  assert.match(said, /active=0/, 'nobody did anything for two minutes');
  mac.update([session('%1', { unseen: true })]);
  await pause(20);
  assert.equal(mac.sent('/api/seen').length, 0, 'the end of the turn was seen by nobody');
  window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true }));
  await until('it is seen', () => mac.sent('/api/seen').length === 1);
  await until('the reader is back', () => said.endsWith('active=1&idle=0'));
});

test('a new pane is not put beside another terminal when the chosen one closes', async () => {
  page = new Page({ hosts: HOSTS, feeds: true });
  const mac = page.hosts['mac']!;
  const row = await until('the row', () => page.row('mac|%2'));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await until('the actions', () => page.named('New pane'));
  const actions = row.closest('.tree-row-slot')!.querySelectorAll('button');
  [...actions].find((b) => b.textContent === 'New pane')!.click();
  const dialog = await until('the dialog', () => page.find('dialog.create-terminal'));
  const button = dialog.querySelector<HTMLButtonElement>('button[type="submit"]')!;
  assert.equal(button.disabled, false);
  mac.update(mac.sessions.filter((s) => s.pane !== '%2'));
  await until('it is gone', () => !page.row('mac|%2'));
  await until('the refusal', () => button.disabled);
  dialog.querySelector('form')!.requestSubmit();
  assert.deepEqual(mac.sent('/api/terminal-create'), []);
});

test('an answer that the stream has overtaken does not bring the old state back', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, feeds: true, desktop: true });
  const mac = page.hosts['mac']!;
  await until('the rows', () => page.rows().length === 2);
  mac.answers['/api/sessions'] = async () => {
    const { sessions } = mac;
    await pause(60);
    return { sessions };
  };
  mac.answers['/api/seen'] = () => new Refusal(503, 'busy');
  mac.update([session('%1', { unseen: true }), session('%2')]);
  await until('unread', () => page.row('mac|%1')!.classList.contains('ind-unseen'));
  page.row('mac|%1')!.click();
  await until('the question', () => mac.sent('/api/sessions').length > 0);
  mac.update([session('%1', { unseen: false }), session('%2', { state: 'needs_you', unseen: true })]);
  await until('the news', () => page.row('mac|%2')!.classList.contains('needs_you'));
  await pause(200);
  await until('the page', () => true);
  assert.ok(page.row('mac|%2')!.classList.contains('needs_you'));
});

test('who reads a file on a page of its own is not taken to look at the terminals', async () => {
  page = new Page({ hosts: HOSTS, feeds: true, path: '/f/mac?file=%2Frepo%2FREADME.md', desktop: true });
  const mac = page.hosts['mac']!;
  let active: string | null = null;
  mac.answers['/api/sessions/keep'] = (_, query) => {
    active = query.get('active');
    return { ok: true };
  };
  await until('the sessions', () => mac.feed());
  assert.doesNotMatch(mac.feed()!.url, /active=1/);
  window.dispatchEvent(new PointerEvent('pointermove', { bubbles: true }));
  await pause(50);
  assert.notEqual(active, '1');
});

const TEAM = {
  mac: [
    session('%1', { name: 'engine', project: 'shop' }),
    session('%2'),
    session('%3', { name: 'twin', project: 'tools', name_duplicate: true }),
  ],
  mini: [session('%1', { name: 'research', project: 'shop', unseen: true })],
};
const headings = (): string[] => [...document.querySelectorAll('.tree-machine h2')].map((h) => h.textContent ?? '');

test('the tools under a wide list keep room for the home indicator only while no keyboard lies on it', async () => {
  page = new Page({ hosts: TEAM, tablet: true });
  await until('all rows', () => page.rows().length === 4);
  const above = (): boolean => page.find('.list-toolbar.pinned')!.classList.contains('above-keyboard');
  assert.equal(above(), false);
  await page.click('mac|%1');
  await until('the keyboard', () => page.key('q'));
  assert.equal(above(), true);
  history.back();
  await until('the keyboard gone', () => !page.key('q'));
  assert.equal(above(), false);
});

test('the list divided by project shows who works on it, on whichever machine', async () => {
  page = new Page({ hosts: TEAM });
  await until('all rows', () => page.rows().length === 4);
  assert.deepEqual(headings(), ['mac', 'mini']);
  await page.click('Group by project');
  assert.deepEqual(headings(), ['shop', 'tools', 'No project']);
  assert.deepEqual(page.rows(), ['mac|%1', 'mini|%1', 'mac|%3', 'mac|%2']);
  assert.match(page.row('mini|%1')!.textContent, /research@mini\s*project1/);
  assert.match(page.row('mac|%2')!.textContent, /project2\s*mac/, 'without a name it is called as before');
  assert.match(page.row('mac|%3')!.querySelector('.problem')!.getAttribute('title')!, /called twin too/);
  assert.equal(loadGrouping(), 'project', 'the next page opens like this');
  await page.click('Group by project');
  assert.deepEqual(headings(), ['shop', 'tools', 'No project'], 'it is chosen, not toggled');
  await page.click('Group by machine');
  assert.deepEqual(headings(), ['mac', 'mini']);
  assert.equal(loadGrouping(), 'machine');
});

test('the load of every machine stands above the projects, also of one that is gone', async () => {
  page = new Page({ hosts: TEAM, desktop: true });
  const sample = { seq: 1, at: Date.now(), cpu: 41.6, gpu: 0, mem: 50 };
  const disk = { available: 591e9, total: 1e12 };
  page.hosts['mac']!.answers['/api/metrics'] = () => ({ capacity: 720, mem_total: 32, disk, samples: [sample] });
  const lines = (): string[] =>
    [...document.querySelectorAll('.machines .line .label')].map((l) => l.textContent.trim());
  await until('all rows', () => page.rows().length === 4);
  assert.deepEqual(lines(), [], 'by machine, each says it at its own head');
  await page.click('Group by project');
  assert.deepEqual(lines(), ['mac', 'mini']);
  const mac = page.find('.machines .line:not(.headings)')!;
  await until('its load', () => mac.querySelector('.spark.cpu')?.getAttribute('aria-label')?.startsWith('CPU 42%'));
  assert.equal(mac.querySelector('.disk .value')!.textContent, '591 GB');
  assert.equal(mac.textContent.includes('CPU'), false, 'the heading names the columns once');
  page.hosts['mini']!.online = false;
  await until('mini marked as gone', () => {
    window.dispatchEvent(new Event('focus'));
    return page.find('.machines .offline .label')?.textContent.trim() === 'mini';
  });
});

test('two panes are swapped by the keyboard, but not where the list is divided by project', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, desktop: true });
  await until('the rows', () => page.rows().length === 2);
  const press = (id: string, shiftKey: boolean): void => {
    const row = page.row(id)!.querySelector('.tree-pane') ?? page.row(id)!;
    row.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, shiftKey, detail: 0 }));
  };
  const mac = page.hosts['mac']!;
  await page.click('Group by project');
  press('mac|%1', true);
  await until('it opened instead', () => page.row('mac|%1')!.classList.contains('sel'));
  await page.click('Group by machine');
  press('mac|%1', true);
  press('mac|%2', false);
  await until('the swap', () => mac.sent('/api/pane-move').length === 1);
  const { source, target, mode } = mac.sent('/api/pane-move')[0]!;
  assert.deepEqual([source, target, mode], ['%1', '%2', 'swap']);
});

test('dividing the list anew keeps the open terminal, and a swipe follows the order in sight', async () => {
  page = new Page({ hosts: TEAM });
  await until('all rows', () => page.rows().length === 4);
  await page.click('mac|%1');
  await until('the screen', () => page.screen().includes('screen of %1'));
  const terminal = page.terminal();
  await page.click('Group by project');
  assert.equal(page.terminal(), terminal);
  assert.ok(page.row('mac|%1')!.classList.contains('sel'));
  page.swipe(300, 100);
  await until('its neighbour in the project', () => page.row('mini|%1')!.classList.contains('sel'));
});

test('unread messages are counted, and stand out where the agent will not look by itself', async () => {
  page = new Page({
    hosts: {
      mac: [
        session('%1', { name: 'engine', unread: 2 }),
        session('%2', { unread: 1, waiting: true }),
        session('%3', { unread: 1, state: 'working' }),
        session('%4', { unread: 0 }),
      ],
    },
  });
  await until('all rows', () => page.rows().length === 4);
  const mail = (id: string): HTMLElement | null => page.row(id)!.querySelector<HTMLElement>('.mail');
  assert.deepEqual(
    ['mac|%1', 'mac|%2', 'mac|%3', 'mac|%4'].map((id) => mail(id)?.textContent),
    ['2 new', '1 new', '1 new', undefined],
  );
  assert.deepEqual(
    ['mac|%1', 'mac|%2', 'mac|%3'].map((id) => mail(id)!.classList.contains('stuck')),
    [true, false, false],
  );
  await page.click('mac|%1');
  await pause(50);
  assert.equal(mail('mac|%1')?.textContent, '2 new', 'that a person looks is not that the agent has read');
});
