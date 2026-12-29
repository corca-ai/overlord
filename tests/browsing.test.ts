// The file browser: from the changes to a diff, through the folders, and what comes late.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import './page/plain';
import { pass, useClock } from './page/clock';
import { FakeHost, Refusal } from './page/host';
import type { DrawerRoute } from '../web/src/route';

const { Browsing } = await import('../web/src/browsing.svelte.ts');
const { drawerMemory, resumeRoute } = await import('../web/src/drawer-memory');

useClock();
let mac: FakeHost;
let browser: InstanceType<typeof Browsing>;
let route: DrawerRoute;
/** The places it went to, and the files it opened. */
let went: string[];
let pane = 0;

const place = ({ tab, dir, diff }: DrawerRoute): string => `${tab}:${dir || diff}`;
const row = (rel: string, is_dir = false): object => ({
  name: rel.split('/').at(-1),
  rel,
  path: `/repo/${rel}`,
  is_dir,
  previewable: !is_dir,
});

beforeEach(() => {
  // Each terminal remembers where its browser was left.
  pane++;
  went = [];
  mac = new FakeHost('mac', '', []);
  mac.answers['/api/git-status'] = () => ({
    is_repo: true,
    branch: 'main',
    files: [{ path: 'src/main.rs', abs: '/repo/src/main.rs', status: 'A', previewable: true }],
  });
  mac.answers['/api/git-diff'] = () => ({ diff: '+new', abs: '/repo/src/main.rs', previewable: true });
  mac.answers['/api/files'] = (_, query) => ({
    root: '/repo',
    entries: query.get('q') ? [row('src/lib.rs')] : [row('src', true), row('README.md')],
  });
});
afterEach(() => {
  browser.destroy();
  FakeHost.all.clear();
});

async function open(at: Partial<DrawerRoute> = {}): Promise<void> {
  route = { tab: 'changes', dir: '', diff: '', ...at };
  browser = new Browsing({
    url: '',
    pane: `%${pane}`,
    cwd: () => '/repo',
    route: () => route,
    go: (next, replace) => {
      went.push(place(next) + (replace ? ' instead' : ''));
      route = next;
      browser.follow();
    },
    open: (path) => went.push(path),
  });
  browser.follow();
  await pass(5);
}
/** Goes where the address says, as Back does. */
async function address(next: Partial<DrawerRoute>): Promise<void> {
  route = { tab: 'changes', dir: '', diff: '', ...next };
  browser.follow();
  await pass(5);
}
function hold(path: string): () => Promise<void> {
  const answer = mac.answers[path]!;
  let go = (): void => {};
  const held = new Promise<void>((resolve) => (go = resolve));
  mac.answers[path] = async (body, query) => {
    await held;
    return answer(body, query);
  };
  return async () => {
    go();
    await pass(5);
  };
}

test('the browser goes from the changes to a diff, and to the folder of its file', async () => {
  let asked = '';
  const answer = mac.answers['/api/git-diff']!;
  mac.answers['/api/git-diff'] = (body, query) => {
    asked = query.toString();
    return answer(body, query);
  };
  await open();
  assert.deepEqual([browser.count, browser.changes.branch, browser.openDiff], [1, 'main', null]);
  await address({ diff: 'src/main.rs', since: 7 });
  assert.equal(asked, `pane=%25${pane}&path=src%2Fmain.rs&root=1&since=7`);
  assert.deepEqual([browser.openDiff?.status, browser.diff.text], ['A', '+new']);
  browser.follow();
  await pass(5);
  assert.equal(mac.sent('/api/git-diff').length, 1, 'the same place is not asked for twice');
  browser.switchTab('files');
  assert.deepEqual(went, ['files:src']);
  browser.switchTab('changes');
  assert.deepEqual([went.at(-1), browser.openDiff, browser.lastDiff], ['changes:', null, 'src/main.rs']);
});

test('a diff opened by its address knows its file once the host has told', async () => {
  await open({ diff: 'src/main.rs' });
  assert.deepEqual([browser.openDiff?.abs, browser.openDiff?.previewable], ['/repo/src/main.rs', true]);
  mac.answers['/api/git-diff'] = () => new Refusal(500, 'git failed');
  browser.refresh();
  await pass(5);
  assert.match(browser.diff.text, /Failed to load diff: git failed/);
});

test('a diff that comes after it was left does not open again', async () => {
  await open();
  const release = hold('/api/git-diff');
  await address({ diff: 'src/main.rs' });
  assert.ok(browser.diff.loading);
  await address({});
  await release();
  assert.equal(browser.openDiff, null);
});

test('a folder that comes after another was asked for is not shown', async () => {
  await open({ tab: 'files' });
  assert.deepEqual([browser.entries.length, browser.root, browser.ready], [2, 'repo', true]);
  const release = hold('/api/files');
  browser.goTo('src');
  await pass(5);
  mac.answers['/api/files'] = () => ({ root: '/repo', entries: [] });
  assert.equal(browser.ready, false);
  browser.goTo('docs');
  await pass(5);
  await release();
  assert.deepEqual([browser.key, browser.entries.length], ['/docs', 0]);
});

test('names are searched once typing rests, and a folder ends the search', async () => {
  await open({ tab: 'files' });
  browser.searchFor('l');
  browser.searchFor('lib');
  assert.equal(mac.sent('/api/files').length, 1);
  await pass(200);
  assert.deepEqual([mac.sent('/api/files').length, browser.key, browser.entries.length], [2, '?lib', 1]);
  browser.goTo('');
  await pass(5);
  assert.deepEqual([browser.search, browser.key, went], ['', '/', []]);
});

test('outside the project the folders have their whole path, and the tab leads back', async () => {
  await open({ tab: 'files', dir: '/tmp' });
  browser.goTo('/tmp/shots');
  browser.switchTab('files');
  assert.deepEqual(went, ['files:/tmp/shots', 'files:']);
  browser.goTo('/tmp');
  browser.switchTab('changes');
  browser.switchTab('files');
  assert.deepEqual(went.slice(2), ['files:/tmp', 'changes:', 'files:'], 'nor is it resumed there');
});

test('a browser comes back to where it was left, or where there is something', async () => {
  await open({ tab: 'files', dir: 'src' });
  browser.openFile('/repo/src/lib.rs');
  browser.destroy();
  await open(resumeRoute('', `%${pane}`));
  assert.deepEqual([place(route), browser.memory.file], ['files:src', '/repo/src/lib.rs']);
  browser.destroy();
  // The folder is gone.
  const answer = mac.answers['/api/files']!;
  mac.answers['/api/files'] = (body, query) => (query.get('dir') ? new Refusal(404, 'gone') : answer(body, query));
  await open(resumeRoute('', `%${pane}`));
  assert.deepEqual([went.at(-1), browser.error], ['files: instead', '']);
  browser.goTo('src');
  await pass(5);
  assert.equal(browser.error, 'gone', 'who asks for it is told');
  browser.destroy();
  mac.answers['/api/git-status'] = () => ({ is_repo: true, branch: 'main', files: [] });
  drawerMemory('', `%${pane}`).tab = 'changes';
  drawerMemory('', `%${pane}`).dir = '';
  await open(resumeRoute('', `%${pane}`));
  assert.equal(went.at(-1), 'files: instead', 'nothing has changed');
});
