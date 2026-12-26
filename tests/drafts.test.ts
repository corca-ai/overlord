import assert from 'node:assert/strict';
import { test } from 'node:test';
import './page/browser';
import { dropDraft, keepDraft } from '../web/src/drafts';

const NAME = 'overlord-draft:|/a.txt';
const kept = (): unknown => (JSON.parse(localStorage.getItem(NAME) ?? '{}') as { text?: string }).text;
const type = (text: string): void => {
  keepDraft('', '/a.txt', { text, etag: '"1"' });
  // As when a phone puts the page away.
  window.dispatchEvent(new Event('pagehide'));
};

test('an earlier draft stays on the device when the new one has no room there', (t) => {
  t.after(() => dropDraft('', '/a.txt'));
  type('short');
  assert.equal(kept(), 'short');
  type('x'.repeat(1_000_001));
  assert.equal(kept(), 'short');
  const real = localStorage;
  let full = true;
  const setItem = (name: string, value: string): void => {
    if (full) {
      full = false;
      throw new Error('QuotaExceededError');
    }
    real.setItem(name, value);
  };
  const get = (_: Storage, name: string): unknown => {
    const value: unknown = Reflect.get(real, name);
    return name === 'setItem' ? setItem : typeof value === 'function' ? value.bind(real) : value;
  };
  Object.defineProperty(globalThis, 'localStorage', { value: new Proxy(real, { get }), configurable: true });
  t.after(() => Object.defineProperty(globalThis, 'localStorage', { value: real, configurable: true }));
  type('longer');
  assert.equal(kept(), 'short');
  type('longer');
  assert.equal(kept(), 'longer');
});

test('a draft kept again does not push another one out to make room beside its own old copy', (t) => {
  t.after(() => ['/a.txt', '/b.txt'].forEach((path) => dropDraft('', path)));
  keepDraft('', '/b.txt', { text: 'b'.repeat(300_000), etag: '"1"' });
  for (const text of ['x', 'y']) type(text.repeat(600_000));
  assert.ok(localStorage.getItem('overlord-draft:|/b.txt'));
});
