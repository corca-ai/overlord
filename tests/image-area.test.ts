import assert from 'node:assert/strict';
import { test } from 'node:test';
import { copySize, dragArea, middleArea, placement, type Area } from '../web/src/image-area';
import { FIT } from '../web/src/zoom';

const image = { width: 1000, height: 500 };
const start: Area = { x: 100, y: 100, width: 200, height: 100 };
const drag = (grip: Parameters<typeof dragArea>[1], dx: number, dy: number): Area =>
  dragArea(
    start,
    grip,
    [
      { x: 0, y: 0 },
      { x: dx, y: dy },
    ],
    image,
  );

test('an area is placed where the image is, however magnified', () => {
  const frame = { width: 400, height: 300 },
    laid = { width: 400, height: 200 };
  assert.deepEqual(placement(frame, laid, image, FIT), { left: 0, top: 50, scale: 0.4 });
  assert.deepEqual(placement(frame, laid, image, { scale: 2, x: 30, y: -10 }), { left: -170, top: -60, scale: 0.8 });
});

test('a handle moves the edges it names, and past the other side turns the area over', () => {
  assert.deepEqual(drag('e', 50, 50), { ...start, width: 250 });
  assert.deepEqual(drag('n', 50, -50), { ...start, y: 50, height: 150 });
  assert.deepEqual(drag('nw', 10, 20), { x: 110, y: 120, width: 190, height: 80 });
  assert.deepEqual(drag('w', 260, 0), { ...start, x: 300, width: 60 });
});

test('an area stays inside the image and is never empty', () => {
  assert.deepEqual(drag('move', 9999, -9999), { ...start, x: 800, y: 0 });
  assert.deepEqual(drag('se', 9999, 9999), { x: 100, y: 100, width: 900, height: 400 });
  assert.deepEqual(drag('e', -200, 0), { ...start, width: 1 });
  const corner = [
    { x: 2000, y: 900 },
    { x: 3000, y: 950 },
  ] as const;
  assert.deepEqual(dragArea(start, 'draw', corner, image), { x: 999, y: 499, width: 1, height: 1 });
});

test('the first area for a finger is within what is seen', () => {
  const frame = { width: 400, height: 300 };
  assert.deepEqual(middleArea(frame, { left: 0, top: 50, scale: 0.4 }, image), {
    x: 150,
    y: 75,
    width: 700,
    height: 350,
  });
  const seen = middleArea(frame, { left: -800, top: -200, scale: 2 }, image);
  assert.deepEqual(seen, { x: 430, y: 123, width: 140, height: 105 });
});

test('a copy has the pixels of the image, a drawing those of the screen, and a canvas can hold it', () => {
  assert.deepEqual(copySize({ width: 640, height: 480 }), { width: 640, height: 480 });
  assert.deepEqual(copySize({ width: 10, height: 20 }, 8), { width: 80, height: 160 });
  assert.deepEqual(copySize({ width: 100, height: 50 }, 0.5), { width: 100, height: 50 });
  assert.deepEqual(copySize({ width: 8192, height: 8192 }), { width: 4096, height: 4096 });
});
