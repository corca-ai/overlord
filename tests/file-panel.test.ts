import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/svelte-loader';
import { FakeHost, session } from './page/host';

const { FilePanel } = await import('../web/src/file-panel.svelte.ts');
const { KnownFiles } = await import('../web/src/file-links.svelte.ts');

afterEach(() => {
  FakeHost.all.clear();
});

/** A panel over the pane `%1` of a host that has the one file `/repo/a.txt`. */
function start(): { host: FakeHost; panel: InstanceType<typeof FilePanel>; addresses: unknown[] } {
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
    error: (message) => assert.fail(message),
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
