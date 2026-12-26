import assert from 'node:assert/strict';
import { test } from 'node:test';
import { clippedFraction, cubeBlur, cubeEase, cubeTransform, visibleFraction } from '../web/src/swipe-motion';
import { terminalSwipe } from '../web/src/terminal-swipe';

function dispatchPointer(
  node: EventTarget,
  type: string,
  x: number,
  y = 100,
  pointerType = 'touch',
  pointerId = 1,
): Event {
  const e = new Event(type, { cancelable: true });
  Object.assign(e, { pointerId, clientX: x, clientY: y, pointerType });
  node.dispatchEvent(e);
  return e;
}

test('outgoing opacity follows the fraction still visible in either direction', () => {
  assert.equal(visibleFraction(0, 400), 1);
  assert.equal(visibleFraction(-100, 400), 0.75);
  assert.equal(visibleFraction(200, 400), 0.5);
  assert.equal(visibleFraction(-400, 400), 0);
  assert.equal(visibleFraction(500, 400), 0);
  assert.equal(visibleFraction(20, 0), 0);
});

test('adjacent cube faces meet at the same edge in both swipe directions', () => {
  assert.equal(cubeTransform(0, 400), 'translateZ(-200px) rotateY(0deg) translateZ(200px)');
  assert.equal(cubeTransform(-200, 400), 'translateZ(-200px) rotateY(-45deg) translateZ(200px)');
  assert.equal(cubeTransform(200, 400), 'translateZ(-200px) rotateY(45deg) translateZ(200px)');
  for (const direction of [-1, 1]) {
    for (const p of [0.1, 0.25, 0.5, 0.75, 0.9]) {
      const a = (-direction * p * Math.PI) / 2;
      const b = a + (direction * Math.PI) / 2;
      const r = 200;
      const edge = (angle: number, side: number): number[] => [
        r * Math.sin(angle) + side * r * Math.cos(angle),
        r * Math.cos(angle) - r - side * r * Math.sin(angle),
      ];
      const first = edge(a, direction);
      const second = edge(b, -direction);
      assert.ok(Math.abs(first[0]! - second[0]!) < 1e-9);
      assert.ok(Math.abs(first[1]! - second[1]!) < 1e-9);
    }
  }
  assert.equal(cubeTransform(-120, 400, true), 'translate3d(-120px,0,0)');
});

test('cube completion easing matches CSS ease-out and projected visibility is clipped', () => {
  assert.equal(cubeEase(0), 0);
  assert.equal(cubeEase(1), 1);
  assert.ok(Math.abs(cubeEase(0.5) - 0.684643) < 0.00001);
  assert.equal(clippedFraction(200, 500, 0, 400, 400), 0.5);
  assert.equal(clippedFraction(-200, 200, 0, 400, 400), 0.5);
  assert.equal(clippedFraction(0, 400, 0, 400, 400), 1);
  assert.equal(clippedFraction(401, 500, 0, 400, 400), 0);
});

test('depth blur is symmetric, grows with distance, and disappears at the front', () => {
  assert.equal(cubeBlur(0, 400), 0);
  assert.equal(cubeBlur(-200, 400), cubeBlur(200, 400));
  assert.ok(cubeBlur(100, 400) < cubeBlur(200, 400));
  assert.ok(cubeBlur(200, 400) < cubeBlur(400, 400));
  assert.ok(cubeBlur(400, 400) < 3);
  assert.equal(cubeBlur(2000, 2000), 3);
  assert.equal(cubeBlur(200, 400, true), 0);
  assert.equal(cubeBlur(20, 0), 0);
});

test('horizontal touch switches terminals, vertical scroll and short swipes do not', () => {
  const node = new EventTarget();
  const directions: number[] = [];
  let canceled = 0;
  const controller = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => {
      canceled++;
    },
    navigate: (d) => {
      directions.push(d);
    },
  });
  try {
    dispatchPointer(node, 'pointerdown', 200, 100);
    dispatchPointer(node, 'pointermove', 100, 105);
    dispatchPointer(node, 'pointerup', 80, 105);
    dispatchPointer(node, 'pointerdown', 100, 100);
    dispatchPointer(node, 'pointermove', 200, 105);
    dispatchPointer(node, 'pointerup', 220, 105);
    assert.deepEqual(directions, [1, -1]);
    assert.equal(canceled, 2);
    dispatchPointer(node, 'pointerdown', 100, 100);
    dispatchPointer(node, 'pointermove', 105, 200);
    dispatchPointer(node, 'pointerup', 105, 220);
    dispatchPointer(node, 'pointerdown', 100, 100);
    dispatchPointer(node, 'pointermove', 130, 100);
    dispatchPointer(node, 'pointerup', 135, 100);
    dispatchPointer(node, 'pointerdown', 100, 100, 'mouse');
    dispatchPointer(node, 'pointermove', 200, 100, 'mouse');
    dispatchPointer(node, 'pointerup', 220, 100, 'mouse');
    assert.deepEqual(directions, [1, -1]);
    dispatchPointer(node, 'pointerdown', 100, 100);
    dispatchPointer(node, 'pointermove', 200, 100);
    dispatchPointer(node, 'pointercancel', 200, 100);
    dispatchPointer(node, 'pointerup', 220, 100);
    assert.deepEqual(directions, [1, -1]);
  } finally {
    controller.destroy();
  }
});

test('swipe follows contact, resists the end of the list, and returns on cancellation', () => {
  const node = new EventTarget();
  const directions: number[] = [];
  const previews: { offset: number; dragging: boolean }[] = [];
  const controller = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => {},
    navigate: (d) => directions.push(d),
    canNavigate: (d) => d === 1,
    preview: (offset, dragging) => previews.push({ offset, dragging }),
  });
  try {
    dispatchPointer(node, 'pointerdown', 200);
    dispatchPointer(node, 'pointermove', 100);
    assert.deepEqual(previews.at(-1), { offset: -100, dragging: true });
    dispatchPointer(node, 'pointerup', 100);
    assert.deepEqual(directions, [1]);
    dispatchPointer(node, 'pointerdown', 100);
    dispatchPointer(node, 'pointermove', 200);
    assert.deepEqual(previews.at(-1), { offset: 20, dragging: true });
    dispatchPointer(node, 'pointerup', 200);
    assert.deepEqual(directions, [1]);
    assert.deepEqual(previews.at(-1), { offset: 0, dragging: false });
    dispatchPointer(node, 'pointerdown', 200);
    dispatchPointer(node, 'pointermove', 100);
    dispatchPointer(node, 'pointercancel', 100);
    assert.deepEqual(previews.at(-1), { offset: 0, dragging: false });
    dispatchPointer(node, 'pointerup', 100);
    assert.deepEqual(directions, [1]);
  } finally {
    controller.destroy();
  }
});

test('viewport-edge touches belong to browser history, without cube preview or preventing native history', () => {
  const node = Object.assign(new EventTarget(), { ownerDocument: { defaultView: { innerWidth: 393 } } });
  const directions: number[] = [];
  const previews: number[] = [];
  let remote = 0;
  const controller = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => {},
    navigate: (d) => directions.push(d),
    preview: (offset) => previews.push(offset),
  });
  for (const type of ['pointerdown', 'pointermove', 'pointerup'])
    node.addEventListener(type, () => {
      remote++;
    });
  try {
    for (const [start, end] of [
      [5, 150],
      [390, 240],
    ]) {
      for (const [type, x] of [
        ['pointerdown', start],
        ['pointermove', end],
        ['pointerup', end],
      ] as const) {
        assert.equal(
          dispatchPointer(node, type, x!).defaultPrevented,
          false,
          'native history gesture must keep its default behavior',
        );
      }
    }
    assert.deepEqual(directions, []);
    assert.deepEqual(previews, []);
    assert.equal(remote, 2, 'only the initial contact reaches the remote adapter; horizontal motion never does');
    dispatchPointer(node, 'pointerdown', 5);
    dispatchPointer(node, 'pointercancel', 100);
    assert.deepEqual(previews, [], 'browser cancellation must not start a return animation');
    dispatchPointer(node, 'pointerdown', 100);
    dispatchPointer(node, 'pointermove', 200);
    dispatchPointer(node, 'pointerup', 220);
    assert.deepEqual(directions, [-1], 'ordinary interior swipes still navigate');
  } finally {
    controller.destroy();
  }
});

test('ambiguous diagonal waits for intent, then stays on the selected axis', () => {
  const node = new EventTarget();
  const directions: number[] = [];
  const previews: number[] = [];
  const action = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => {},
    navigate: (d) => directions.push(d),
    preview: (n) => previews.push(n),
  });
  try {
    dispatchPointer(node, 'pointerdown', 100, 100, 'touch', 2);
    dispatchPointer(node, 'pointermove', 110, 110, 'touch', 2);
    assert.deepEqual(previews, []);
    dispatchPointer(node, 'pointermove', 120, 122, 'touch', 2);
    dispatchPointer(node, 'pointermove', 220, 125, 'touch', 2);
    dispatchPointer(node, 'pointerup', 220, 125, 'touch', 2);
    assert.deepEqual(directions, []);
    assert.deepEqual(previews, [], 'a steep/diagonal start stays scrolling');
    dispatchPointer(node, 'pointerdown', 220, 100, 'touch', 2);
    dispatchPointer(node, 'pointermove', 200, 103, 'touch', 2);
    dispatchPointer(node, 'pointermove', 120, 300, 'touch', 2);
    dispatchPointer(node, 'pointerup', 120, 300, 'touch', 2);
    assert.deepEqual(directions, [1], 'horizontal start remains horizontal even when it later curves down');
  } finally {
    action.destroy();
  }
});

test('an established remote drag is never stolen by terminal navigation', () => {
  const node = new EventTarget();
  const directions: number[] = [];
  let canceled = 0;
  const action = terminalSwipe(node as unknown as HTMLElement, {
    isDragging: () => true,
    cancel: () => {
      canceled++;
    },
    navigate: (d) => directions.push(d),
  });
  try {
    dispatchPointer(node, 'pointerdown', 200, 100, 'touch', 3);
    dispatchPointer(node, 'pointermove', 100, 100, 'touch', 3);
    dispatchPointer(node, 'pointerup', 80, 100, 'touch', 3);
    assert.deepEqual(directions, []);
    assert.equal(canceled, 0);
  } finally {
    action.destroy();
  }
});

test('WebKit (0,0) touch pointerup falls back to last seen X instead of inverting direction', () => {
  const node = new EventTarget();
  const directions: number[] = [];
  const controller = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => {},
    navigate: (d) => directions.push(d),
  });
  try {
    // Swipe right from 100 -> 200 (previous pane, direction -1), then WebKit fires pointerup at (0,0).
    dispatchPointer(node, 'pointerdown', 100, 100, 'touch', 4);
    dispatchPointer(node, 'pointermove', 200, 100, 'touch', 4);
    dispatchPointer(node, 'pointerup', 0, 0, 'touch', 4);
    assert.deepEqual(directions, [-1]);
  } finally {
    controller.destroy();
  }
});

test('a second finger that ends a swipe is no tap for the program behind', () => {
  const node = new EventTarget() as unknown as HTMLElement;
  const seen: number[] = [];
  Object.assign(node, { getBoundingClientRect: () => ({ left: 0, right: 400, top: 0, bottom: 800, width: 400 }) });
  terminalSwipe(node, { cancel: () => {}, navigate: () => {} });
  node.addEventListener('pointerdown', (e) => seen.push(e.pointerId));
  dispatchPointer(node, 'pointerdown', 200);
  dispatchPointer(node, 'pointermove', 160);
  dispatchPointer(node, 'pointermove', 140);
  dispatchPointer(node, 'pointerdown', 60, 100, 'touch', 2);
  assert.deepEqual(seen, [1]);
});
