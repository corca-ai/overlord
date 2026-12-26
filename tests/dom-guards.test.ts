// Who gets Escape when several layers lie over each other.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import './page/browser';
import { onEscapeCapture } from '../web/src/dom-guards';

const press = (key: string): boolean =>
  document.body.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));

test('Escape closes what opened last, and only that', () => {
  const closed: string[] = [];
  const layer = (name: string, takes = true): (() => void) =>
    onEscapeCapture((e) => {
      closed.push(name);
      if (takes) e.preventDefault();
    });
  const below = layer('panel'),
    above = layer('menu');
  press('a');
  press('Escape');
  assert.deepEqual(closed, ['menu']);
  above();
  const declines = layer('quota', false);
  press('Escape');
  assert.deepEqual(closed, ['menu', 'quota', 'panel']);
  declines();
  below();
  assert.equal(press('Escape'), true);
  assert.equal(closed.length, 3);
});
