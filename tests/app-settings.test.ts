// Settings that several devices and hosts share, and what is done while a host still answers.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { Refusal, session } from './page/host';
import { Page, pause, until } from './page/page';

let page: Page;
afterEach(() => page.close());

const HOSTS = { mac: [session('%1'), session('%2')], mini: [session('%1')] };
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
