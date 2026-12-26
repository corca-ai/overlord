import assert from 'node:assert/strict';
import test from 'node:test';
import {
  findPreviewerExtension,
  linkedPaths,
  matchGlob,
  parseCapabilities,
  parsePreviewerMessage,
  previewerFrameUrl,
  resolveSafeOpenPath,
} from '../web/src/extensions';

test('parseCapabilities strips secret values and skips malformed entries without throwing', () => {
  const caps = parseCapabilities({
    api_version: 1,
    extensions: [
      null,
      42,
      { id: 'bad', kind: 'invalid-kind' },
      {
        id: 'ntfy',
        kind: 'notifier',
        builtin: false,
        enabled: true,
        description: 'ntfy alerts',
        command: './notify.sh',
        globs: [],
        entry: null,
        missing_requires: [],
        last_error: null,
        config: {
          bad_field: 'not-an-object',
          topic_url: {
            spec: { type: 'string', secret: true, label: null },
            value: 'should-never-leak',
            configured: true,
          },
          prefix: { spec: { type: 'string', secret: false, label: 'Prefix' }, value: '[ol]', configured: true },
        },
      },
    ],
  });
  assert.equal(caps.api_version, 1);
  assert.equal(caps.extensions.length, 1);
  assert.equal(caps.extensions[0]?.command, './notify.sh');
  assert.equal(caps.extensions[0]?.config['topic_url']?.value, null);
  assert.equal(caps.extensions[0]?.config['topic_url']?.configured, true);
  assert.equal(caps.extensions[0]?.config['prefix']?.value, '[ol]');
  assert.equal(caps.extensions[0]?.config['bad_field'], undefined);
});

test('matchGlob enforces segment boundaries, metacharacters, and linear-time ReDoS safety', () => {
  assert.equal(matchGlob('*.csv', 'data/report.CSV'), true);
  assert.equal(matchGlob('*.csv', 'data/report.tsv'), false);
  assert.equal(matchGlob('logs/*.log', 'logs/app.log'), true);
  assert.equal(matchGlob('logs/*.log', 'logs/nested/app.log'), false);
  assert.equal(matchGlob('logs/*.log', '/repo/logs/app.log'), true);
  assert.equal(matchGlob('/logs/*.log', '/repo/logs/app.log'), false);
  assert.equal(matchGlob('logs/*.log', 'app.log'), false);
  assert.equal(matchGlob('file(1).[0-9].txt', 'file(1).[0-9].txt'), true);
  assert.equal(matchGlob('file(1).[0-9].txt', 'file(1).5.txt'), false);

  const adversarial = `${'*a'.repeat(30)}b`;
  const started = performance.now();
  assert.equal(matchGlob(adversarial, 'a'.repeat(60)), false);
  assert.ok(performance.now() - started < 50);

  const caps = parseCapabilities({
    api_version: 1,
    extensions: [
      { id: 'disabled-csv', kind: 'previewer', builtin: false, enabled: false, entry: 'index.html', globs: ['*.csv'] },
      { id: 'csv-view', kind: 'previewer', builtin: false, enabled: true, entry: 'index.html', globs: ['*.csv'] },
    ],
  });
  assert.equal(findPreviewerExtension(caps, 'a/b/out.csv')?.id, 'csv-view');
  assert.equal(findPreviewerExtension(caps, 'a/b/out.md'), null);
});

test('previewerFrameUrl builds safe encoded URLs and rejects traversal or dotfiles', () => {
  const caps = parseCapabilities({
    api_version: 1,
    extensions: [
      { id: 'csv-view', kind: 'previewer', builtin: false, enabled: true, entry: 'dist/index.html', globs: ['*.csv'] },
      { id: 'bad-trav', kind: 'previewer', builtin: false, enabled: true, entry: '../secret.html', globs: ['*.csv'] },
      { id: 'bad-dot', kind: 'previewer', builtin: false, enabled: true, entry: '.env', globs: ['*.csv'] },
      { id: 'off', kind: 'previewer', builtin: false, enabled: false, entry: 'index.html', globs: ['*.csv'] },
    ],
  });
  assert.equal(
    previewerFrameUrl('https://host-a.ts.net/', caps.extensions[0]!),
    'https://host-a.ts.net/ext/csv-view/dist/index.html',
  );
  assert.equal(previewerFrameUrl('', caps.extensions[0]!), '/ext/csv-view/dist/index.html');
  assert.equal(previewerFrameUrl('', { ...caps.extensions[0]!, id: '../evil' }), null);
  assert.equal(previewerFrameUrl('', caps.extensions[1]!), null);
  assert.equal(previewerFrameUrl('', caps.extensions[2]!), null);
  assert.equal(previewerFrameUrl('', caps.extensions[3]!), null);
});

test('resolveSafeOpenPath resolves relative paths and confines to cwd', () => {
  assert.equal(
    resolveSafeOpenPath('sibling.csv', '/work/proj/data/a.csv', '/work/proj'),
    '/work/proj/data/sibling.csv',
  );
  assert.equal(resolveSafeOpenPath('../other.csv', '/work/proj/data/a.csv', '/work/proj'), '/work/proj/other.csv');
  assert.equal(
    resolveSafeOpenPath('/work/proj/sub/b.csv', '/work/proj/data/a.csv', '/work/proj'),
    '/work/proj/sub/b.csv',
  );
  assert.equal(resolveSafeOpenPath('../../etc/passwd', '/work/proj/data/a.csv', '/work/proj'), null);
  assert.equal(resolveSafeOpenPath('/etc/passwd', '/work/proj/data/a.csv', '/work/proj'), null);
  assert.equal(resolveSafeOpenPath('~/.ssh/id_rsa', '/work/proj/data/a.csv', '/work/proj'), null);
  assert.equal(resolveSafeOpenPath('', '/work/proj/data/a.csv', '/work/proj'), null);
});

test('linkedPaths looks beside the document before the working directory', () => {
  const doc = '/work/other/docs/Report.md',
    cwd = '/work/proj';
  // A document outside the working directory: its own images come first, the project's second.
  assert.deepEqual(linkedPaths('img/a.svg', doc, cwd, true), ['/work/other/docs/img/a.svg', '/work/proj/img/a.svg']);
  assert.deepEqual(linkedPaths('img/a.svg', doc, cwd), ['/work/other/docs/img/a.svg']);
  assert.deepEqual(linkedPaths('img/a.svg', '/work/proj/docs/x.md', '/work/proj/', true), [
    '/work/proj/docs/img/a.svg',
    '/work/proj/img/a.svg',
  ]);
  // The same file twice is one candidate, and a path already resolved stays as it is.
  assert.deepEqual(linkedPaths('a.svg', '/work/proj/x.md', cwd, true), ['/work/proj/a.svg']);
  assert.deepEqual(linkedPaths('/work/other/docs/img/a.svg', doc, cwd, true), ['/work/other/docs/img/a.svg']);
  assert.deepEqual(linkedPaths('/work/proj/img/a.svg', doc, cwd), ['/work/proj/img/a.svg']);
});

test('linkedPaths names nothing outside both the working directory and the document directory', () => {
  const doc = '/work/other/docs/Report.md';
  assert.deepEqual(linkedPaths('../../secret.png', doc, '/work/proj', true), []);
  assert.deepEqual(linkedPaths('/etc/logo.png', doc, '/work/proj', true), []);
  assert.deepEqual(linkedPaths('~/logo.png', doc, '/work/proj', true), []);
});

test('parsePreviewerMessage accepts allowlisted messages and rejects invalid payloads', () => {
  assert.deepEqual(parsePreviewerMessage({ type: 'ready' }), { type: 'ready' });
  assert.deepEqual(parsePreviewerMessage({ type: 'copy', text: 'hello' }), { type: 'copy', text: 'hello' });
  assert.deepEqual(parsePreviewerMessage({ type: 'open-file', path: '/tmp/a.csv' }), {
    type: 'open-file',
    path: '/tmp/a.csv',
  });
  assert.deepEqual(parsePreviewerMessage({ type: 'resize', height: 480 }), { type: 'resize', height: 480 });

  assert.equal(parsePreviewerMessage(null), null);
  assert.equal(parsePreviewerMessage({ type: 'eval', code: 'alert(1)' }), null);
  assert.equal(parsePreviewerMessage({ type: 'copy', text: 123 }), null);
  assert.equal(parsePreviewerMessage({ type: 'open-file', path: '' }), null);
  assert.equal(parsePreviewerMessage({ type: 'resize', height: -5 }), null);
  assert.equal(parsePreviewerMessage({ type: 'resize', height: Number.NaN }), null);
});
