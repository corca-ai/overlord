import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  buildPaintFrame,
  computeLinkMenuPosition,
  detailNotice,
  httpFileError,
  isViewportSettled,
  samePaintFrame,
  shouldWaitForResize,
} from '../web/src/detail-logic';
import type { Snapshot } from '../web/src/protocol';

function makeSnapshot(overrides: Partial<Snapshot> = {}): Snapshot {
  return {
    pane: '%1',
    text: 'hello',
    width: 80,
    height: 24,
    mouse: false,
    mode: '',
    cursor: { x: 5, y: 2, visible: true },
    ...overrides,
  };
}

test('buildPaintFrame and samePaintFrame compare all frame dimensions and cursor fields', () => {
  const opts = { wrap: true, fit: true, fontSize: 12, lineHeight: 1.2, cw: 800, ch: 600, dpr: 2 };
  const a = buildPaintFrame(makeSnapshot(), opts);
  const b = buildPaintFrame(makeSnapshot(), opts);

  assert.equal(samePaintFrame(null, a), false);
  assert.equal(samePaintFrame(a, b), true);
  assert.equal(samePaintFrame(a, { ...b, text: 'changed' }), false);
  assert.equal(samePaintFrame(a, { ...b, dpr: 1 }), false);
  assert.equal(samePaintFrame(a, { ...b, cx: 6 }), false);
  assert.equal(samePaintFrame(a, { ...b, cv: 0 }), false);

  const { cursor: _removed, ...snapNoCursor } = makeSnapshot();
  const noCursor = buildPaintFrame(snapNoCursor, opts);
  assert.equal(noCursor.cx, -1);
  assert.equal(noCursor.cy, -1);
  assert.equal(noCursor.cv, -1);
});

test('computeLinkMenuPosition places menu above link when room exists and below when near top', () => {
  assert.equal(computeLinkMenuPosition([], 0, { left: 0, top: 0, width: 400 }, 200), null);

  const above = computeLinkMenuPosition([{ top: 120, height: 18 }], 10, { left: 20, top: 0, width: 500 }, 270);
  assert.deepEqual(above, { left: 250, top: 124, below: false });

  const below = computeLinkMenuPosition(
    [
      { top: 20, height: 16 },
      { top: 36, height: 16 },
    ],
    10,
    { left: 0, top: 0, width: 400 },
    10,
  );
  assert.deepEqual(below, { left: 156, top: 68, below: true });

  const rightClamped = computeLinkMenuPosition([{ top: 100, height: 16 }], 0, { left: 0, top: 0, width: 400 }, 395);
  assert.deepEqual(rightClamped, { left: 244, top: 94, below: false });
});

test('httpFileError maps 404, 413, and generic HTTP codes', () => {
  assert.equal(httpFileError(404), 'File not found');
  assert.equal(httpFileError(413), 'Too large to preview');
  assert.equal(httpFileError(500), 'HTTP 500');
  assert.equal(httpFileError(403), 'HTTP 403');
});

test('isViewportSettled checks resize mode, polling status, and snapshot dimensions', () => {
  assert.equal(isViewportSettled({ resize: false, status: 'live', snapW: 80, snapH: 24, cols: 100, rows: 30 }), true);
  assert.equal(isViewportSettled({ resize: true, status: 'polling', snapW: 80, snapH: 24, cols: 100, rows: 30 }), true);
  assert.equal(isViewportSettled({ resize: true, status: 'live', snapW: 80, snapH: 24, cols: 100, rows: 30 }), false);
  assert.equal(isViewportSettled({ resize: true, status: 'live', snapW: 100, snapH: 30, cols: 100, rows: 30 }), true);
});

test('shouldWaitForResize and detailNotice cover resize gating and notice priority', () => {
  assert.equal(
    shouldWaitForResize({
      resize: true,
      status: 'live',
      preview: false,
      revealed: false,
      promoting: false,
      snapW: 80,
      snapH: 24,
      cols: 100,
      rows: 30,
    }),
    true,
  );
  assert.equal(
    shouldWaitForResize({
      resize: true,
      status: 'live',
      preview: true,
      revealed: true,
      promoting: false,
      snapW: 80,
      snapH: 24,
      cols: 100,
      rows: 30,
    }),
    false,
  );
  assert.equal(
    shouldWaitForResize({
      resize: true,
      status: 'polling',
      preview: false,
      revealed: false,
      promoting: true,
      snapW: 80,
      snapH: 24,
      cols: 100,
      rows: 30,
    }),
    false,
  );

  assert.equal(detailNotice('offline', 'mac', 3, 'err'), 'offline');
  assert.equal(detailNotice('', 'mac', 3, 'err'), 'mac: Reconnecting… (3 buffered)');
  assert.equal(detailNotice('', 'mac', 0, 'boom'), 'mac: boom');
  assert.equal(detailNotice('', 'mac', 0, ''), '');
});
