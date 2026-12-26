import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { EditorView } from '@codemirror/view';
import { draftOf, dropDraft } from '../web/src/drafts';
import { session, type FakeHost } from './page/host';
import { Page, until } from './page/page';

let page: Page;
let mac: FakeHost;
afterEach(() => {
  page.close();
  for (const path of Object.keys(FILES)) dropDraft('', path);
});

const FILES: Record<string, string> = { '/repo/a.txt': 'alpha', '/repo/b.txt': 'beta' };

const editor = (): EditorView | null => {
  const dom = page.terminal()?.querySelector<HTMLElement>('.cm-editor');
  return dom ? EditorView.findFromDOM(dom) : null;
};
const holds = (text: string): Promise<unknown> => until(text, () => editor()?.state.doc.toString() === text);
const leaves = (): boolean => window.dispatchEvent(new Event('beforeunload', { cancelable: true }));
const chip = async (): Promise<HTMLElement> =>
  until('the chip', () =>
    [...document.querySelectorAll<HTMLElement>('.terminal-col button')].find((b) => b.textContent.includes('b.txt')),
  );

/** A terminal with `a.txt` open beside it, and something typed into that. */
async function edit(): Promise<void> {
  const links = [{ kind: 'file', target: '/repo/b.txt' }];
  const hosts = { mac: [session('%1', { cwd: '/repo', recent_links: links })] };
  page = new Page({ hosts, path: '/t/mac/1', desktop: true });
  mac = page.hosts['mac']!;
  mac.answers['/api/file'] = (body, query) => {
    if ('content' in body) return { etag: '"2"', size: 1 };
    const path = query.get('path') ?? '',
      text = FILES[path] ?? '';
    return query.has('meta')
      ? { exists: true, path, size: text.length, kind: 'text', mime: 'text/plain', previewable: true }
      : new Response(text, { headers: { ETag: '"1"' } });
  };
  await until('the terminal', () => page.terminal());
  await chip();
  history.pushState(history.state, '', '/t/mac/1?file=%2Frepo%2Fa.txt');
  window.dispatchEvent(new PopStateEvent('popstate', { state: history.state as unknown }));
  await holds('alpha');
  assert.equal(leaves(), true, 'nothing to lose yet');
  editor()!.dispatch({ changes: { from: 0, insert: 'my ' } });
  await until('the mark', () => page.find('.file-dirty'));
}

test('what was typed into a file is there again after another file took its place', async () => {
  await edit();
  (await chip()).click();
  await holds('beta');
  assert.equal(page.find('.file-dirty'), null);
  assert.equal(leaves(), false, 'the browser asks before the page is left');
  history.back();
  await holds('my alpha');
  assert.ok(page.find('.file-dirty'));
  await page.click('Save');
  await until('it is saved', () => !page.find('.file-dirty'));
  const saved = mac.sent('/api/file').at(-1);
  assert.deepEqual([saved?.['content'], saved?.['expected_etag']], ['my alpha', '"1"']);
  assert.equal(leaves(), true);
});

test('what was discarded stays gone', async () => {
  await edit();
  await page.click('Close');
  await page.click('Close');
  await until('the panel is gone', () => !editor());
  assert.equal(leaves(), true);
  history.back();
  await holds('alpha');
});

test('what was typed survives the end of the page', async () => {
  await edit();
  page.hide(true);
  const kept = Object.keys(localStorage).find((name) => name.includes('/repo/a.txt'))!;
  const copy = localStorage.getItem(kept)!;
  await page.close();
  // Another page begins with what the device kept, and nothing else.
  dropDraft('', '/repo/a.txt');
  assert.equal(localStorage.getItem(kept), null, 'what was dropped is gone from the device too');
  localStorage.setItem(kept, copy);
  assert.equal(draftOf('', '/repo/a.txt')?.text, 'my alpha');
  localStorage.setItem(kept, copy.replace(/"at":\d+/, '"at":1'));
  assert.equal(draftOf('', '/repo/a.txt'), undefined, 'too old');
});
