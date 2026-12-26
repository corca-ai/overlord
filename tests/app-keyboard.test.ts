// Overlord's own keyboard and the one of the desk, up to what the host receives.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/browser';
import { session, type FakeHost } from './page/host';
import { Page, pause, until, type PageOptions } from './page/page';

const { createView } = await import('../web/src/terminal');
const SPACE = 'Space · swipe up for menu';
let page: Page;
let mac: FakeHost;
afterEach(() => page.close());

async function open(more: Partial<PageOptions> = {}): Promise<void> {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, path: '/t/mac/1', feeds: true, ...more });
  mac = page.hosts['mac']!;
  await until('the screen', () => page.screen().includes('screen of %1') && page.find('#screen.remote'));
}

function finger(id: number, type: 'pointerdown' | 'pointerup', label: string): void {
  const at = { bubbles: true, cancelable: true, pointerId: id, pointerType: 'touch' };
  page.key(label)!.dispatchEvent(new PointerEvent(type, at));
}

test('a key pressed with the finger still on the last letter comes after it', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  for (const [letter, next] of [
    ['a', SPACE],
    ['b', 'Enter'],
  ] as const) {
    finger(1, 'pointerdown', letter);
    finger(2, 'pointerdown', next);
    finger(2, 'pointerup', next);
    finger(1, 'pointerup', letter);
  }
  await until('the Enter', () => mac.typed('%1').includes('Enter'));
  assert.match(mac.typed('%1'), /^a b<Enter>/);
});

test('a held key stops with the finger, however slow the connection', async () => {
  await open();
  await until('the keyboard', () => page.key('Backspace'));
  const { fetch } = globalThis;
  globalThis.fetch = async (input, init) => {
    if (input instanceof Request ? input.url.includes('/api/keys') : String(input).includes('/api/keys'))
      await pause(150);
    return fetch(input, init);
  };
  try {
    finger(1, 'pointerdown', 'Backspace');
    await pause(1200);
    finger(1, 'pointerup', 'Backspace');
    const sent = mac.sent('/api/keys').length;
    await pause(800);
    assert.ok(sent > 1 && mac.sent('/api/keys').length <= sent + 1, `${sent}, then ${mac.sent('/api/keys').length}`);
  } finally {
    globalThis.fetch = fetch;
  }
});

test('a setting typed on the page’s own keyboard is kept when its field is left', async () => {
  await open();
  await page.click('Settings');
  const field = (await until('the field', () => page.find('.voice-keywords'))) as HTMLTextAreaElement;
  field.focus();
  field.value = 'tmux, codex';
  // Its keys change the field by script, after which a browser tells no `change`.
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new FocusEvent('blur'));
  await until('the setting', () => localStorage.getItem('overlord:settings')?.includes('tmux, codex'));
  assert.equal(field.value, 'tmux, codex');
  // The syllable it was composing comes after the field is left.
  field.value = 'tmux, 한';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  field.dispatchEvent(new Event('change', { bubbles: true }));
  await until('all of it', () => localStorage.getItem('overlord:settings')?.includes('tmux, 한'));
  page.press('Escape');
});

test('at a desk Option+Enter is a new line, and Ctrl takes the letter of the layout', async () => {
  await open({ desktop: true });
  const input = page.terminal()!.querySelector<HTMLTextAreaElement>('#terminal-input')!;
  input.focus();
  page.press('Enter', input, { altKey: true });
  page.press('c', input, { ctrlKey: true, code: 'KeyI' });
  page.press('ㅊ', input, { ctrlKey: true, code: 'KeyC' });
  await until('all of it', () => mac.typed('%1').split('<').length >= 3);
  assert.equal(mac.typed('%1'), '\x1b\r<C-c><C-c>');
});

test('the way back to the list reads no terminal on it', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, feeds: true });
  mac = page.hosts['mac']!;
  await page.click('mac|%1');
  await until('the first', () => location.pathname === '/t/mac/1');
  await page.click('mac|%2');
  await until('the second', () => location.pathname === '/t/mac/2');
  mac.update([session('%1', { unseen: true }), session('%2')]);
  await until('the mark', () => page.row('mac|%1')!.classList.contains('ind-unseen'));
  await page.click('Home');
  await until('the list', () => location.pathname === '/');
  await pause(150);
  assert.ok(page.row('mac|%1')!.classList.contains('ind-unseen'));
});

test('emoji take the cells that tmux gives them', async () => {
  await open({ desktop: true });
  const [box, root, canvas] = [
    document.createElement('div'),
    document.createElement('div'),
    document.createElement('canvas'),
  ];
  box.append(root);
  root.append(canvas);
  document.body.append(box);
  const view = createView(box, root, canvas);
  const samples = ['⚠️', '👩‍💻', '🇰🇷', '👍🏽', '한', '😀'];
  view.render(
    {
      text: samples.map((s) => `${s}|`).join('\n'),
      width: 10,
      height: samples.length,
      mouse: false,
      mode: '',
      cursor: { x: 0, y: 0, visible: true },
    } as never,
    false,
    false,
  );
  const grid = view.grid()!;
  for (const [row, sample] of samples.entries())
    assert.equal(String.fromCodePoint(grid.cells[row * grid.cols + 2]!.codepoint), '|', sample);
  view.dispose();
});
