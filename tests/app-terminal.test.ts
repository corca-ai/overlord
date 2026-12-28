import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { clipboard } from './page/browser';
import { Refusal, session, type FakeHost } from './page/host';
import { Page, pause, until, type PageOptions } from './page/page';

let page: Page;
let mac: FakeHost;
afterEach(async () => {
  clipboard.image = null;
  await page.close();
});

/** The terminal of the pane `%1`, once it shows the pane. */
async function open(more: Partial<PageOptions> = {}): Promise<void> {
  page = new Page({ hosts: { mac: [session('%1'), session('%2', { unseen: true })] }, path: '/t/mac/1', ...more });
  mac = page.hosts['mac']!;
  await until('the screen', () => page.screen().includes('screen of %1') && page.find('#screen.remote'));
}

test('a phone gets the pane at its own size and gives the size back', async () => {
  page = new Page({ hosts: { mac: [session('%1', { unseen: true })] } });
  mac = page.hosts['mac']!;
  mac.text.set('%1', '\x1b[31mred\x1b[0m 한글');
  await page.click('mac|%1');
  assert.equal(location.pathname, '/t/mac/1');
  await until('the drawn screen', () => page.screen().startsWith('red 한'));
  assert.ok(mac.size.cols < 80 && mac.size.rows > 40, JSON.stringify(mac.size));
  assert.deepEqual(mac.sent('/api/seen'), [{ pane: '%1' }]);
  history.back();
  await until('the pane given back', () => mac.sent('/api/viewport').some((body) => body['close'] === true));
  assert.equal(mac.stream('%1'), undefined);
});

test('new output is drawn as it comes', async () => {
  await open();
  mac.show('%1', 'first\nsecond');
  await until('two lines', () => page.screen() === 'first\nsecond');
  mac.show('%1', 'first');
  await until('one line', () => page.screen() === 'first');
});

test('turning the phone asks for the new size', async () => {
  await open();
  const { cols, rows } = mac.size;
  page.resize(800, 390);
  await until('a wider pane', () => mac.size.cols > cols && mac.size.rows < rows);
  await until('it drawn', () => page.find('#screen.remote'));
});

test("Overlord's keyboard types text, keys, and Korean", async () => {
  await open();
  await page.tap('l', 's', 'Enter', 'Control', 'c');
  await until('the command', () => mac.typed('%1') === 'ls<Enter><C-c>');
  await page.tap('Switch language · hold or swipe up for Emoji / Math', 'ㅎ', 'ㅏ', 'ㄴ', 'ㄱ', 'ㅡ', 'ㄹ', 'Enter');
  await until('whole syllables', () => mac.typed('%1') === 'ls<Enter><C-c>한글<Enter>');
});

test('a letter beside the arrow pad is typed however long it is held', async () => {
  await open();
  const pad = await until('the arrow pad', () => page.find('.vkb-nub'));
  pad.getBoundingClientRect = () => new DOMRect(-10, -10, 20, 20);
  await page.hold('g', 250);
  await until('the letter', () => mac.typed('%1') === 'g');
});

test('a held letter is typed if the finger trembles, but not if it was drawn aside to no arrow', async () => {
  await open();
  const pad = await until('the arrow pad', () => page.find('.vkb-nub'));
  pad.getBoundingClientRect = () => new DOMRect(-10, -10, 20, 20);
  await page.hold('g', 250, [5, 5]);
  await until('the letter', () => mac.typed('%1') === 'g');
  await page.hold('g', 250, [20, 20]);
  await page.hold('g', 250, [8, 8], [30, 0]);
  await until('the arrow', () => mac.typed('%1') === 'g<Right>');
  await page.hold('g', 250, [8, 8], [2, 2]);
  await until('the letter again', () => mac.typed('%1') === 'g<Right>g');
});

test('what was typed while the connection was gone arrives once, in order', async () => {
  await open();
  const refused: unknown[] = [];
  mac.answers['/api/keys'] = (body) => {
    refused.push(body['id']);
    return new Refusal(503, 'later');
  };
  await page.tap('a', 'b');
  await until('a refusal', () => refused.length > 0);
  mac.asked.length = 0;
  mac.answers['/api/keys'] = () => ({ ok: true });
  await until('the text', () => mac.typed('%1') === 'ab', 6000);
  assert.equal(mac.sent('/api/keys')[0]!['id'], refused[0], 'the daemon can tell a repetition');
});

test('a key that is refused for good says so and is not repeated', async () => {
  await open();
  mac.answers['/api/keys'] = () => new Refusal(404, 'unknown pane');
  await page.tap('a');
  await until('the reason', () => page.terminal()!.textContent.includes('unknown pane'));
  assert.equal(mac.sent('/api/keys').length, 1);
});

test('a broken stream falls back to asking and comes back', async () => {
  await open();
  mac.stream('%1')!.onerror?.();
  mac.text.set('%1', 'asked for');
  await until('the screen by asking', () => mac.sent('/api/screen').length > 0 && page.screen() === 'asked for');
  await until('a new stream', () => mac.stream('%1'));
  mac.show('%1', 'streamed');
  await until('the stream', () => page.screen() === 'streamed');
});

test('a hidden page lets go of the pane and takes it again', async () => {
  await open();
  page.hide(true);
  assert.equal(mac.stream('%1'), undefined);
  await until('the size given back', () => mac.sent('/api/viewport').some((body) => body['close'] === true));
  page.hide(false);
  await until('the stream again', () => mac.stream('%1'));
});

test('a swipe turns to the next pane and back', async () => {
  await open();
  page.swipe(300, 100);
  await until('the next pane', () => location.pathname === '/t/mac/2' && page.screen().includes('screen of %2'));
  assert.deepEqual(mac.sent('/api/seen').at(-1), { pane: '%2' });
  assert.equal(mac.stream('%1'), undefined, 'only the pane in front is streamed');
  page.swipe(100, 300);
  await until('the first pane', () => location.pathname === '/t/mac/1' && page.screen().includes('screen of %1'));
  page.swipe(200, 180);
  assert.equal(location.pathname, '/t/mac/1', 'too short to turn');
});

test('a swipe goes the way of the finger, round the end of the list', async () => {
  await open({ hosts: { mac: [session('%1'), session('%2'), session('%3')] } });
  const letGo = page.drag(100, 300);
  const faces = [...document.querySelectorAll('#detail:not(.parked) .terminal-context')].map((e) => e.textContent);
  assert.ok(
    faces.some((face) => face.includes('project3')) && !faces.some((face) => face.includes('project2')),
    String(faces),
  );
  letGo();
  await until('the last pane', () => location.pathname === '/t/mac/3');
  await until('its screen', () => page.screen().includes('screen of %3'));
  page.swipe(300, 100);
  await until('the first pane', () => location.pathname === '/t/mac/1');
});

test('text copied in the pane reaches the clipboard of this device', async () => {
  await open();
  const copied = (text: string): void => mac.stream('%1')!.send('copy', { text });
  copied('by someone else');
  await page.tap('y');
  await until('the key', () => mac.typed('%1') === 'y');
  copied('asked for');
  await until('the clipboard', () => clipboard.text === 'asked for');
});

test('the clipboard is pasted into the pane', async () => {
  await open();
  clipboard.text = 'two\nlines';
  await page.click('Paste clipboard');
  await page.tap('Paste clipboard');
  await until('the text', () => mac.typed('%1').includes('two\nlines'));
});

const SAVED = '/tmp/overlord-501/paste-1.png';

test('a pasted image goes to the host, and its path to the pane as one paste', async () => {
  await open();
  mac.answers['/api/image'] = () => ({ path: SAVED });
  clipboard.image = new Blob(['picture'], { type: 'image/png' });
  await page.tap('Paste clipboard');
  await until('the path', () => mac.typed('%1') === `${SAVED} `);
  assert.deepEqual(mac.sent('/api/image'), [{ type: 'image/png', size: 7 }]);
  assert.notEqual(mac.sent('/api/keys')[0]!['raw'], true, 'agents attach a pasted path, not a typed one');
  await until('no notice left', () => !page.terminal()!.textContent.includes('Sending the image'));
});

test('a reader who has moved on still gets the image into the pane it was pasted in', async () => {
  await open();
  let arrive = (): void => undefined;
  const slow = new Promise<void>((resolve) => (arrive = resolve));
  const network = globalThis.fetch;
  globalThis.fetch = async (input, init) => {
    if (String(input).endsWith('/api/image')) await slow;
    return network(input, init);
  };
  try {
    mac.answers['/api/image'] = () => ({ path: SAVED });
    clipboard.image = new Blob(['picture'], { type: 'image/png' });
    await page.tap('Paste clipboard');
    await until('the notice', () => page.terminal()!.textContent.includes('Sending the image'));
    history.back();
    await until('the list', () => !page.terminal());
    arrive();
    await until('the path', () => mac.typed('%1') === `${SAVED} `);
  } finally {
    globalThis.fetch = network;
  }
});

test('an image the host refuses is not lost in silence', async () => {
  await open();
  mac.answers['/api/image'] = () => new Refusal(415, 'not a PNG');
  clipboard.image = new Blob(['picture'], { type: 'image/tiff' });
  await page.tap('Paste clipboard');
  await until('the reason', () => page.terminal()!.textContent.includes('Image not sent: not a PNG'));
  assert.equal(mac.typed('%1'), '');
});

test('at a desk the terminal has the keyboard and lies beside the list', async () => {
  await open({ desktop: true });
  const input = await until('the focus', () =>
    document.activeElement?.id === 'terminal-input' ? document.activeElement : null,
  );
  assert.ok(page.list() === 'full' && !page.find('.vkb-dock'));
  page.press('ArrowUp', input);
  page.press('a', input, { ctrlKey: true, code: 'KeyA' });
  await until('the keys', () => mac.typed('%1') === '<Up><C-a>');
  await page.click('mac|%2');
  await until('the other pane', () => page.screen().includes('screen of %2'));
});

test('an agent that prints elsewhere is told by its own log, until its terminal shows something', async () => {
  const more = {
    agent: 'codex',
    headless: true,
    state: 'working',
    latest_request: 'Compare them',
    activity: 'Reading on',
    latest_response: 'Half is **done**',
  };
  page = new Page({ hosts: { mac: [session('%1', more), session('%2')] }, path: '/t/mac/1', feeds: true });
  mac = page.hosts['mac']!;
  mac.text.set('%1', '');
  const note = (): string => page.terminal()?.querySelector('.headless')?.textContent ?? '';
  await until('the note', () => note().includes('Running without a screen'));
  for (const words of ['Compare them', 'Half is done', '⋯ Reading on']) assert.ok(note().includes(words), note());
  mac.show('%1', 'piped through tee');
  await until('the screen instead', () => !note());
  mac.show('%1', ' \n ');
  await until('the note again', () => note());
  mac.update([session('%1'), session('%2')]);
  await until('an empty screen is one', () => !note());
});

test('a pane that ended leaves its terminal', async () => {
  await open();
  mac.sessions = [session('%2')];
  window.dispatchEvent(new Event('focus'));
  await until('the stream closed', () => !mac.stream('%1'));
  await page.tap('a');
  await pause(50);
  assert.equal(mac.typed('%1'), '');
});

/** Chips that lie still in their terminal, and what makes them glide to another place. */
function watchChips(): { glided: string[]; stop: () => void } {
  const real = Object.getOwnPropertyDescriptors(HTMLElement.prototype);
  const rect = (node: Element): DOMRect => Element.prototype.getBoundingClientRect.call(node);
  const glided: string[] = [];
  let turned = 0;
  HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
    // A terminal has turned to the front once it fills its stage.
    if (this.id === 'detail' || this.id === 'terminal-deck') return new DOMRect(0, 0, this.clientWidth, 900);
    if (!this.classList.contains('recent-link-chip')) return rect(this);
    const turning = this.closest<HTMLElement>('#detail')?.style.transform;
    const place = [...this.parentElement!.children].indexOf(this) * 100;
    return new DOMRect(turning ? place + ++turned * 5 : place, 0, 90, 22);
  };
  HTMLElement.prototype.animate = function (this: HTMLElement) {
    if (this.classList.contains('recent-link-chip')) glided.push(this.title);
    return { cancel() {}, currentTime: 0, onfinish: null } as unknown as Animation;
  };
  return {
    glided,
    stop: () => {
      for (const name of ['getBoundingClientRect', 'animate'] as const) {
        Reflect.deleteProperty(HTMLElement.prototype, name);
        if (name in real) Object.defineProperty(HTMLElement.prototype, name, real[name]);
      }
    },
  };
}

test('file chips glide in their row, but not because their terminal turns', async () => {
  const links = (...names: string[]) => ({
    recent_links: names.map((n) => ({ kind: 'file', target: `/repo/${n}.rs` })),
  });
  await open({
    desktop: true,
    motion: true,
    hosts: { mac: [session('%1', links('a', 'b')), session('%2', links('c', 'd'))] },
  });
  await until('the chips', () => document.querySelectorAll('.recent-link-chip').length === 2);
  const chips = watchChips();
  try {
    for (const pane of [2, 1, 2]) {
      await page.click(`mac|%${pane}`);
      await until('the other pane', () => page.screen().includes(`%${pane}`));
      await pause(300);
    }
    assert.deepEqual(chips.glided, []);
    mac.sessions = [session('%1', links('a', 'b')), session('%2', links('new', 'c', 'd'))];
    window.dispatchEvent(new Event('focus'));
    await until('a chip that made room', () => chips.glided.includes('/repo/c.rs'));
  } finally {
    chips.stop();
  }
});

test('an Enter that is still on its way reaches the terminal that was left', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, path: '/t/mac/1', desktop: true });
  const mac = page.hosts['mac']!;
  await until('the terminal', () => page.screen().includes('screen of %1'));
  const field = await until('the input', () => page.terminal()!.querySelector('textarea'));
  field.focus();
  field.value += 'yes';
  field.dispatchEvent(new Event('input'));
  page.press('Enter', field);
  await page.click('mac|%2');
  await until('all of it', () => mac.typed('%1') === 'yes<Enter>');
  assert.equal(mac.typed('%2'), '');
});
