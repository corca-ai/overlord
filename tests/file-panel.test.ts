import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import { device } from './page/plain';
import { FakeHost, Refusal, session } from './page/host';

const { FilePanel } = await import('../web/src/file-panel.svelte.ts');
const { KnownFiles } = await import('../web/src/file-links.svelte.ts');

afterEach(() => {
  FakeHost.all.clear();
});

/** A panel over the pane `%1` of a host that has the one file `/repo/a.txt`. */
type Over = ConstructorParameters<typeof FilePanel>[1];
function start(
  error: (message: string) => void = (message) => assert.fail(message),
  more: Partial<Over> = {},
): {
  host: FakeHost;
  panel: InstanceType<typeof FilePanel>;
  addresses: unknown[];
} {
  const host = new FakeHost('mac', '', [session('%1')]);
  let text = 'one';
  const info = { exists: true, path: '/repo/a.txt', kind: 'text', mime: 'text/plain', size: 3, previewable: true };
  host.answers['/api/file'] = (body, query) => {
    if (query.has('meta')) return info;
    if (!('content' in body)) return new Response(text, { headers: { ETag: `"${encodeURIComponent(text)}"` } });
    if (!body['force'] && body['expected_etag'] !== `"${text}"`)
      return Response.json({ error: 'changed', etag: `"${text}"` }, { status: 409 });
    text = String(body['content']);
    return { etag: `"${text}"`, size: text.length };
  };
  const url = (): string => '',
    pane = (): string => '%1',
    yes = (): boolean => true,
    addresses: unknown[] = [];
  const panel = new FilePanel(new KnownFiles(url, pane), {
    url,
    pane,
    session: () => null,
    front: yes,
    mounted: yes,
    covered: () => false,
    textarea: () => undefined,
    leaving: () => {},
    onfile: (file) => addresses.push(file?.path ?? null),
    ondrawer: () => {},
    error,
    ...more,
  });
  return { host, panel, addresses };
}

async function loaded(panel: InstanceType<typeof FilePanel>): Promise<void> {
  for (let i = 0; panel.shown?.status !== 'ready' && i < 200; i++) await new Promise((r) => setTimeout(r, 5));
  assert.equal(panel.shown?.status, 'ready');
}

test('a file can be saved again and again, each time over what was saved last', async () => {
  const { panel, addresses } = start();
  assert.equal(await panel.openProjectFile('a.txt'), true);
  await loaded(panel);
  assert.deepEqual([panel.shown?.text, panel.shown?.etag], ['one', '"one"']);
  for (const text of ['two', 'three']) {
    const saved = await panel.save('/repo/a.txt', text, panel.shown?.etag);
    assert.equal(saved.ok, true);
    assert.deepEqual([panel.shown?.text, panel.shown?.etag], [text, `"${text}"`]);
  }
  panel.close();
  assert.deepEqual(addresses, ['/repo/a.txt', null]);
});

test('a file somebody else changed is not overwritten unasked', async () => {
  const { panel, host } = start();
  await panel.openProjectFile('a.txt');
  await loaded(panel);
  const write = host.answers['/api/file']!;
  write({ content: 'theirs', force: true }, new URLSearchParams());
  const refused = await panel.save('/repo/a.txt', 'mine', panel.shown?.etag);
  assert.deepEqual(refused, { ok: false, conflict: true, etag: '"theirs"' });
  assert.equal(panel.shown?.text, 'one', 'what is shown stays');
  assert.equal((await panel.reload('/repo/a.txt')).text, 'theirs');
  assert.equal((await panel.save('/repo/a.txt', 'mine', '"old"', true)).ok, true);
});

test('a save keeps the line endings and the mark a file began with, and refuses one it cannot keep', async () => {
  const { panel, host } = start();
  const write = host.answers['/api/file']!;
  write({ content: '\uFEFFa\r\nb\r\n', force: true }, new URLSearchParams());
  await panel.openProjectFile('a.txt');
  await loaded(panel);
  assert.equal(panel.shown?.text, 'a\nb\n');
  await panel.save('/repo/a.txt', 'a\nB\n', undefined, true);
  assert.equal(host.sent('/api/file').at(-1)?.['content'], '\uFEFFa\r\nB\r\n');
  write({ content: 'a\r\nb\n', force: true }, new URLSearchParams());
  await panel.reload('/repo/a.txt');
  assert.match(panel.shown?.detail ?? '', /mixed line endings, read-only/);
  await assert.rejects(panel.save('/repo/a.txt', 'x', undefined, true), /cannot be saved/);
});

test('a page that is read again gets the address and the download of now', async () => {
  const { panel, host } = start();
  let token = 'old';
  const answer = host.answers['/api/file']!;
  host.answers['/api/file'] = (body, query) =>
    query.has('meta')
      ? {
          exists: true,
          path: '/repo/a.html',
          kind: 'text',
          mime: 'text/html',
          size: 3,
          previewable: true,
          view_token: token,
        }
      : answer(body, query);
  await panel.openProjectFile('a.html');
  await loaded(panel);
  const { src } = panel.shown!;
  answer({ content: 'new', force: true }, new URLSearchParams());
  token = 'new';
  await panel.reload('/repo/a.html');
  assert.match(panel.shown?.tabUrl ?? '', /\/new\//);
  assert.equal(panel.shown?.src, src, 'still the same opened file');
  assert.ok(panel.shown?.fresh && panel.shown.fresh !== src);
  assert.equal(await panel.shown?.blob?.text(), 'new');
});

test('a file that is opened again while it is being saved still loads', async () => {
  const { panel, host } = start();
  await panel.openProjectFile('a.txt');
  await loaded(panel);
  const answer = host.answers['/api/file']!;
  let opened = (): void => {};
  const opening = new Promise<void>((resolve) => (opened = resolve));
  let saving: Promise<unknown> = Promise.resolve();
  // The save is answered once the file is being read again, and the reading after the save.
  host.answers['/api/file'] = async (body, query) => {
    if ('content' in body) await opening;
    else if (!query.has('meta')) {
      opened();
      await saving;
    }
    return answer(body, query);
  };
  saving = panel.save('/repo/a.txt', 'two', panel.shown?.etag);
  await panel.openProjectFile('a.txt');
  await saving;
  await loaded(panel);
  assert.equal(panel.shown?.text, 'two');
});

test('the address leads to another line of the open file without reading it again', async () => {
  const { panel, host } = start();
  const at = (line: number): void => panel.follow({ path: '/repo/a.txt', line, preview: false }, () => true);
  at(1);
  await loaded(panel);
  const asked = host.sent('/api/file').length;
  at(7);
  assert.equal(panel.shown?.line, 7);
  assert.equal(host.sent('/api/file').length, asked);
});

test('an address whose file cannot be looked up says why, and can be tried again', async () => {
  const errors: string[] = [];
  const { panel, host } = start((message) => errors.push(message));
  const answer = host.answers['/api/file']!;
  host.answers['/api/file'] = () => new Refusal(503, 'tmux did not answer');
  const follow = (): void => panel.follow({ path: '/repo/a.txt', line: 1, preview: false }, () => true);
  follow();
  for (let i = 0; !errors.length && i < 200; i++) await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(errors, ['tmux did not answer']);
  host.answers['/api/file'] = answer;
  follow();
  await loaded(panel);
});

/** A panel whose host answers where a file is only when the test says so. */
function slow(): ReturnType<typeof start> & { found: () => Promise<void> } {
  const started = start();
  const answer = started.host.answers['/api/file']!;
  let go = (): void => {};
  const held = new Promise<void>((resolve) => (go = resolve));
  started.host.answers['/api/file'] = async (body, query) => {
    if (query.has('meta')) await held;
    return answer(body, query);
  };
  const found = async (): Promise<void> => {
    go();
    await settled();
  };
  return { ...started, found };
}
const settled = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 10));

test('a file that is found after it was given up stays closed, and opens when asked for again', async () => {
  const { panel, addresses, found } = slow();
  const opening = panel.openProjectFile('a.txt');
  panel.forget();
  let wanted = true;
  const target = { path: '/repo/a.txt', line: 0, preview: false };
  panel.follow(target, () => wanted);
  wanted = false;
  panel.follow(null, () => wanted);
  await found();
  await opening;
  assert.deepEqual([panel.shown, addresses], [null, []]);
  panel.follow(target, () => true);
  await loaded(panel);
});

test('an address whose file is gone is left, and one by another path is put right', async () => {
  const { panel, host, addresses } = start();
  panel.follow({ path: '/link/a.txt', line: 0, preview: false }, () => true);
  await loaded(panel);
  assert.deepEqual(addresses, ['/repo/a.txt']);
  panel.follow({ path: '/repo/a.txt', line: 0, preview: false }, () => true);
  panel.follow(null, () => false);
  assert.equal(panel.shown, null);
  host.answers['/api/file'] = () => ({ exists: false });
  panel.follow({ path: '/repo/gone.txt', line: 0, preview: false }, () => true);
  await settled();
  assert.deepEqual([panel.shown, addresses.at(-1)], [null, null]);
});

test('a file the agent touched opens as what it changed, or as it is', async () => {
  const went: unknown[] = [];
  const { panel, host } = start(undefined, {
    session: () => session('%1', { branch: 'main' }) as never,
    ondrawer: (drawer) => went.push(drawer),
  });
  host.answers['/api/git-status'] = () => ({
    is_repo: true,
    files: [{ path: 'a.txt', abs: '/repo/a.txt', status: 'M' }],
  });
  host.answers['/api/git-diff'] = () => ({ path: 'a.txt', diff: '+new', abs: '/repo/a.txt' });
  // What was asked for since is not undone.
  await panel.openRecentFile('/repo/a.txt', (change) => {
    panel.forget();
    change();
  });
  assert.deepEqual(went, []);
  await panel.openRecentFile('/repo/a.txt');
  assert.deepEqual(went, [{ tab: 'changes', dir: '', diff: 'a.txt' }]);
  host.answers['/api/git-status'] = () => ({ is_repo: true, files: [] });
  host.answers['/api/git-diff'] = () => ({ diff: '' });
  await panel.openRecentFile('/repo/a.txt');
  await settled();
  assert.equal(panel.shown?.path, '/repo/a.txt');
});

test('the keyboard may go once a file is read, not while it is on its way to be written in', async () => {
  const { panel } = start();
  assert.equal(panel.read, false, 'there is no file');
  device.touch = true;
  try {
    await panel.openProjectFile('a.txt');
    assert.deepEqual([panel.shown?.status, panel.preview, panel.read], ['loading', true, true]);
    await panel.openProjectFile('a.txt', false);
    assert.equal(panel.read, false);
    await loaded(panel);
    assert.equal(panel.read, true);
    panel.editing = true;
    assert.equal(panel.read, false);
  } finally {
    device.touch = false;
  }
});
