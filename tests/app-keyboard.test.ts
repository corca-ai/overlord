// Overlord's own keyboard and the one of the desk, up to what the host receives.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/browser';
import { Refusal, session, type FakeHost } from './page/host';
import { Page, pause, until, type PageOptions } from './page/page';

const { createView } = await import('../web/src/terminal');
const SPACE = 'Space · swipe up for menu';
const LANGUAGE = 'Switch language · hold or swipe up for Emoji / Math';
const SHIFT = 'Shift · swipe up for Escape / Tab / Shift+Tab';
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

/** Presses two keys whose times overlap: the first is let go before the second. */
const overlap = async (first: string, second: string): Promise<void> => {
  finger(1, 'pointerdown', first);
  finger(2, 'pointerdown', second);
  finger(1, 'pointerup', first);
  finger(2, 'pointerup', second);
  await until('the page', () => true);
};
async function korean(): Promise<void> {
  await until('the keyboard', () => page.key('a') || page.key('ㅎ'));
  if (page.key('a')) await page.tap(LANGUAGE);
  await until('the Korean keys', () => page.key('ㅎ'));
}

test('Space, Enter and Backspace come before a letter that is pressed while they are held', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  await page.tap('a');
  await overlap(SPACE, 'b');
  await overlap('Backspace', 'c');
  await overlap('Enter', 'd');
  await until('all of it', () => mac.typed('%1').endsWith('d'));
  assert.equal(mac.typed('%1'), 'a b<BSpace>c<Enter>d');
});

test('a modifier changes the keys pressed after it, not the letter still held', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  await overlap('a', SHIFT);
  await page.tap('B');
  await overlap('c', 'Control');
  await page.tap('c');
  await until('all of it', () => mac.typed('%1').includes('C-c'));
  assert.equal(mac.typed('%1'), 'aBc<C-c>');
  await overlap('d', LANGUAGE);
  await until('the letter', () => mac.typed('%1').endsWith('d'));
});

test('a modifier held with Space or Enter is not armed for the next letter', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  for (const key of [SPACE, 'Enter']) {
    finger(1, 'pointerdown', 'Control');
    finger(2, 'pointerdown', key);
    finger(2, 'pointerup', key);
    finger(1, 'pointerup', 'Control');
    await until('the page', () => true);
  }
  await page.tap('c');
  await until('the letter', () => mac.typed('%1').endsWith('c'));
  assert.equal(mac.typed('%1'), '<C-Space><Enter>c');
});

test('the syllable being composed goes to its terminal when the page is hidden, or a field is chosen', async () => {
  await open();
  await korean();
  await page.tap(...Array.from('ㅎㅏㄴ'));
  page.hide(true);
  await until('the syllable', () => mac.typed('%1') === '한');
  page.hide(false);
  await until('the screen', () => page.find('#screen.remote'));
  await page.tap(...Array.from('ㄱㅡㄹ'));
  const field = document.createElement('input');
  document.body.append(field);
  field.focus();
  await until('the other syllable', () => mac.typed('%1') === '한글');
  assert.equal(field.value, '');
  field.remove();
});

test('Alt that was armed for one terminal does nothing in the next', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  await page.tap('Alt / Option');
  history.pushState(null, '', '/t/mac/2');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await until('the next one', () => page.screen().includes('screen of %2') && page.find('#screen.remote'));
  await page.tap('b');
  await until('the letter', () => mac.typed('%2') !== '');
  assert.equal(mac.typed('%2'), 'b');
});

test('a key typed where the screen was scrolled back waits for a viewer the host has forgotten', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  const plain = mac.screen.bind(mac);
  mac.screen = (pane) => ({ ...plain(pane), mode: 'copy-mode' });
  let asked = 0;
  mac.answers['/api/pointer'] = () => (asked++ ? { ok: true } : new Refusal(409, 'viewer expired'));
  mac.show('%1', 'scrolled');
  await until('the screen', () => page.screen().includes('scrolled'));
  await page.tap('a');
  await until('the letter', () => mac.typed('%1') === 'a');
  assert.equal(asked, 2);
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

test('Shift pressed while the arrows are up goes with them', async () => {
  await open();
  await until('the keyboard', () => page.key('g'));
  const box = { left: 90, top: 90, width: 20, height: 20, right: 110, bottom: 110, x: 90, y: 90 };
  page.find('.vkb-nub')!.getBoundingClientRect = () => ({ ...box, toJSON: () => box });
  const letter = page.key('g')!;
  const touch = (id: number, type: string, label: string, clientX: number): void => {
    const at = { bubbles: true, cancelable: true, pointerId: id, pointerType: 'touch', clientX, clientY: 95 };
    page.key(label)!.dispatchEvent(new PointerEvent(type, at));
  };
  touch(1, 'pointerdown', 'g', 100);
  await until('the arrows', () => page.find('.vkb-nub-ring'));
  touch(2, 'pointerdown', SHIFT, 10);
  await until('the page', () => true);
  for (const [type, clientX] of [
    ['pointermove', 130],
    ['pointermove', 160],
    ['pointerup', 160],
  ] as const)
    letter.dispatchEvent(
      new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, clientX, clientY: 95 }),
    );
  touch(2, 'pointerup', SHIFT, 10);
  await until('an arrow', () => mac.typed('%1').includes('S-Right'));
  assert.equal(mac.typed('%1').replaceAll('<S-Right>', ''), '');
});

test('two thumbs that overlap on one key press it twice', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  await page.tap('a');
  for (const key of [SPACE, 'Backspace', 'Enter']) await overlap(key, key);
  await page.tap('b');
  await until('all of it', () => mac.typed('%1').endsWith('b'));
  assert.equal(mac.typed('%1'), 'a  <BSpace><BSpace><Enter><Enter>b');
});

test('a letter still held comes before a shortcut', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  await overlap('x', 'Ctrl+C');
  await until('the shortcut', () => mac.typed('%1').includes('C-c'));
  assert.equal(mac.typed('%1'), 'x<C-c>');
});

test('a modifier goes with the symbol that a key was swiped up to', async () => {
  const swipe = (label: string, up: number): void => {
    const key = page.key(label)!;
    for (const [type, clientY] of [
      ['pointerdown', 300],
      ['pointermove', 300 - up / 2],
      ['pointermove', 300 - up],
      ['pointerup', 300 - up],
    ] as const)
      key.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          cancelable: true,
          pointerId: 2,
          pointerType: 'touch',
          clientX: 100,
          clientY,
        }),
      );
  };
  await open();
  await until('the keyboard', () => page.key('a'));
  finger(1, 'pointerdown', 'Control');
  swipe('9', 70);
  finger(1, 'pointerup', 'Control');
  await until('Ctrl+[', () => mac.typed('%1') !== '');
  assert.equal(mac.typed('%1'), '\x1b');
  await korean();
  finger(1, 'pointerdown', 'Alt / Option');
  swipe('ㅡ', 30);
  finger(1, 'pointerup', 'Alt / Option');
  await until('Alt+.', () => mac.typed('%1').length > 1);
  assert.equal(mac.typed('%1'), '\x1b\x1b.');
});
