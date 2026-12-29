import assert from 'node:assert/strict';
import { afterEach, test, type TestContext } from 'node:test';
import { clipboard, device } from './page/browser';
import { Refusal, session, type FakeHost } from './page/host';
import { EditorView } from '@codemirror/view';
import { Page, pause, until } from './page/page';

let page: Page;
let mac: FakeHost;
afterEach(() => page.close());

const FILES: Record<string, string> = {
  '/repo/README.md': '# Hello\n\nA *file*.',
  '/repo/src/main.rs': 'fn main() {}',
  '/repo/src/lib.rs': '// lib',
  '/repo/src/draft.rs': '// draft',
};
const entry = (rel: string, is_dir = false): Record<string, unknown> => ({
  name: rel.split('/').at(-1),
  rel,
  path: `/repo/${rel}`,
  is_dir,
  previewable: !is_dir,
});

function start(path: string, desktop = false): void {
  page = new Page({ hosts: { mac: [session('%1', { cwd: '/repo', branch: 'main' })] }, path, desktop });
  mac = page.hosts['mac']!;
  mac.answers['/api/git-status'] = () => ({
    is_repo: true,
    root: '/repo',
    branch: 'main',
    files: [{ path: 'src/main.rs', abs: '/repo/src/main.rs', status: 'M', previewable: true }],
  });
  mac.answers['/api/git-diff'] = () => ({
    path: 'src/main.rs',
    diff: '-old\n+new',
    abs: '/repo/src/main.rs',
    previewable: true,
  });
  mac.answers['/api/files'] = (_, query) => ({
    root: '/repo',
    dir: query.get('dir'),
    entries:
      query.get('dir') === 'src'
        ? [entry('src/lib.rs'), entry('src/main.rs')]
        : [entry('src', true), entry('README.md')],
  });
  mac.answers['/api/file'] = (_, query) => {
    const name = query.get('path') ?? '',
      text = FILES[name];
    if (query.has('meta'))
      return text === undefined
        ? { exists: false }
        : { exists: true, path: name, size: text.length, kind: 'text', mime: 'text/plain', previewable: true };
    return text === undefined ? new Refusal(404, 'no such file') : new Response(text, { headers: { ETag: '"1"' } });
  };
}

const button = (text: string): HTMLElement | undefined =>
  [...document.querySelectorAll<HTMLElement>('.side-panel button')].find((b) => b.textContent.includes(text));

test('the toolbar stays as it is from a file to the lists and back', async () => {
  start('/t/mac/1?file=%2Frepo%2Fsrc%2Fmain.rs');
  // Its place in the project is known once the host has told of the terminal.
  await until('the file', () => page.find('.cm-content') && crumbs()[0] === 'repo');
  const frame = (): string[] => {
    const all = [...document.querySelectorAll('.panel-bar button')].map((b) => b.getAttribute('aria-label') ?? '');
    return all.filter((name) => ['Parent folder', 'Refresh', 'Files', 'Changes', 'Close'].includes(name));
  };
  const same = ['Parent folder', 'Refresh', 'Files', 'Changes', 'Close'];
  assert.deepEqual(frame(), same);
  await page.click('Files');
  await until('the folder of the file', () => query('dir') === 'src' && page.find('.drawer-items'));
  assert.deepEqual(frame(), same);
  await page.click('Changes');
  const row = await until('the change', () => page.find('.drawer-row .row-main'));
  assert.deepEqual(frame(), same);
  assert.equal(page.find('.count')?.textContent, '1');
  row.click();
  await until('the diff', () => page.find('.diff-pre'));
  assert.deepEqual(frame(), same);
  await page.click('Edit');
  await until('the file again', () => page.find('.cm-content'));
  assert.equal(page.find('.count')?.textContent, '1');
  await page.click('Changes');
  await until('the changes', () => query('drawer') === 'changes' && page.find('.drawer-row'));
});

test('a document is read in place, and closing it returns to its folder', async () => {
  start('/t/mac/1?drawer=files');
  (await until('the document', () => button('README.md'))).click();
  await until('it rendered', () => page.find('.side-panel h1')?.textContent === 'Hello');
  assert.equal(new URLSearchParams(location.search).get('file'), '/repo/README.md');
  await page.click('Close');
  await until('the folder', () => button('README.md') && location.search === '?drawer=files');
});

test('a path on the screen opens the file at its line', async () => {
  start('/t/mac/1', true);
  await until('the terminal', () => page.find('#screen.remote'));
  mac.show('%1', 'see /repo/README.md:3 now');
  await until('the path', () => page.screen().includes('README.md'));
  const surface = page.find('.terminal-surface')!;
  const at = {
    bubbles: true,
    cancelable: true,
    pointerId: 1,
    pointerType: 'mouse',
    button: 0,
    clientX: 80,
    clientY: 5,
  };
  surface.dispatchEvent(new PointerEvent('pointerdown', { ...at, buttons: 1 }));
  surface.dispatchEvent(new PointerEvent('pointerup', at));
  await until('the file', () => new URLSearchParams(location.search).get('file') === '/repo/README.md');
  assert.equal(new URLSearchParams(location.search).get('line'), '3');
  await page.click('Close');
  await until('it closed', () => location.search === '');
  // The host has answered for this path a moment ago, and is not asked again.
  const asked = mac.sent('/api/file').length;
  surface.dispatchEvent(new PointerEvent('pointerdown', { ...at, buttons: 1 }));
  surface.dispatchEvent(new PointerEvent('pointerup', at));
  await until('the same line', () => new URLSearchParams(location.search).get('line') === '3');
  assert.equal(mac.sent('/api/file').length, asked + 1, 'its content only');
  assert.deepEqual(
    mac.sent('/api/pointer').filter((p) => p['action'] === 'down'),
    [],
    'the pane is not clicked',
  );
});

test('a file page needs no terminal', async () => {
  start('/f/mac?file=%2Frepo%2FREADME.md&preview=1', true);
  await until('it rendered', () => page.find('h1')?.textContent === 'Hello');
  assert.equal(page.terminal(), null);
});

test('what the terminal shows can be read and copied as text', async () => {
  start('/t/mac/1');
  await until('the terminal', () => page.find('#screen.remote'));
  mac.text.set('%1', 'one\ntwo\n\n');
  await page.tap('Copy terminal text');
  await until('the text', () => page.find('.side-panel pre')?.textContent === 'one\ntwo');
  assert.equal(location.search, '', 'it has no address');
  await page.click('Close');
  await until('the terminal again', () => !page.find('.side-panel'));
});

test('a press on a path that is no file says so', async () => {
  start('/t/mac/1', true);
  await until('the terminal', () => page.find('#screen.remote'));
  mac.show('%1', 'see /repo/gone.md now');
  await until('the path', () => page.screen().includes('gone.md'));
  const surface = page.find('.terminal-surface')!;
  const at = {
    bubbles: true,
    cancelable: true,
    pointerId: 1,
    pointerType: 'mouse',
    button: 0,
    clientX: 80,
    clientY: 5,
  };
  surface.dispatchEvent(new PointerEvent('pointerdown', { ...at, buttons: 1 }));
  surface.dispatchEvent(new PointerEvent('pointerup', at));
  await until('the answer', () => page.find('.link-menu')?.textContent.includes('File not found'));
  assert.equal(page.find('.side-panel'), null);
});

test('a file the agent touched opens as what it changed', async () => {
  start('/t/mac/1', true);
  mac.sessions = [
    session('%1', { cwd: '/repo', branch: 'main', recent_links: [{ kind: 'file', target: '/repo/src/main.rs' }] }),
  ];
  const chip = await until('the link', () =>
    [...document.querySelectorAll<HTMLElement>('.terminal-col button')].find((b) => b.textContent.includes('main.rs')),
  );
  chip.click();
  await until('the diff', () => page.find('.diff-pre')?.textContent.includes('+new'));
  assert.equal(new URLSearchParams(location.search).get('diff'), 'src/main.rs');
});

/** Lets the page have view transitions, and tells which elements carried the name on either side of each. */
function transitions(t: TestContext): { steps: string[]; hold: () => void; go: () => void } {
  const seen: string[] = [];
  const named = (): string => {
    const all = [...document.querySelectorAll<HTMLElement>('*')];
    const found = all.filter((node) => node.style.viewTransitionName);
    return found.map((node) => node.classList[0]).join();
  };
  let gate = Promise.resolve(),
    go = (): void => {};
  const start = (update: () => Promise<void>): object => {
    const updated = (async (): Promise<void> => {
      seen.push(named());
      await gate;
      await update();
      seen.push(named());
    })();
    return { ready: Promise.reject(new Error('skipped')), finished: updated.then(() => pause(20)) };
  };
  Object.assign(document, { startViewTransition: start });
  device.motion = true;
  t.after(() => {
    device.motion = false;
    Reflect.deleteProperty(document, 'startViewTransition');
  });
  return {
    steps: seen,
    hold: () => {
      gate = new Promise((resolve) => {
        go = resolve;
      });
    },
    go: () => {
      go();
    },
  };
}

async function chipOf(path: string, branch: string | null): Promise<HTMLElement> {
  mac.sessions = [session('%1', { cwd: '/repo', branch, recent_links: [{ kind: 'file', target: path }] })];
  return until('the chip', () => page.find('.recent-link-chip'));
}

for (const [what, branch, shown] of [
  ['file', null, '.cm-content'],
  ['diff', 'main', '.diff-pre'],
] as const)
  test(`a chip grows into its ${what}`, async (t) => {
    start('/t/mac/1');
    const { steps } = transitions(t);
    (await chipOf('/repo/src/main.rs', branch)).click();
    await until('the file', () => page.find(shown));
    assert.deepEqual(steps, ['recent-link-chip', 'file-preview']);
    await until('no name left', () => !page.find('.file-preview')!.style.viewTransitionName);
    // Without a layout everything is at 0, in no row: the chip has to be somewhere to go back to it.
    const chip = page.find('.recent-link-chip')!;
    for (const node of [chip, chip.parentElement!])
      node.getBoundingClientRect = (): DOMRect => ({ left: 0, right: 100 }) as DOMRect;
    steps.length = 0;
    await page.click('Close');
    await until('the terminal', () => !page.find('.file-preview'));
    await until('both sides', () => steps.length === 2);
    assert.deepEqual(steps, ['file-preview', 'recent-link-chip']);
    await until('no name left', () => !chip.style.viewTransitionName);
  });

test('a file without a chip fades, and pressing twice closes it once', async (t) => {
  start('/t/mac/1?file=%2Frepo%2Fsrc%2Fmain.rs');
  await until('the file', () => page.find('.cm-content'));
  const { steps } = transitions(t);
  const before = history.length;
  void page.click('Close');
  void page.click('Close');
  await until('the terminal', () => !page.find('.file-preview'));
  await until('both', () => steps.length === 4);
  assert.equal(steps.at(-1), '');
  assert.ok(history.length <= before + 1);
});

test('where motion is to be reduced, a chip opens its file at once', async (t) => {
  start('/t/mac/1');
  const { steps } = transitions(t);
  device.motion = false;
  (await chipOf('/repo/src/main.rs', null)).click();
  await until('the file', () => page.find('.cm-content'));
  assert.deepEqual(steps, []);
});

test('a chip does not open its file once something else was asked for', async (t) => {
  start('/t/mac/1');
  const growing = transitions(t);
  const chip = await chipOf('/repo/src/main.rs', null);
  growing.hold();
  chip.click();
  await until('the start', () => growing.steps.length === 1);
  await page.click('Home');
  await until('the list', () => location.pathname === '/');
  growing.go();
  await until('the end', () => growing.steps.length === 2);
  assert.equal(page.find('.file-preview'), null);
  assert.equal(location.pathname, '/');
});

/** Opens a picture of 800 by 400 pixels, as wide as the window, and starts choosing a part of it. */
async function choose(desktop = false): Promise<HTMLElement> {
  start('/f/mac?file=%2Frepo%2Fshot.png', desktop);
  mac.answers['/api/file'] = (_, query) =>
    query.has('meta')
      ? { exists: true, path: '/repo/shot.png', size: 3, kind: 'image', mime: 'image/png', previewable: true }
      : new Response('png');
  const image = await until('the image', () => page.find('.file-body img'));
  Object.defineProperties(image, { naturalWidth: { value: 800 }, naturalHeight: { value: 400 } });
  image.dispatchEvent(new Event('load'));
  await page.click('Copy an area');
  return page.find('.file-body')!;
}

function pointer(target: Element, type: string, at: [x: number, y: number], more: PointerEventInit = {}): void {
  const init = { bubbles: true, cancelable: true, pointerId: 3, pointerType: 'touch', button: 0, ...more };
  target.dispatchEvent(new PointerEvent(type, { ...init, clientX: at[0], clientY: at[1] }));
}

test('a finger adjusts an area by large handles and copies it', async () => {
  clipboard.image = null;
  const body = await choose();
  const label = (): string => page.find('.area-bar [role=status]')?.textContent ?? '';
  await until('an area to begin with', () => label() === '560 × 280');
  assert.ok(body.classList.contains('touch'));
  pointer(page.find('[data-grip=se]')!, 'pointerdown', [300, 400]);
  pointer(body, 'pointermove', [300 - 39, 400 - 39]);
  await until('a smaller area', () => label() === '480 × 200');
  // A second finger magnifies instead, and what the first one did is undone.
  pointer(body, 'pointerdown', [100, 100], { pointerId: 4 });
  await until('the area as it was', () => label() === '560 × 280');
  pointer(body, 'pointermove', [50, 50], { pointerId: 4 });
  await until('a magnified image', () => page.find('.file-body.zoomed'));
  assert.equal(label(), '560 × 280');
  await page.click('Copy');
  await until('the choice over', () => !page.find('.area-bar'));
  assert.equal(await (clipboard.image as Blob | null)?.text(), '120 60 560 280 as 560x280');
  assert.match(page.find('.file-size')!.textContent, /Copied 560 × 280/);
  clipboard.image = null;
});

test('a mouse draws the area, a key copies it, and Escape gives up the choice before the file', async () => {
  const body = await choose(true);
  const mouse = { pointerType: 'mouse' };
  assert.equal(page.find('.area'), null, 'nothing is chosen for a mouse');
  pointer(body, 'pointerdown', [175, 175], mouse);
  pointer(body, 'pointermove', [350, 263], mouse);
  pointer(body, 'pointerup', [350, 263], mouse);
  await until('the area', () => page.find('.area'));
  assert.ok(!body.classList.contains('touch'));
  page.press('c', body, { code: 'KeyC', metaKey: true });
  await until('the copy', () => clipboard.image);
  assert.equal(await clipboard.image!.text(), '100 100 100 50 as 100x50');
  clipboard.image = null;
  await page.click('Copy an area');
  page.press('Escape');
  assert.equal(page.find('.area-bar'), null);
  assert.ok(page.find('.file-body img'), 'the image is still open');
});

test('Escape in the terminal goes to the agent, whatever is open in the sidebar', async () => {
  start('/t/mac/1', true);
  mac.answers['/api/quotas'] = () => ({ updated_at: Date.now(), accounts: [] });
  await until('the terminal', () => page.find('#screen.remote'));
  page.find('.quota-row')!.click();
  await until('the detail', () => page.find('.quota-detail'));
  const input = page.find('#terminal-input')!;
  input.focus();
  page.press('Escape', input);
  await until('the key', () => mac.typed('%1') !== '');
  assert.ok(page.find('.quota-detail'));
});

const query = (name: string): string | null => new URLSearchParams(location.search).get(name);
const crumb = (name: string): HTMLElement =>
  [...document.querySelectorAll<HTMLElement>('.dir-path .part')].find((part) => part.textContent === name)!;
const crumbs = (): string[] => [...document.querySelectorAll('.dir-path .part')].map((part) => part.textContent);

test('the path of an open file leads to the files beside it and to its folders', async () => {
  start('/t/mac/1?file=/repo/src/lib.rs', true);
  await until('the file', () => page.find('.cm-editor'));
  assert.deepEqual(crumbs(), ['repo', 'src', 'lib.rs']);
  crumb('src').click();
  (await until('what lies beside', () => page.find('.dir-menu .file'))).click();
  await until('the other file', () => query('file') === '/repo/README.md' && crumbs().join('/') === 'repo/README.md');
  history.back();
  await until('the first file', () => crumbs().length === 3);
  crumb('lib.rs').click();
  await until('its neighbours', () => page.find('.dir-menu .item'));
  page.press('Escape');
  await until('no list', () => !page.find('.dir-menu'));
  assert.equal(query('file'), '/repo/src/lib.rs', 'Escape closed the list only');
  await page.click('Parent folder');
  await until('its folder', () => query('drawer') === 'files' && query('dir') === 'src' && button('lib.rs'));
  assert.ok(button('lib.rs')!.classList.contains('last'));
});

test('on a page of its own a path is only read', async () => {
  start('/f/mac?file=/repo/README.md&preview=1', true);
  await until('the path', () => crumbs().join(' ') === '/ repo README.md');
  assert.ok((crumb('repo') as HTMLButtonElement).disabled);
  assert.equal(page.named('Parent folder'), null);
});

test('on a phone the keyboard is away while a document is read', async () => {
  start('/t/mac/1');
  const keyboard = (): boolean => page.find('.vkb-dock') !== null;
  const go = (to: string): void => {
    history.pushState(null, '', `/t/mac/1${to}`);
    dispatchEvent(new PopStateEvent('popstate'));
  };
  await until('the keyboard', keyboard);
  go('?file=/repo/README.md&preview=1');
  await until('it rendered', () => page.find('.side-panel h1') && !keyboard());
  await page.click('Edit');
  await until('the keyboard to write with', keyboard);
  await page.click('Preview');
  await until('reading again', () => !keyboard());
  go('?drawer=changes&diff=src/main.rs');
  await until('the diff', () => page.find('.diff-pre'));
  assert.ok(!keyboard());
  await page.click('Files');
  const search = (await until('the files', () => page.find('.search-bar input'))) as HTMLInputElement;
  assert.ok(!keyboard());
  search.focus();
  await until('the keyboard to search with', keyboard);
  search.blur();
  go('');
  await until('the keyboard of the terminal', keyboard);
});

test('on a tablet a file that fills the window is read without the keyboard, until it is edited', async () => {
  page = new Page({ hosts: { mac: [session('%1', { cwd: '/repo' })] }, path: '/t/mac/1', tablet: true });
  mac = page.hosts['mac']!;
  mac.answers['/api/file'] = (_, query) =>
    query.has('meta')
      ? { exists: true, path: '/repo/tablet.rs', size: 5, kind: 'text', mime: 'text/plain', previewable: true }
      : new Response('// rs', { headers: { ETag: '"1"' } });
  mac.sessions = [session('%1', { cwd: '/repo', recent_links: [{ kind: 'file', target: '/repo/tablet.rs' }] })];
  const keyboard = (): boolean => page.find('.vkb-dock') !== null;
  await until('the keyboard', keyboard);
  (await until('the chip', () => page.find('.recent-link-chip'))).click();
  await until('the file', () => page.find('.cm-content')?.getAttribute('contenteditable') === 'false');
  assert.ok(keyboard());
  await page.tap('z');
  await until('the key in the terminal', () => mac.typed('%1') === 'z');
  await page.click('Full screen');
  await until('no keyboard', () => !keyboard());
  await page.click('Edit');
  await until('the keyboard to write with', keyboard);
  await until('the editor', () => page.find('.cm-content')?.getAttribute('contenteditable') === 'true');
  await page.click('Read');
  await until('reading again', () => !keyboard());
});

test('what was typed into a file is there again after another took its place, and is saved', async () => {
  start('/t/mac/1?file=/repo/src/draft.rs', true);
  const editor = (): EditorView | null => {
    const dom = page.find('.side-panel .cm-editor');
    return dom && EditorView.findFromDOM(dom);
  };
  const holds = (text: string): Promise<unknown> => until(text, () => editor()?.state.doc.toString() === text);
  const answer = mac.answers['/api/file']!;
  mac.answers['/api/file'] = (body, of) => ('content' in body ? { etag: '"2"', size: 1 } : answer(body, of));
  await holds('// draft');
  editor()!.dispatch({ changes: { from: 0, insert: '// my ' } });
  await until('the mark', () => page.find('.file-dirty'));
  await page.click('Parent folder');
  await until('the question', () => page.find('.file-banner'));
  history.pushState(null, '', '/t/mac/1?file=/repo/src/lib.rs');
  dispatchEvent(new PopStateEvent('popstate'));
  await holds('// lib');
  history.back();
  await holds('// my // draft');
  await page.click('Save');
  await until('it is saved', () => !page.find('.file-dirty'));
  const saved = mac.sent('/api/file').find((sent) => 'content' in sent);
  assert.deepEqual([saved?.['content'], saved?.['expected_etag']], ['// my // draft', '"1"']);
});
