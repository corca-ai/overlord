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
