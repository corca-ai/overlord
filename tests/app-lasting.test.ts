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
