// Settings that several devices and hosts share, and what is done while a host still answers.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { Refusal, session } from './page/host';
import { Page, pause, until } from './page/page';

let page: Page;
afterEach(() => page.close());

const HOSTS = { mac: [session('%1'), session('%2')], mini: [session('%1')] };
const WHOLE = {
  ui_scale: 1.2,
  term_font_size: 12,
  term_line_height: 1,
  editor_font_size: 12,
  editor_line_height: 1.5,
  desktop_ui_scale: 1,
  desktop_term_font_size: 12,
  desktop_term_line_height: 1,
  desktop_editor_font_size: 12,
  desktop_editor_line_height: 1.5,
  mobile_rail: false,
  voice_hosts: '',
  voice_language: '',
  voice_keywords: 'alpha',
  updated_at: 1000,
};
type Stored = Partial<typeof WHOLE>;

/** Hosts that keep their settings as the daemon does; `answered` holds back what they tell. */
function keep(stored: Record<string, Stored>, answered: () => Promise<void> = () => Promise.resolve()): void {
  for (const name of Object.keys(stored))
    page.hosts[name]!.answers['/api/settings'] = async (body) => {
      if (body['updated_at'] === undefined) {
        const told = stored[name];
        await answered();
        return told;
      }
      if (Number(body['updated_at']) >= stored[name]!.updated_at!) stored[name] = body;
      return stored[name];
    };
}
const larger = (): void => page.find('.settings-backdrop button[aria-label*="ncrease"]')!.click();

test('a host that knows fewer settings does not take them from the others', async () => {
  page = new Page({ hosts: HOSTS });
  const stored: Record<string, Stored> = { mac: { ui_scale: 1.2, updated_at: 1000 }, mini: { ...WHOLE } };
  keep(stored);
  await until('the settings', () => localStorage.getItem('overlord:settings')?.includes('alpha'));
  await page.click('Settings');
  await until('the dialog', () => page.find('.settings-backdrop'));
  larger();
  await until('the change', () => stored['mini']!.updated_at! > 1000);
  assert.deepEqual([stored['mini']!.voice_keywords, stored['mini']!.mobile_rail], ['alpha', false]);
});

test('a change made before a host has told of a newer one keeps both', async () => {
  page = new Page({ hosts: HOSTS });
  const stored: Record<string, Stored> = { mac: { ...WHOLE }, mini: { ...WHOLE } };
  let slow = false;
  keep(stored, () => (slow ? pause(100) : Promise.resolve()));
  await until('the settings', () => localStorage.getItem('overlord:settings')?.includes('alpha'));
  await pause(50);
  slow = true;
  for (const name of ['mac', 'mini'])
    stored[name] = { ...WHOLE, voice_keywords: 'from the phone', updated_at: Date.now() };
  await page.click('Settings');
  await until('the dialog', () => page.find('.settings-backdrop'));
  larger();
  await pause(300);
  for (const name of ['mac', 'mini']) {
    assert.equal(stored[name]!.voice_keywords, 'from the phone', name);
    assert.ok(stored[name]!.ui_scale! > 1.2, name);
  }
});

test('keywords being typed are kept when Escape closes the settings', async () => {
  page = new Page({ hosts: HOSTS, desktop: true });
  await until('the rows', () => page.rows().length === 3);
  await page.click('Settings');
  const field = (await until('the field', () => page.find('.voice-keywords'))) as HTMLTextAreaElement;
  field.focus();
  field.value = 'svelte, tmux';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  page.press('Escape', field);
  await until('it closed', () => !page.find('.settings-backdrop'));
  await until('the keywords', () => localStorage.getItem('overlord:settings')?.includes('svelte, tmux'));
});

test('an extension is switched by the click that left its field, and a refused choice is undone', async () => {
  page = new Page({ hosts: HOSTS, desktop: true });
  const mac = page.hosts['mac']!;
  const field = (type: string, value: unknown): object => ({ spec: { type, secret: false }, value, configured: true });
  const ext = { id: 'x', kind: 'agent', enabled: true, globs: [], missing_requires: [] };
  const extensions = [{ ...ext, config: { name: field('string', ''), loud: field('bool', false) } }];
  mac.answers['/api/capabilities'] = () => ({ api_version: 1, extensions });
  mac.answers['/api/ext/config'] = async () => {
    await pause(20);
    return new Refusal(500, 'disk full');
  };
  await page.click('Settings');
  await until('the fields', () => page.find('.ext-field input'));
  const [name, loud] = document.querySelectorAll<HTMLInputElement>('.ext-field input');
  name!.value = 'v';
  name!.dispatchEvent(new Event('change', { bubbles: true }));
  await pause(5);
  await until('the page', () => true);
  page.find('.ext-toggle')!.click();
  loud!.click();
  await until('all three', () => mac.sent('/api/ext/config').length === 3);
  assert.equal(mac.sent('/api/ext/config')[1]?.['enabled'], false);
  await until('the box as it was', () => !loud!.checked);
});

test('a pane that is ready after somebody went elsewhere does not call them back', async () => {
  page = new Page({ hosts: HOSTS });
  let ready = (): void => {};
  const created = new Promise<void>((resolve) => (ready = resolve));
  page.hosts['mac']!.answers['/api/terminal-create'] = async () => {
    await created;
    return { pane: '%2' };
  };
  const row = await until('the row', () => page.row('mac|%1'));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await page.click('New pane');
  const dialog = await until('the dialog', () => page.find('dialog.create-terminal'));
  dialog.querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
  await until('the request', () => page.hosts['mac']!.sent('/api/terminal-create').length);
  dialog.dispatchEvent(new Event('cancel', { cancelable: true }));
  window.dispatchEvent(new PopStateEvent('popstate'));
  await until('the dialog gone', () => !page.find('dialog.create-terminal'));
  await page.click('mini|%1');
  await until('the other terminal', () => location.pathname === '/t/mini/1');
  ready();
  await pause(100);
  await until('the page', () => true);
  assert.equal(location.pathname, '/t/mini/1');
});

test('what a slow host tells of an earlier change of this page undoes nothing', async () => {
  page = new Page({ hosts: HOSTS });
  const stored: Record<string, Stored> = { mac: { ...WHOLE }, mini: { ...WHOLE } };
  keep(stored);
  await until('the settings', () => localStorage.getItem('overlord:settings')?.includes('alpha'));
  await pause(50);
  const mini = page.hosts['mini']!,
    answer = mini.answers['/api/settings']!;
  let release = (): void => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  let told: Stored = {};
  mini.answers['/api/settings'] = async (body, query) => {
    if (body['updated_at'] !== undefined) return answer(body, query);
    await held;
    return told;
  };
  await page.click('Settings');
  await until('the dialog', () => page.find('.settings-backdrop'));
  larger();
  await until('the first change', () => stored['mini']!.ui_scale! > 1.2);
  told = { ...stored['mini'] };
  page.find('.settings-backdrop button[aria-label*="ecrease"]')!.click();
  await until('it undone', () => stored['mini']!.ui_scale === 1.2);
  release();
  await pause(100);
  assert.deepEqual([stored['mini']!.ui_scale, stored['mac']!.ui_scale], [1.2, 1.2]);
});

test('what is typed on while an extension is saved stays, and two clicks are two changes', async () => {
  page = new Page({ hosts: HOSTS, desktop: true });
  const mac = page.hosts['mac']!;
  const stored = { on: true, name: '' };
  const known = (): object => {
    const config = { name: { spec: { type: 'string', secret: false }, value: stored.name, configured: true } };
    return {
      api_version: 1,
      extensions: [{ id: 'x', kind: 'agent', enabled: stored.on, globs: [], missing_requires: [], config }],
    };
  };
  mac.answers['/api/capabilities'] = known;
  mac.answers['/api/ext/config'] = async (body) => {
    await pause(20);
    const { enabled, config } = body as { enabled?: boolean; config?: { name: string } };
    stored.on = enabled ?? stored.on;
    stored.name = config?.name ?? stored.name;
    return known();
  };
  await page.click('Settings');
  const name = (await until('the field', () => page.find('.ext-field input'))) as HTMLInputElement;
  name.value = 'ab';
  name.dispatchEvent(new Event('change', { bubbles: true }));
  name.value = 'abcd';
  name.dispatchEvent(new Event('input', { bubbles: true }));
  await until('it saved', () => stored.name === 'ab');
  await pause(50);
  await until('the page', () => true);
  assert.equal(name.value, 'abcd');
  page.find('.ext-toggle')!.click();
  page.find('.ext-toggle')!.click();
  await until('both', () => mac.sent('/api/ext/config').length === 3);
  await pause(50);
  assert.equal(stored.on, true);
});

test('two overlapping looks at the hosts do not undo what another device has chosen', async () => {
  page = new Page({ hosts: HOSTS });
  const stored: Record<string, Stored> = { mac: { ...WHOLE }, mini: { ...WHOLE } };
  const gates: Promise<void>[] = [];
  keep(stored, () => gates.shift() ?? Promise.resolve());
  await until('the settings', () => localStorage.getItem('overlord:settings')?.includes('alpha'));
  await pause(50);
  const lookAgain = (): void => {
    page.hide(true);
    page.hide(false);
  };
  // Another device changes the keywords, and changes them back before the first look is over.
  stored['mini'] = { ...WHOLE, voice_keywords: 'beta', updated_at: 2000 };
  let release = (): void => {};
  gates.push(Promise.resolve(), new Promise((resolve) => (release = resolve)));
  lookAgain();
  await pause(30);
  for (const name of ['mac', 'mini']) stored[name] = { ...WHOLE, ui_scale: 1.1, updated_at: 3000 };
  lookAgain();
  await until('the newest', () => localStorage.getItem('overlord:settings')?.includes('3000'));
  release();
  await pause(150);
  for (const name of ['mac', 'mini'])
    assert.deepEqual([stored[name]!.voice_keywords, stored[name]!.updated_at], ['alpha', 3000], name);
});

test('an emptied number is taken back, and why a field was refused stays in sight', async () => {
  page = new Page({ hosts: HOSTS, desktop: true });
  const mac = page.hosts['mac']!;
  const field = (type: string, value: unknown): object => ({ spec: { type, secret: false }, value, configured: true });
  const ext = { id: 'x', kind: 'agent', enabled: true, globs: [], missing_requires: [] };
  const extensions = [{ ...ext, config: { limit: field('number', 5), name: field('string', '') } }];
  mac.answers['/api/capabilities'] = () => ({ api_version: 1, extensions });
  mac.answers['/api/ext/config'] = (body) =>
    'name' in (body['config'] as object) ? new Refusal(500, 'disk full') : { api_version: 1, extensions };
  await page.click('Settings');
  await until('the fields', () => page.find('.ext-field input'));
  const [limit, name] = document.querySelectorAll<HTMLInputElement>('.ext-field input');
  const enter = (input: HTMLInputElement, value: string): void => {
    input.value = value;
    input.dispatchEvent(new Event('change', { bubbles: true }));
  };
  enter(name!, 'v');
  enter(limit!, '');
  await until('both', () => mac.sent('/api/ext/config').length === 2);
  assert.deepEqual(mac.sent('/api/ext/config')[1]?.['config'], { limit: null });
  await pause(30);
  await until('why', () => page.find('.ext-section')?.textContent.includes('disk full'));
});

test('a dialog takes the keyboard from the page behind it, and gives it back to what opened it', async () => {
  page = new Page({ hosts: HOSTS, desktop: true });
  await until('the rows', () => page.rows().length === 3);
  const opener = page.named('Settings')!;
  opener.focus();
  opener.click();
  await until('the dialog', () => page.find('.settings-backdrop'));
  assert.equal(page.find('#listpane')!.hasAttribute('inert'), true);
  page.press('Escape', page.find('.settings-dialog')!);
  await until('it closed', () => !page.find('.settings-backdrop'));
  assert.equal(page.find('#listpane')!.hasAttribute('inert'), false);
  await until('the button again', () => document.activeElement === opener);
});

test('on a phone, what is no number is refused and an emptied secret is kept', async () => {
  page = new Page({ hosts: HOSTS });
  const mac = page.hosts['mac']!;
  const field = (secret: boolean): object => ({ spec: { type: 'number', secret }, value: null, configured: true });
  const ext = { id: 'x', kind: 'agent', enabled: true, globs: [], missing_requires: [] };
  const known = { api_version: 1, extensions: [{ ...ext, config: { limit: field(false), pin: field(true) } }] };
  mac.answers['/api/capabilities'] = () => known;
  mac.answers['/api/ext/config'] = () => known;
  await until('the rows', () => page.rows().length === 3);
  await page.click('Settings');
  await until('the fields', () => page.find('.ext-field input'));
  const [limit, pin] = document.querySelectorAll<HTMLInputElement>('.ext-field input');
  const enter = async (input: HTMLInputElement, value: string): Promise<void> => {
    input.focus();
    await pause(20);
    input.value = value;
    input.dispatchEvent(new Event('change', { bubbles: true }));
    await pause(20);
  };
  await enter(limit!, '1,5');
  await until('why', () => page.find('.ext-section')?.textContent.includes('Not a number'));
  await enter(pin!, '');
  assert.deepEqual(mac.sent('/api/ext/config'), []);
});

test('Escape leaves what lies behind a dialog, and the row it came from has the keyboard after it', async () => {
  page = new Page({ hosts: HOSTS, desktop: true });
  const row = await until('the row', () => page.row('mac|%1'));
  (await until('the quota', () => page.find('.quota-row'))).click();
  await until('its details', () => page.find('.quota-detail'));
  row.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  const create = await until('the actions', () => page.find('.swipe-actions.visible button'));
  create.focus();
  create.click();
  const dialog = await until('the dialog', () => page.find('dialog.create-terminal'));
  page.press('Escape', dialog.querySelector('button')!);
  await until('the page', () => true);
  assert.equal(page.find('.quota-detail') === null, false);
  dialog.querySelector<HTMLElement>('button[type=button]')!.click();
  await until('it closed', () => !page.find('dialog.create-terminal'));
  await until('the row', () => document.activeElement === row);
});
