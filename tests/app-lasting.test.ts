// What terminals kept behind the one in front, and pages open for long, must not spoil.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/browser';
import { session, type FakeHost } from './page/host';
import { Page, pause, until, type PageOptions } from './page/page';

let page: Page;
let mac: FakeHost;
afterEach(() => page.close());

async function open(more: Partial<PageOptions> = {}): Promise<void> {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, path: '/t/mac/1', feeds: true, ...more });
  mac = page.hosts['mac']!;
  await until('the screen', () => page.screen().includes('screen of %1') && page.find('#screen.remote'));
}

async function goTo(pane: string): Promise<void> {
  await page.click(`mac|${pane}`);
  await until(`the screen of ${pane}`, () => page.screen().includes(`screen of ${pane}`));
}

function address(path: string): void {
  history.pushState({ detail: true }, '', path);
  dispatchEvent(new PopStateEvent('popstate'));
}

test('a terminal that closes behind the one in front leaves its Hangul alone', async () => {
  const language = 'Switch language · hold or swipe up for Emoji / Math';
  await open();
  await goTo('%2');
  await until('the live screen', () => page.find('#detail:not(.parked) #screen.remote'));
  await page.tap(language, 'ㅎ', 'ㅏ');
  mac.update([session('%2')]);
  await pause(30);
  await page.tap('ㄴ', 'Enter');
  await until('the syllable', () => JSON.stringify(mac.typed('%2')).includes('한'));
  await page.tap(language);
});

test('terminals of one folder do not undo each other’s pins', async () => {
  const links = ['a.md', 'b.md'].map((name) => ({ kind: 'file', target: `/repo/${name}` }));
  const at = (pane: string): ReturnType<typeof session> => session(pane, { cwd: '/repo', recent_links: links });
  await open({ hosts: { mac: [at('%1'), at('%2')] }, desktop: true });
  const pin = async (name: string): Promise<void> => {
    const terminal = page.terminal()!;
    terminal.querySelector<HTMLElement>('[aria-label="Terminal menu"]')!.click();
    await until('the menu', () => terminal.querySelector('.chip-menu-row'));
    const row = [...terminal.querySelectorAll('.chip-menu-row')].find((r) => r.textContent.includes(name))!;
    row.querySelector<HTMLElement>('.chip-pin-btn')!.click();
    await pause(20);
    terminal.querySelector<HTMLElement>('[aria-label="Terminal menu"]')!.click();
  };
  await goTo('%2');
  await goTo('%1');
  await pin('a.md');
  await goTo('%2');
  await pin('b.md');
  const stored = localStorage.getItem('overlord:pinned-links:v1') ?? '';
  assert.match(stored, /a\.md/);
  assert.match(stored, /b\.md/);
});

test('a file left before it was found opens when asked for again', async () => {
  await open({ desktop: true });
  const waiting: (() => void)[] = [];
  const info = { exists: true, path: '/repo/a.md', size: 3, kind: 'text', mime: 'text/plain', previewable: true };
  const slow = (): Response =>
    new Response(
      new ReadableStream({
        start(body) {
          waiting.push(() => {
            body.enqueue(new TextEncoder().encode(JSON.stringify(info)));
            body.close();
          });
        },
      }),
    );
  mac.answers['/api/file'] = (_, query) => (query.has('meta') ? slow() : new Response('abc'));
  address('/t/mac/1?file=%2Frepo%2Fa.md');
  await until('the question', () => waiting.length);
  address('/t/mac/1');
  await pause(20);
  waiting.shift()!();
  await pause(50);
  address('/t/mac/1?file=%2Frepo%2Fa.md');
  await pause(50);
  waiting.shift()?.();
  await until('the file', () => page.find('.side-panel'));
});

test('a row that goes away takes its opened actions and its peek with it', async () => {
  await open({ hosts: { mac: [session('%1'), session('%2'), session('%3')] } });
  const row = await until('the row', () => page.row('mac|%2'));
  row.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
  await until('the peek', () => page.find('.rail-peek'));
  mac.update([session('%1'), session('%3')]);
  await until('the peek gone', () => !page.find('.rail-peek'));
});

test('panes can still be dragged after a row with opened actions went away', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2'), session('%3')] }, feeds: true, desktop: true });
  mac = page.hosts['mac']!;
  const opened = await until('the row', () => page.row('mac|%1'));
  opened.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await pause(30);
  mac.update([session('%2'), session('%3')]);
  await until('the row gone', () => !page.row('mac|%1'));
  const row = page.row('mac|%2')!;
  const at = { bubbles: true, cancelable: true, pointerId: 3, pointerType: 'mouse', button: 0 };
  row.dispatchEvent(new PointerEvent('pointerdown', { ...at, clientX: 10, clientY: 10 }));
  row.dispatchEvent(new PointerEvent('pointermove', { ...at, clientX: 40, clientY: 40 }));
  await until('the drag', () => page.find('.pane-tree.dragging'));
  page.press('Escape');
  await until('the drag over', () => !page.find('.pane-tree.dragging'));
});

test('a change of settings keeps what another device chose meanwhile', async () => {
  let stored: Record<string, unknown> = { updated_at: 0 };
  await open({ desktop: true });
  mac.answers['/api/settings'] = (body) => {
    if ('updated_at' in body && Number(body['updated_at']) >= Number(stored['updated_at'])) stored = body;
    return stored;
  };
  stored = { term_font_size: 17, voice_keywords: 'tmux', updated_at: Date.now() };
  const chosen = stored;
  await pause(5);
  await page.click('Settings');
  const larger = await until('the font size', () => page.find('.settings-backdrop button[aria-label*="ncrease"]'));
  await pause(50);
  larger.click();
  await until('the change', () => stored !== chosen);
  assert.deepEqual([stored['term_font_size'], stored['voice_keywords']], [17, 'tmux']);
  page.press('Escape');
});

test('Alt on the keyboard writes nothing invisible into a file', async () => {
  page = new Page({ hosts: { mac: [session('%1', { cwd: '/repo' })] }, path: '/t/mac/1?file=%2Frepo%2Fa.txt' });
  mac = page.hosts['mac']!;
  const info = { exists: true, path: '/repo/a.txt', size: 5, kind: 'text', mime: 'text/plain', previewable: true };
  const saved: unknown[] = [];
  mac.answers['/api/file'] = (body, query) => {
    if ('content' in body) {
      saved.push(body['content']);
      return { ok: true, etag: '"2"', size: 3 };
    }
    return query.has('meta') ? info : new Response('hello', { headers: { ETag: '"1"' } });
  };
  await until('the editor', () => page.find('.cm-content'));
  await until('the keyboard', () => page.find('.vkb-dock button'));
  await page.tap('Alt / Option', 'b', 'Alt / Option', 'Enter');
  await page.click('Save');
  await until('the file', () => saved.length);
  assert.deepEqual(saved, ['\nhello']);
});

test('a terminal behind the one in front holds no picture, and has it again in front', async () => {
  await open({ desktop: true });
  await goTo('%2');
  const drawn = (): number =>
    [...document.querySelectorAll<HTMLCanvasElement>('#detail canvas:not(.ime-inline)')].filter((c) => c.width).length;
  await until('one picture', () => drawn() === 1);
  await goTo('%1');
  await until('one picture', () => drawn() === 1);
});

test('settings of another device do not replace what is being typed', async () => {
  await open({ desktop: true });
  let answer!: () => void;
  const newer = JSON.stringify({ voice_keywords: 'tmux', voice_hosts: 'mini', updated_at: Date.now() + 1000 });
  mac.answers['/api/settings'] = () =>
    new Response(
      new ReadableStream({
        start(body) {
          answer = () => {
            body.enqueue(new TextEncoder().encode(newer));
            body.close();
          };
        },
      }),
    );
  await page.click('Settings');
  const fields = await until('the fields', () => {
    const found = document.querySelectorAll<HTMLInputElement>('.settings-backdrop .voice-field :is(input, textarea)');
    return found.length === 2 ? [...found] : null;
  });
  const [hosts, keywords] = fields;
  keywords!.focus();
  keywords!.value = 'my long list';
  keywords!.dispatchEvent(new Event('input', { bubbles: true }));
  answer();
  await until('the other field', () => hosts!.value === 'mini');
  assert.equal(keywords!.value, 'my long list');
  page.press('Escape');
});

test('a terminal comes back with its last picture though the window has another size', async () => {
  await open({ desktop: true });
  await goTo('%2');
  page.resize(1200, 700);
  await pause(200);
  mac.connected = () => {};
  await page.click('mac|%1');
  await until('the picture', () => page.screen().includes('screen of %1'));
});

test('who comes back to the window by the keyboard is there', async () => {
  await open({ desktop: true });
  const real = { now: Date.now, focus: Object.getOwnPropertyDescriptor(document, 'hasFocus') };
  document.hasFocus = () => true;
  Date.now = () => real.now() + 200_000;
  try {
    mac.update([session('%1', { unseen: true }), session('%2')]);
    dispatchEvent(new Event('focus'));
    await until('the pane read', () => mac.sent('/api/seen').length);
  } finally {
    Date.now = real.now;
    if (real.focus) Object.defineProperty(document, 'hasFocus', real.focus);
    else Reflect.deleteProperty(document, 'hasFocus');
  }
});

test('a terminal that was swiped away faces front when it is back', async () => {
  await open();
  page.swipe(300, 100);
  await until('the other one', () => location.pathname === '/t/mac/2' && page.screen().includes('screen of %2'));
  await pause(400);
  await page.click('mac|%1');
  await until('the first', () => page.screen().includes('screen of %1'));
  await pause(500);
  assert.equal(page.terminal()!.style.transform, '');
});

test('a terminal that has closed says so', async () => {
  await open();
  mac.update([session('%2')]);
  await until('the notice', () => page.terminal()!.textContent.includes('This terminal has closed'));
});

test('nothing is typed into a terminal that lies under the file browser of a phone', async () => {
  await open();
  await until('the keyboard', () => page.key('a'));
  history.pushState({ detail: true }, '', '/t/mac/1?drawer=files');
  dispatchEvent(new PopStateEvent('popstate'));
  await until('the file browser', () => page.find('.side-panel'));
  await page.tap('z', 'Enter');
  await pause(50);
  assert.equal(mac.typed('%1'), '');
});

test('Back closes the settings, and leaves the terminal behind them', async () => {
  await open();
  await goTo('%2');
  await page.click('Settings');
  history.back();
  await until('the settings closed', () => !page.find('.settings-backdrop'));
  await until('the same page', () => location.pathname === '/t/mac/2');
  assert.match(page.screen(), /screen of %2/);
});

test('Forward goes on from under the settings, and the address and the page agree', async () => {
  await open({ hosts: { mac: [session('%1'), session('%2'), session('%3')] } });
  await goTo('%2');
  await goTo('%3');
  history.back();
  await until('the second', () => location.pathname === '/t/mac/2' && page.screen().includes('screen of %2'));
  await page.click('Settings');
  history.forward();
  await until('the third', () => location.pathname === '/t/mac/3' && page.screen().includes('screen of %3'));
  assert.equal(page.find('.settings-backdrop'), null);
});
