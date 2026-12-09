import assert from 'node:assert/strict';
import test from 'node:test';
import { findPreviewerExtension, matchGlob, parseCapabilities } from '../web/src/extensions';

test('parseCapabilities strips secret field values while preserving configured flag', () => {
  const caps = parseCapabilities({
    api_version: 1,
    extensions: [
      {
        id: 'ntfy',
        kind: 'notifier',
        builtin: false,
        enabled: true,
        description: 'ntfy alerts',
        globs: [],
        entry: null,
        missing_requires: [],
        last_error: null,
        config: {
          topic_url: {
            spec: { type: 'string', secret: true, label: null },
            value: 'should-never-leak',
            configured: true,
          },
          prefix: { spec: { type: 'string', secret: false, label: 'Prefix' }, value: '[ol]', configured: true },
        },
      },
      { id: 'bad', kind: 'invalid-kind' },
    ],
  });
  assert.equal(caps.api_version, 1);
  assert.equal(caps.extensions.length, 1);
  assert.equal(caps.extensions[0]?.config['topic_url']?.value, null);
  assert.equal(caps.extensions[0]?.config['topic_url']?.configured, true);
  assert.equal(caps.extensions[0]?.config['prefix']?.value, '[ol]');
});

test('matchGlob and findPreviewerExtension match enabled previewers only', () => {
  assert.equal(matchGlob('*.csv', 'data/report.CSV'), true);
  assert.equal(matchGlob('*.csv', 'data/report.tsv'), false);
  assert.equal(matchGlob('logs/*.log', 'logs/app.log'), true);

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
