import assert from 'node:assert/strict';
import { test } from 'node:test';
import { diffLineClass, parentDir, parseFileEntries, parseGitFiles } from '../web/src/file-drawer';

test('parseGitFiles handles non-arrays, defaults, and valid records', () => {
  assert.deepEqual(parseGitFiles(null), []);
  assert.deepEqual(parseGitFiles('nope'), []);
  assert.deepEqual(
    parseGitFiles([
      { path: 'src/app.ts', abs: '/repo/src/app.ts', status: 'A', previewable: true },
      { path: 'bin/data' },
    ]),
    [
      { path: 'src/app.ts', abs: '/repo/src/app.ts', status: 'A', previewable: true },
      { path: 'bin/data', abs: '', status: 'M', previewable: false },
    ],
  );
});

test('parseFileEntries handles non-arrays, defaults, and valid records', () => {
  assert.deepEqual(parseFileEntries(undefined), []);
  assert.deepEqual(parseFileEntries({}), []);
  assert.deepEqual(
    parseFileEntries([
      { name: 'src', rel: 'src', path: '/repo/src', is_dir: true, previewable: false },
      { name: 'README.md', rel: 'README.md', path: '/repo/README.md', is_dir: false, previewable: true },
      {},
    ]),
    [
      { name: 'src', rel: 'src', path: '/repo/src', is_dir: true, previewable: false },
      { name: 'README.md', rel: 'README.md', path: '/repo/README.md', is_dir: false, previewable: true },
      { name: '', rel: '', path: '', is_dir: false, previewable: false },
    ],
  );
});

test('parentDir returns parent path or empty string at root', () => {
  assert.equal(parentDir(''), '');
  assert.equal(parentDir('src'), '');
  assert.equal(parentDir('src/web'), 'src');
  assert.equal(parentDir('a/b/c'), 'a/b');
});

test('diffLineClass classifies hunk, meta, add, del, and context lines', () => {
  assert.equal(diffLineClass('@@ -1,3 +1,4 @@'), 'hunk');
  assert.equal(diffLineClass('+++ b/file.ts'), 'meta');
  assert.equal(diffLineClass('--- a/file.ts'), 'meta');
  assert.equal(diffLineClass('+added line'), 'add');
  assert.equal(diffLineClass('-removed line'), 'del');
  assert.equal(diffLineClass(' unchanged'), '');
  assert.equal(diffLineClass(''), '');
});
