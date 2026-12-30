// Overlord's own keyboard: fingers go in, and what the terminal is told comes out.
import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';
import { device, localStore } from './page/plain';
import { pass, useClock } from './page/clock';
import { buildArcGeometry, detectSwipeUpHand } from '../web/src/vkb-arc-menu';
import { NUM_ROW, SLASH_KEY } from '../web/src/vkb-char';
import type { Outlet } from '../web/src/typist.svelte.ts';

const { Typist } = await import('../web/src/typist.svelte.ts');
type Finger = 'down' | 'move' | 'up' | 'cancel';
const HEIGHT = 41;

useClock();
let typist: InstanceType<typeof Typist>;
/** Text as it is, keys in angle brackets, and what the keyboard asked the page for in square ones. */
let typed = '';
let composing = '';
let control = false;
let disabled = false;

function start(more: Partial<Outlet> = {}): void {
  typed = composing = '';
  control = disabled = false;
  typist = new Typist({
    disabled: () => disabled,
    control: () => control,
    toggleControl: () => (control = !control),
    // The terminal lets go of an armed Ctrl with the first thing it gets.
    text: (text) => {
      typed += control ? `^${text}` : text;
      control = false;
    },
    key: (key) => {
      typed += `<${key}>`;
      control = false;
    },
    compose: (text) => (composing = text),
    hide: () => (typed += '[hide]'),
    menu: (id) => (typed += `[${id}]`),
    ...more,
  });
}
beforeEach(() => {
  localStore.clear();
  device.width = 390;
  start();
});

/** One finger does something at a key: by its name, or by the letter on it. */
function finger(id: number, does: Finger, name: string, x = 0, y = 0): void {
  const at = { pointerId: id, clientX: x, clientY: y };
  const named = {
    Space: typist.space,
    Enter: typist.enter,
    Backspace: typist.backspace,
    Shift: typist.shiftKey,
    Ctrl: typist.ctrlKey,
    Alt: typist.altKey,
    Language: typist.languageKey,
  }[name];
  if (named) {
    if (does === 'down') named.down(at, HEIGHT);
    else named[does](at);
    return;
  }
  const digit = NUM_ROW.includes(NUM_ROW.find(({ label }) => label === name)!);
  const key = [...typist.rows.flat(), ...NUM_ROW, SLASH_KEY].find(
    ({ label, shift }) => name === label || name === shift,
  );
  assert.ok(key, `no key ${name}`);
  if (does === 'down') typist.chars.down(at, { id: name, key, scrollTarget: digit ? 'num' : null }, HEIGHT);
  else typist.chars[does](at);
}
function tap(...names: string[]): void {
  for (const name of names) {
    finger(1, 'down', name);
    finger(1, 'up', name);
  }
}
/** Two keys whose times overlap: the first is let go before the second. */
function overlap(first: string, second: string): void {
  finger(1, 'down', first);
  finger(2, 'down', second);
  finger(1, 'up', first);
  finger(2, 'up', second);
}
/** The second key is pressed and let go while the first is held. */
function within(outer: string, inner: string): void {
  finger(1, 'down', outer);
  finger(2, 'down', inner);
  finger(2, 'up', inner);
  finger(1, 'up', outer);
}
/** A finger goes from the middle of a key through these places, and is lifted. */
function draw(name: string, ...way: [x: number, y: number][]): void {
  finger(1, 'down', name);
  for (const [x, y] of way) finger(1, 'move', name, x, y);
  finger(1, 'up', name, ...way.at(-1)!);
}

test('letters, keys and Korean syllables are typed', () => {
  tap('l', 's', 'Enter');
  assert.equal(typed, 'ls<Enter>');
  tap('Language', ...Array.from('ㅎㅏㄴㄱㅡ'));
  assert.deepEqual([typed, composing], ['ls<Enter>한', '그']);
  tap('ㄹ', 'Enter');
  assert.deepEqual([typed, composing], ['ls<Enter>한글<Enter>', '']);
  assert.equal(new Typist(typist.out).language, 'ko', 'the next keyboard begins with it');
});

test('a key pressed with the finger still on the last letter comes after it', () => {
  within('a', 'Space');
  within('b', 'Enter');
  assert.equal(typed, 'a b<Enter>');
  typed = '';
  overlap('x', 'y');
  assert.equal(typed, 'xy');
});

test('Space, Enter and Backspace come before a letter that is pressed while they are held', () => {
  tap('a');
  overlap('Space', 'b');
  overlap('Backspace', 'c');
  overlap('Enter', 'd');
  assert.equal(typed, 'a b<BSpace>c<Enter>d');
});

test('two thumbs that overlap on one key press it twice', () => {
  for (const key of ['Space', 'Backspace', 'Enter']) overlap(key, key);
  assert.equal(typed, '  <BSpace><BSpace><Enter><Enter>');
});

test('a modifier changes the keys pressed after it, not the letter still held', () => {
  overlap('a', 'Shift');
  tap('b');
  assert.equal(typed, 'aB');
  overlap('c', 'Ctrl');
  assert.ok(control, 'armed for the next key');
  tap('c');
  assert.equal(typed, 'aBc<C-c>');
  overlap('d', 'Language');
  assert.equal(typed, 'aBc<C-c>d');
});

test('a modifier held with another key is not armed for the next letter', () => {
  within('Ctrl', 'Space');
  within('Ctrl', 'Enter');
  within('Alt', 'x');
  within('Shift', 'y');
  tap('c');
  assert.equal(typed, '<C-Space><Enter>\x1bxYc');
  assert.equal(control, false);
});

test('Shift is for one letter, twice in a row for all, and again for none', async () => {
  tap('Shift', 'a', 'b');
  tap('Shift', 'Shift', 'a', 'b', 'Shift', 'c');
  assert.equal(typed, 'AbABc');
  tap('Shift');
  await pass(400);
  tap('Shift', 'd');
  assert.equal(typed, 'AbABcd', 'slowly, the second takes the first back');
});

test('Alt goes before the next key, whichever it is, and to no other terminal', () => {
  tap('Alt', 'b', 'Alt', 'Enter', 'Alt', 'Backspace', 'Alt', 'Space', 'b');
  assert.equal(typed, '\x1bb\x1b\r\x1b\x7f\x1b b');
  typed = '';
  tap('Alt');
  typist.disarm();
  tap('b');
  assert.equal(typed, 'b');
});

test('Ctrl and Alt put Latin letters on Korean keys, for as long as they are active', () => {
  const first = (): string => typist.rows[0]![0]!.label;
  tap('Language', 'ㅎ', 'Ctrl');
  assert.equal(first(), 'q', 'armed');
  tap('c');
  assert.equal(first(), 'ㅂ', 'it went with one letter');
  tap('Alt', 'b', 'Alt', 'Alt');
  assert.equal(first(), 'ㅂ', 'taken back');
  for (const name of ['Ctrl', 'Alt']) {
    finger(2, 'down', name);
    assert.equal(first(), 'q', 'held');
    tap('w', 'e');
    finger(2, 'up', name);
    assert.equal(first(), 'ㅂ');
  }
  within('Shift', 'ㅂ');
  tap('Language');
  assert.equal(typed, 'ㅎ<C-c>\x1bb<C-w><C-e>\x1bw\x1beㅃ', 'and what was composed comes before');
});

test('a letter pressed with a modifier goes with it, and stays Latin, though the modifier is let go first', () => {
  const third = (): string => typist.rows[2]![2]!.label;
  tap('Language');
  for (const name of ['Ctrl', 'Alt']) {
    finger(2, 'down', name);
    finger(1, 'down', 'c');
    finger(2, 'up', name);
    assert.equal(third(), 'c');
    finger(1, 'up', 'c');
    assert.equal(third(), 'ㅊ');
  }
  tap('ㅊ', 'Language');
  assert.equal(typed, '<C-c>\x1bcㅊ');
});

test('a modifier goes with the symbol that a key was swiped up to', () => {
  finger(2, 'down', 'Ctrl');
  draw('9', [0, -35], [0, -70]);
  finger(2, 'up', 'Ctrl');
  assert.equal(typed, '\x1b', 'Ctrl+[');
  tap('Language');
  finger(2, 'down', 'Alt');
  draw('m', [0, -15], [0, -30]);
  finger(2, 'up', 'Alt');
  assert.equal(typed, '\x1b\x1b.');
});

test('a letter still held comes before a shortcut', () => {
  const shortcut = typist.modKey({ press: () => typist.before(() => typist.out.key('C-c')) });
  finger(1, 'down', 'x');
  shortcut.down({ pointerId: 2, clientX: 0, clientY: 0 }, HEIGHT);
  finger(1, 'up', 'x');
  shortcut.up({ pointerId: 2, clientX: 0, clientY: 0 });
  assert.equal(typed, 'x<C-c>');
});

test('swiped up, a key shows what else it writes, and drawn down it puts the keyboard away', async () => {
  finger(1, 'down', '1');
  await pass(200);
  assert.equal(typist.chars.look.popId, '1');
  assert.ok(typist.popupOpen);
  finger(1, 'move', '1', 0, -60);
  assert.deepEqual([typist.chars.look.shiftedId, typist.chars.look.altIndex], ['1', 1]);
  finger(1, 'up', '1');
  assert.equal(typed, '`');
  assert.equal(typist.popupOpen, false);
  draw('/', [0, -20]);
  tap('Language');
  draw('ㅁ', [0, 60]);
  assert.equal(typed, '`?[hide]');
});

test('the menus of Shift and the language key are chosen from by a swipe', () => {
  draw('Shift', [0, -20]);
  draw('Shift', [0, -55]);
  assert.equal(typed, '<Escape><Tab>');
  tap('Ctrl');
  draw('Shift', [0, -20]);
  assert.deepEqual([typed, control], ['<Escape><Tab>', false], 'Escape only lets go of an armed Ctrl');
  draw('Language', [0, -20]);
  assert.equal(typist.mode, 'emoji');
  typist.plain('😀');
  tap('Language', 'a');
  assert.equal(typed, '<Escape><Tab>😀a');
});

test('a digit drawn aside turns its row and writes nothing', () => {
  const turned: unknown[] = [];
  typist.chars.pagers.num = {
    index: () => 1,
    begin: () => turned.push('begin'),
    drag: (from, dx) => turned.push([from, dx]),
    end: (from, dx) => turned.push(['end', from, dx]),
    cancel: () => {},
  };
  draw('5', [-30, 0], [-50, 0]);
  assert.deepEqual(turned, ['begin', [1, -30], [1, -50], ['end', 1, -50]]);
  assert.equal(typed, '');
});

test('Backspace takes a syllable apart, and goes on while it is held', async () => {
  tap('Language', 'ㅎ', 'ㅏ', 'Backspace');
  assert.deepEqual([typed, composing], ['', 'ㅎ']);
  tap('Backspace');
  finger(1, 'down', 'Backspace');
  await pass(320 + 55 * 3);
  finger(1, 'up', 'Backspace');
  assert.equal(typed, '<BSpace>'.repeat(4));
  await pass(500);
  assert.equal(typed, '<BSpace>'.repeat(4), 'it stops with the finger');
});

test('a held key waits for the one before, however slow the connection', async () => {
  let arrive = (): void => {},
    sent = 0;
  start({ key: () => (sent++, new Promise<void>((resolve) => (arrive = resolve))) });
  finger(1, 'down', 'Backspace');
  await pass(1000);
  assert.equal(sent, 1);
  arrive();
  await pass(60);
  assert.equal(sent, 2);
  finger(1, 'up', 'Backspace');
  arrive();
  await pass(500);
  assert.equal(sent, 2);
});

test('beside the arrow pad a held letter is still a letter, unless it was drawn to an arrow', async () => {
  typist.arrows.centre = () => ({ x: 0, y: 0 });
  const hold = async (...way: [number, number][]): Promise<void> => {
    finger(1, 'down', 'g');
    await pass(250);
    for (const [x, y] of way) finger(1, 'move', 'g', x, y);
    finger(1, 'up', 'g');
  };
  await hold();
  await hold([5, 5]);
  assert.equal(typed, 'gg', 'a finger that rests trembles');
  await hold([20, 20]);
  assert.equal(typed, 'gg', 'drawn aside, but to no arrow');
  await hold([8, 8], [30, 0]);
  await hold([8, 8], [2, 2]);
  assert.equal(typed, 'gg<Right>g');
});

test('Shift pressed while the arrows are up goes with them, and they repeat until they are let go', async () => {
  typist.arrows.centre = () => ({ x: 0, y: 0 });
  finger(1, 'down', 'g');
  await pass(200);
  assert.ok(typist.arrows.open);
  finger(2, 'down', 'Shift');
  finger(1, 'move', 'g', 30, 0);
  await pass(320 + 75);
  finger(1, 'up', 'g');
  finger(2, 'up', 'Shift');
  await pass(500);
  tap('a');
  assert.equal(typed, '<S-Right><S-Right>a');
  assert.equal(typist.arrows.open, false);
});

test('the pad itself is drawn at, too', async () => {
  const { arrows } = typist;
  arrows.down({ pointerId: 1, clientX: 0, clientY: 0 });
  arrows.move({ pointerId: 1, clientX: 0, clientY: -30 });
  assert.deepEqual([typed, arrows.direction, arrows.open], ['<Up>', 'Up', true]);
  arrows.up({ pointerId: 1, clientX: 0, clientY: -30 });
  await pass(500);
  assert.equal(typed, '<Up>');
});

test('Space swiped up opens a menu, and types nothing', () => {
  const { hand } = detectSwipeUpHand(0, -40, 300, 390)!;
  const [voice] = buildArcGeometry({ x: 300, y: 700 }, Math.PI / 2, hand, 390).items;
  finger(1, 'down', 'Space', 300, 700);
  finger(1, 'move', 'Space', 300, 660);
  assert.ok(typist.space.arc);
  finger(2, 'down', 'a');
  finger(2, 'up', 'a');
  assert.equal(typed, 'a', 'the menu waits for the finger that opened it');
  for (const does of ['move', 'move', 'up'] as const) finger(1, does, 'Space', voice!.x, voice!.y);
  assert.equal(typed, 'a[voice]');
  finger(1, 'down', 'Space');
  finger(1, 'move', 'Space', 80, 0);
  finger(1, 'up', 'Space');
  assert.equal(typed, 'a[voice]');
});

test('without a terminal the keys do nothing, and what was held is let go', () => {
  finger(1, 'down', 'a');
  finger(2, 'down', 'Ctrl');
  typed = '';
  disabled = true;
  typist.reset();
  finger(1, 'up', 'a');
  finger(2, 'up', 'Ctrl');
  tap('Enter', 'Backspace', 'Space', 'Shift');
  assert.deepEqual([typed, typist.ctrlActive, typist.shiftActive], ['', false, false]);
});
