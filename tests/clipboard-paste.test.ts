import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pasted, readClipboard } from '../web/src/clipboard-paste';

const picture = new File(['x'], 'shot.png', { type: 'image/png' });
const data = (text: string, files: File[]): DataTransfer => ({ getData: () => text, files }) as unknown as DataTransfer;

test('a paste is an image only where it is not text', () => {
  assert.equal(pasted(data('', [picture])), picture);
  assert.equal(pasted(data('shot.png', [picture])), picture, 'a file with its name');
  assert.equal(pasted(data('A1\tB1', [picture])), 'A1\tB1', 'cells with a picture of them');
  assert.equal(pasted(data('', [new File(['x'], 'a.zip', { type: 'application/zip' })])), '');
  assert.equal(pasted(null), '');
});

test('the clipboard is asked once, for text before an image', async () => {
  const png = new Blob(['x'], { type: 'image/png' });
  const words = new Blob(['words'], { type: 'text/plain' });
  let asked = 0;
  const hold = (...blobs: Blob[]): void => {
    const item = {
      types: blobs.map((b) => b.type),
      getType: (type: string) => Promise.resolve(blobs.find((b) => b.type === type)),
    };
    const read = (): Promise<unknown> => Promise.resolve([item]).finally(() => asked++);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { read } });
  };
  hold(png, words);
  assert.equal(await readClipboard(), 'words');
  hold(png);
  assert.equal(await readClipboard(), png);
  hold(new Blob(['<b>'], { type: 'text/html' }));
  assert.equal(await readClipboard(), '');
  assert.equal(asked, 3);
  const readText = (): Promise<string> => Promise.resolve('older browser');
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { readText } });
  assert.equal(await readClipboard(), 'older browser');
});
