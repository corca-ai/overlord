import assert from 'node:assert/strict';
import test from 'node:test';
import { findPreviewerExtension, matchGlob, parseCapabilities } from '../web/src/extensions';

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
