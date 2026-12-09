import assert from 'node:assert/strict';
import { test } from 'node:test';
import { buildArcGeometry, detectSwipeUpHand, evaluateArcPointer, followArcPointer } from '../web/src/vkb-arc-menu';

test('detectSwipeUpHand requires minimum distance and upward cone (60-120 deg)', () => {
  assert.equal(detectSwipeUpHand(0, -10, 200, 390), null);
  assert.equal(detectSwipeUpHand(30, -5, 200, 390), null);
  assert.equal(detectSwipeUpHand(-30, -5, 200, 390), null);
  assert.equal(detectSwipeUpHand(0, 24, 200, 390), null);
});

test('detectSwipeUpHand picks left or right thumb by viewport midpoint', () => {
  const left = detectSwipeUpHand(2, -24, 150, 390);
  assert.ok(left !== null);
  assert.equal(left.hand, 'left');

  const right = detectSwipeUpHand(-2, -24, 240, 390);
  assert.ok(right !== null);
  assert.equal(right.hand, 'right');
});

test('buildArcGeometry clamps theta, produces 4 ordered items, and aligns labels', () => {
  const geo = buildArcGeometry({ x: 220, y: 500 }, Math.PI / 2, 'right', 390);
  assert.equal(geo.hand, 'right');
  assert.equal(geo.dir, 1);
  assert.equal(geo.items.length, 4);
  assert.deepEqual(
    geo.items.map((it) => it.item.id),
    ['voice', 'settings', 'files', 'reload'],
  );
  const [first, second, third, fourth] = geo.items;
  assert.ok(first && second && third && fourth);
  assert.ok(first.y > second.y);
  assert.ok(second.y > third.y);
  assert.ok(third.y > fourth.y);
});

test('evaluateArcPointer selects nearest item along arc and detects out-of-track', () => {
  const geo = buildArcGeometry({ x: 220, y: 500 }, Math.PI / 2, 'right', 390);
  const startEval = evaluateArcPointer(geo, geo.start.x, geo.start.y);
  assert.equal(startEval.outOfTrack, false);
  assert.equal(startEval.activeIndex, -1);

  for (const item of geo.items) {
    const hit = evaluateArcPointer(geo, item.x, item.y);
    assert.equal(hit.outOfTrack, false);
    assert.equal(hit.activeIndex, item.index);
  }

  const far = evaluateArcPointer(geo, geo.start.x + 120, geo.start.y - 80);
  assert.equal(far.outOfTrack, true);
  assert.equal(far.activeIndex, -1);
});

test('followArcPointer ignores short or downward drags and gently tilts toward pointer', () => {
  const geo = buildArcGeometry({ x: 220, y: 500 }, Math.PI / 2, 'right', 390);
  assert.equal(followArcPointer(geo, 220, 490, 390), geo);
  assert.equal(followArcPointer(geo, 220, 540, 390), geo);

  const tilted = followArcPointer(geo, 195, 360, 390);
  assert.notEqual(tilted.theta, geo.theta);
  assert.ok(Math.abs(tilted.theta - geo.theta) < 0.25);
});
