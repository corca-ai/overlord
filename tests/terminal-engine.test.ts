import assert from 'node:assert/strict';
import { test } from 'node:test';
import './page/browser';
import './page/host';

test('the terminal engine is asked for again when the connection was gone for a moment', async (t) => {
  const { loadEngine } = await import('../web/src/terminal-engine');
  const network = globalThis.fetch;
  let asked = 0;
  t.mock.method(console, 'warn', () => undefined);
  t.mock.method(globalThis, 'fetch', (input: string) =>
    ++asked === 1 ? Promise.reject(new TypeError('Load failed')) : network(input),
  );
  const engine = await loadEngine();
  assert.equal(asked, 2);
  assert.ok(engine.createTerminal(10, 5));
});
