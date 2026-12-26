import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { clipboard } from './page/browser';
import { Refusal, session, type FakeHost } from './page/host';
import { EditorView } from '@codemirror/view';
import { Page, pause, until } from './page/page';

let page: Page;
let mac: FakeHost;
afterEach(() => page.close());

const FILES: Record<string, string> = {
  '/repo/README.md': '# Hello\n\nA *file*.',
  '/repo/src/main.rs': 'fn main() {}',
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
    entries: query.get('dir') === 'src' ? [entry('src/main.rs')] : [entry('src', true), entry('README.md')],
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

test('the browser goes from the changes to a diff to the file, and back the same way', async () => {
  start('/t/mac/1?drawer=changes');
  (await until('the changed file', () => button('src/main.rs'))).click();
  await until('the diff', () => page.find('.diff-pre')?.textContent.includes('+new'));
  assert.equal(new URLSearchParams(location.search).get('diff'), 'src/main.rs');
  history.back();
  await until('the changes', () => !page.find('.diff-pre') && button('src/main.rs'));
});

test('a listed change is asked for as a path from the root of the repository', async () => {
  start('/t/mac/1?drawer=changes');
  let asked: string | null = null;
  mac.answers['/api/git-diff'] = (_, query) => {
    asked = `${query.get('path') ?? ''} root=${query.get('root') ?? ''}`;
    return { path: 'src/main.rs', diff: '+new' };
  };
  (await until('the changed file', () => button('src/main.rs'))).click();
  await until('the diff', () => page.find('.diff-pre')?.textContent.includes('+new'));
  assert.equal(asked, 'src/main.rs root=1');
});

test('a document is read in place, and closing it returns to its folder', async () => {
  start('/t/mac/1?drawer=files');
  (await until('the document', () => button('README.md'))).click();
  await until('it rendered', () => page.find('.side-panel h1')?.textContent === 'Hello');
  assert.equal(new URLSearchParams(location.search).get('file'), '/repo/README.md');
  await page.click('Close');
  await until('the folder', () => button('README.md') && location.search === '?drawer=files');
});

test('a link to a file opens it over its terminal', async () => {
  start('/t/mac/1?file=%2Frepo%2FREADME.md&preview=1');
  await until('it rendered', () => page.find('.side-panel h1')?.textContent === 'Hello');
  assert.ok(page.terminal());
});

test('a link to a file that is gone leaves the terminal alone', async () => {
  start('/t/mac/1?file=%2Frepo%2Fgone.md');
  await until('the plain address', () => location.search === '');
  assert.equal(page.find('.side-panel'), null);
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
  assert.match(page.find('header')!.textContent, /Copied 560 × 280/);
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

test('a diff that comes after it was left does not open again', async () => {
  start('/t/mac/1?drawer=changes');
  const row = await until('the changed file', () => button('src/main.rs'));
  let release = (): void => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  let answered = false;
  mac.answers['/api/git-diff'] = async () => {
    await held;
    answered = true;
    return { path: 'src/main.rs', diff: '+new', abs: '/repo/src/main.rs', previewable: true };
  };
  row.click();
  await until('the diff on its way', () => page.find('.diff-body'));
  await page.click('Changes list');
  await until('the list', () => !page.find('.diff-body'));
  release();
  await until('the late answer', () => answered);
  await pause(50);
  assert.ok(!page.find('.diff-body'));
});

test('Back leaves a file the host knows by another path', async () => {
  start('/t/mac/1');
  await until('the terminal', () => page.find('#screen.remote'));
  const answer = mac.answers['/api/file']!;
  mac.answers['/api/file'] = (body, query) => {
    const path = (query.get('path') ?? '').replace('/link/', '/repo/');
    return answer(body, new URLSearchParams({ ...Object.fromEntries(query), path }));
  };
  history.pushState({ ...(history.state as object), depth: 1 }, '', '/t/mac/1?file=%2Flink%2FREADME.md');
  window.dispatchEvent(new PopStateEvent('popstate', { state: history.state as unknown }));
  await until('the file', () => new URLSearchParams(location.search).get('file') === '/repo/README.md');
  history.back();
  await until('the terminal alone', () => location.search === '' && !page.find('.side-panel'));
  await pause(50);
  assert.equal(location.search, '');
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

/** Holds back the answers `which` picks until the returned function is called. */
function hold(which: (path: string, meta: boolean) => boolean): () => void {
  let release = (): void => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  const answer = mac.answers['/api/file']!;
  mac.answers['/api/file'] = async (body, query) => {
    if (which(query.get('path') ?? '', query.has('meta'))) await held;
    return answer(body, query);
  };
  return release;
}

for (const how of ['Close', 'Back'])
  test(`a file that answers after ${how} stays closed`, async () => {
    start('/t/mac/1', true);
    history.pushState(null, '', '/t/mac/1?drawer=files');
    dispatchEvent(new PopStateEvent('popstate'));
    const file = await until('the file', () => button('README.md'));
    const release = hold((_, meta) => meta);
    file.click();
    await pause(20);
    if (how === 'Back') history.back();
    else await page.click('Close');
    await until('no panel', () => !page.find('.side-panel'));
    release();
    await pause(100);
    assert.equal(page.find('.side-panel'), null);
  });

test('a refresh that hangs does not hold up saving the next file', async () => {
  start('/t/mac/1?file=/repo/README.md&preview=0', true);
  const editor = (): EditorView | null => {
    const dom = document.querySelector<HTMLElement>('.cm-editor');
    return dom && EditorView.findFromDOM(dom);
  };
  const shows = (text: string) => (): boolean => editor()?.state.doc.toString() === text;
  await until('the first file', shows(FILES['/repo/README.md']!));
  const release = hold((path, meta) => path === '/repo/README.md' && !meta);
  await page.click('Refresh');
  history.pushState(null, '', '/t/mac/1?file=/repo/src/main.rs&preview=0');
  dispatchEvent(new PopStateEvent('popstate'));
  await until('the next file', shows(FILES['/repo/src/main.rs']!));
  editor()!.dispatch({ changes: { from: 0, insert: '// ' } });
  await until('it can be saved', () => (page.named('Save') as HTMLButtonElement | null)?.disabled === false);
  release();
});
