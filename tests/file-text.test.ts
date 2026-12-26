import assert from 'node:assert/strict';
import { test } from 'node:test';
import { decodeFile, encodeFile } from '../web/src/file-text';

const bytes = (...parts: (string | number[])[]): Uint8Array<ArrayBuffer> =>
  Uint8Array.from(parts.flatMap((p) => (typeof p === 'string' ? [...new TextEncoder().encode(p)] : p)));
const BOM = [0xef, 0xbb, 0xbf];

test('a file that can be edited comes back byte for byte', () => {
  for (const file of [
    bytes(''),
    bytes('한글\nb\n'),
    bytes('a\r\nb\r\n'),
    bytes(BOM, 'a,b\r\n한,글'),
    bytes(BOM, 'a\n'),
    bytes(BOM, BOM, 'a'),
  ]) {
    const { text, format, locked } = decodeFile(file.buffer);
    assert.equal(locked, '');
    assert.ok(!text.includes('\r'), 'as an editor holds it');
    assert.deepEqual(new TextEncoder().encode(encodeFile(text, format)), file);
  }
  const edited = decodeFile(bytes(BOM, 'a\r\nb').buffer);
  assert.equal(encodeFile(edited.text + '\nc', edited.format), '\uFEFFa\r\nb\r\nc');
});

test('a file that would change where it was not edited is only shown', () => {
  const eucKr = bytes([0xc7, 0xd1, 0xb1, 0xdb], ',1\n');
  assert.equal(decodeFile(eucKr.buffer).locked, 'not UTF-8, read-only');
  assert.ok(decodeFile(eucKr.buffer).text.endsWith(',1\n'));
  for (const mixed of ['a\r\nb\n', 'a\rb\n', 'a\r\r\nb'])
    assert.equal(decodeFile(bytes(mixed).buffer).locked, 'mixed line endings, read-only', JSON.stringify(mixed));
});
