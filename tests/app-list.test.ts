import assert from 'node:assert/strict';
import { afterEach, mock, test } from 'node:test';
import { Refusal, session } from './page/host';
import { Page, pause, until } from './page/page';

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

test('free space that can no longer be read is not shown as current', async () => {
  page = new Page({ hosts: HOSTS });
  const { mini } = page.hosts;
  const disk = { available: 5e9, total: 100e9 };
  mini!.answers['/api/metrics'] = () => ({ capacity: 4, mem_total: 8, samples: [], disk });
  const free = (): string[] => [...document.querySelectorAll('.disk .value')].map((e) => e.textContent ?? '');
  window.dispatchEvent(new Event('focus'));
  await until('the reading', () => free().includes('5 GB'));
  mini!.answers['/api/metrics'] = () => new Refusal(503, 'busy');
  window.dispatchEvent(new Event('focus'));
  await until('no reading', () => free().every((text) => text === '—'));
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
