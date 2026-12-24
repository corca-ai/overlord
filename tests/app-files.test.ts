import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { Refusal, session, type FakeHost } from './page/host';
import { Page, until } from './page/page';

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
