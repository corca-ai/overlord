import test from 'node:test';
import assert from 'node:assert/strict';
import {
  coverageDetails,
  distanceDetails,
  fontSizeDetails,
  gridDetails,
  headingDetails,
  oklabDistance,
  overflowDetails,
  parseOklch,
  rowDetails,
  type Box,
} from '../web/src/design-checks';

const box = (label: string, left: number, right: number, top = 0): Box => ({ label, left, right, top });

test('coverage reports missing, unknown, and duplicate areas', () => {
  assert.deepEqual(coverageDetails(['a', 'b'], ['a', 'b']), []);
  assert.equal(coverageDetails(['a', 'b'], ['a', 'a', 'c']).length, 3);
});

test('figures may span modules but must start and end on their edges', () => {
  const columns = [box('1', 0, 390), box('2', 414, 804)];
  assert.deepEqual(gridDetails(columns, [box('one', 414, 804), box('both', 0.5, 804)]), []);
  assert.equal(gridDetails(columns, [box('short', 0, 780)]).length, 1);
});

test('specimens in one row share a top edge', () => {
  const pair = (label: string, figureTop: number, frameTop: number) => ({
    figure: box(label, 0, 1, figureTop),
    frame: box(label, 0, 1, frameTop),
  });
  assert.deepEqual(rowDetails([pair('a', 0, 72), pair('b', 0, 72), pair('c', 600, 700)]), []);
  assert.equal(rowDetails([pair('a', 0, 72), pair('b', 0, 96)]).length, 1);
});

test('overflow is reported on either side beyond the tolerance', () => {
  const scope = box('stage', 0, 390);
  assert.deepEqual(overflowDetails(scope, [box('fits', 0, 391)]), []);
  assert.equal(overflowDetails(scope, [box('left', -5, 100), box('right', 0, 400)]).length, 2);
});

test('OKLab distance combines lightness, chroma, and hue', () => {
  const lab = (value: string) => parseOklch(value) ?? assert.fail(value);
  assert.ok(Math.abs(oklabDistance(lab('oklch(0.2 0 0)'), lab('oklch(0.25 0 180)')) - 0.05) < 1e-9);
  assert.ok(Math.abs(oklabDistance(lab('oklch(0.7 0.1 0)'), lab('oklch(0.7 0.1 180)')) - 0.2) < 1e-9);
  assert.equal(parseOklch('oklch(0.2 0 0 / 0.5)'), null);
  assert.deepEqual(parseOklch('oklch(0.2 0.004 none)'), [0.2, 0, 0]);
});

test('tokens closer than their group allows are reported once per pair', () => {
  const tokens = [
    { name: '--a', spec: 'oklch(0.2 0 0)' },
    { name: '--b', spec: 'oklch(0.21 0 0)' },
    { name: '--c', spec: 'oklch(0.4 0 0)' },
  ];
  assert.deepEqual(distanceDetails(tokens, 0.02), ['--a and --b are 0.010 apart, need 0.02']);
});

test('micro labels have their own, lower size floor', () => {
  const sizes = [
    { label: 'text', px: 10, micro: false },
    { label: 'mark', px: 7, micro: true },
  ];
  assert.deepEqual(fontSizeDetails(sizes), []);
  assert.equal(fontSizeDetails(sizes.map((s) => ({ ...s, micro: false }))).length, 1);
});

test('a deeper heading must not outsize a shallower one', () => {
  const h = (level: number, px: number) => ({ label: 'x', level, px });
  assert.deepEqual(headingDetails([h(1, 24), h(2, 16), h(3, 16)]), []);
  assert.equal(headingDetails([h(2, 14), h(3, 16)]).length, 1);
});
