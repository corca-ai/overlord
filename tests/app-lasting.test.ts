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

test('what ended while the window was in the background is read on the return to it', async () => {
  await open({ desktop: true });
  const real = Object.getOwnPropertyDescriptor(document, 'hasFocus');
  document.hasFocus = () => true;
  try {
    dispatchEvent(new Event('focus'));
    dispatchEvent(new Event('blur'));
    mac.update([session('%1', { unseen: true }), session('%2')]);
    await until('the unread mark', () => page.row('mac|%1')?.classList.contains('ind-unseen'));
    assert.equal(mac.sent('/api/seen').length, 0);
    dispatchEvent(new Event('focus'));
    await until('the pane read', () => mac.sent('/api/seen').length);
  } finally {
    if (real) Object.defineProperty(document, 'hasFocus', real);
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
  await until('the file browser alone', () => page.find('.side-panel') && !page.key('a'));
  const search = (await until('the search', () => page.find('.search-bar input'))) as HTMLInputElement;
  search.focus();
  await page.tap('z', 'Enter');
  await pause(50);
  assert.equal(search.value, 'z');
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

test('the search among the links keeps the keyboard when the page is looked at again', async () => {
  await open({ desktop: true });
  page.find('.rail-menu-btn')!.click();
  const search = (await until('the search', () => page.find('.chip-menu-search input'))) as HTMLInputElement;
  search.focus();
  page.hide(true);
  page.hide(false);
  await until('the terminal again', () => page.find('#screen.remote'));
  await pause(60);
  assert.ok(document.activeElement === search);
});

test('the menu of a chip does not lie over the next terminal', async () => {
  const links = [{ kind: 'file', target: '/repo/a.md' }];
  await open({ desktop: true, hosts: { mac: [session('%1'), session('%2', { recent_links: links })] } });
  await goTo('%2');
  const chip = await until('the chip', () => page.find('.recent-link-chip'));
  chip.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
  await until('its menu', () => page.find('.chip-ctx-menu'));
  history.back();
  await until('the first terminal', () => location.pathname === '/t/mac/1');
  await until('no menu', () => !page.find('.chip-ctx-menu'));
});

test('Home shows the list also where the browser takes its time to go back', async (t) => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] } });
  await goTo('%1');
  await goTo('%2');
  const back = history.back.bind(history);
  t.mock.method(history, 'back', () => setTimeout(back, 150));
  await page.click('Home');
  await pause(400);
  await until('the page', () => true);
  assert.equal(location.pathname, '/');
});

test('a terminal opened soon after Home stays open', async () => {
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] } });
  await goTo('%1');
  await page.click('Home');
  await until('the list', () => location.pathname === '/' && !page.terminal());
  await goTo('%2');
  await pause(1100);
  await until('the same terminal', () => location.pathname === '/t/mac/2' && page.screen().includes('screen of %2'));
});

test('a link is dropped on the terminal in front, not on one that is kept open behind it', async () => {
  const links = [{ kind: 'file', target: '/repo/notes.md' }];
  const at = (pane: string): ReturnType<typeof session> => session(pane, { cwd: '/repo', recent_links: links });
  await open({ desktop: true, hosts: { mac: [at('%1'), at('%2')] } });
  await page.click('mac|%1');
  await until('the first terminal', () => page.find('#screen.remote'));
  await page.click('mac|%2');
  await until('both', () => document.querySelectorAll('.terminal-surface').length === 2);
  await page.click('mac|%1');
  await until('the first again', () => location.pathname === '/t/mac/1' && page.find('#screen.remote'));
  const rect = { left: 0, right: 500, top: 0, bottom: 500, width: 500, height: 500 };
  for (const surface of document.querySelectorAll('.terminal-surface'))
    surface.getBoundingClientRect = (): DOMRect => rect as DOMRect;
  const chip = await until('the link', () => page.terminal()?.querySelector('.recent-link-chip'));
  const mouse = (type: string, node: EventTarget, clientY: number): void => {
    const pointer = { pointerId: 1, pointerType: 'mouse', clientX: 100, clientY };
    node.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, ...pointer }));
  };
  mouse('pointerdown', chip, 480);
  mouse('pointermove', window, 200);
  assert.equal(page.terminal()!.querySelector('[data-chip-drop]') === null, false);
  assert.equal(document.querySelectorAll('[data-chip-drop]').length, 1);
  mouse('pointerup', window, 200);
  await until('the path', () => page.hosts['mac']!.typed('%1').includes('notes.md'));
  assert.equal(page.hosts['mac']!.typed('%2'), '');
});
