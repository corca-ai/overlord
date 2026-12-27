import assert from 'node:assert/strict';
import { test } from 'node:test';
import { pickDrop, simulateLayout, type DropRow, type LayoutWindow } from '../web/src/pane-drop';
import { parseSessions } from '../web/src/protocol';
import { groupProjects, loopNeighbor, selectionDirection, treeOrder } from '../web/src/tree-order';

test('desktop clicks rotate according to list order, with no rotation on initial or unchanged selection', () => {
  assert.equal(selectionDirection(0, 3), 1);
  assert.equal(selectionDirection(3, 0), -1);
  assert.equal(selectionDirection(2, 2), 0);
  assert.equal(selectionDirection(-1, 2), 0);
  assert.equal(selectionDirection(1, -1), 0);
});

test('terminal swipe order matches machine/session/window/pane tree order', () => {
  const peers = [
    { name: 'host-a', url: '' },
    { name: 'host-b', url: '' },
  ];
  const sessions = parseSessions({
    sessions: [
      ['z', '2', '1'],
      ['a', '10', '0'],
      ['a', '2', '3'],
      ['a', '2', '0'],
    ].map(([session, window, pane], i) => ({
      pane: `%${i}`,
      target: `${session}:${window}.${pane}`,
      tmux_session: session,
      window_index: window,
      pane_index: pane,
      agent: 'codex',
      cwd: '/',
      state: 'running',
    })),
  }).sessions;
  const rows = peers.flatMap((h) => sessions.map((s) => ({ h, s })));
  const order = treeOrder(rows, peers).map((r) => `${r.h.name} ${r.s.target}`);
  assert.deepEqual(order, [
    'host-a a:2.0',
    'host-a a:2.3',
    'host-a a:10.0',
    'host-a z:2.1',
    'host-b a:2.0',
    'host-b a:2.3',
    'host-b a:10.0',
    'host-b z:2.1',
  ]);
});

test('terminal navigation loops at either end and excludes a missing or sole item', () => {
  const panes = ['first', 'middle', 'last'];
  assert.equal(loopNeighbor(panes, 2, 1), 'first');
  assert.equal(loopNeighbor(panes, 0, -1), 'last');
  assert.equal(loopNeighbor(panes, 0, 1), 'middle');
  assert.equal(loopNeighbor(panes, 2, -1), 'middle');
  assert.equal(loopNeighbor(['a', 'b'], 1, 1), 'a');
  assert.equal(loopNeighbor(['a', 'b'], 0, -1), 'b');
  assert.equal(loopNeighbor([], 0, 1), undefined);
  assert.equal(loopNeighbor(['only'], 0, 1), undefined);
  assert.equal(loopNeighbor(panes, -1, 1), undefined);
});

test('actual placement controls tree and swipe order even when tmux retains the old pane numbers', () => {
  const h = { name: 'host-a', url: '' };
  const sessions = parseSessions({
    sessions: [
      { pane: '%0', target: 'a:0.0', agent: 'codex', cwd: '/', state: 'running', position: { top: 20, left: 0 } },
      { pane: '%1', target: 'a:0.1', agent: 'codex', cwd: '/', state: 'running', position: { top: 0, left: 40 } },
      { pane: '%2', target: 'a:0.2', agent: 'codex', cwd: '/', state: 'running', position: { top: 0, left: 0 } },
    ],
  }).sessions;
  assert.deepEqual(
    treeOrder(
      sessions.map((s) => ({ h, s })),
      [h],
    ).map((r) => r.s.pane),
    ['%2', '%1', '%0'],
  );
  assert.equal(sessions[0]?.paneIndex, '0', 'displayed tmux number is unchanged');
  assert.deepEqual(
    parseSessions(JSON.parse(JSON.stringify({ sessions }))).sessions,
    sessions,
    'offline cache preserves placement',
  );
  for (const position of [
    { top: -1, left: 0 },
    { top: 0, left: 1.5 },
    { top: '0', left: 0 },
  ]) {
    assert.throws(() =>
      parseSessions({
        sessions: [{ pane: '%0', target: 'a:0.0', agent: 'codex', cwd: '/', state: 'running', position }],
      }),
    );
  }
});

const viewport = { left: 0, top: 20, width: 393, height: 800 };
const source = { host: 'host-a', pane: '%0', window: 'a:0' };
// W0 (2 panes side-by-side: %0 left, %1 right, total height 68px) + W1 (1 pane: %2, height 34px)
const dropRows: DropRow[] = [
  {
    host: 'host-a',
    pane: '%0',
    window: 'a:0',
    label: '0.0',
    live: true,
    box: { left: 36, top: 705, width: 170, height: 58 },
    windowBox: { left: 6, top: 700, width: 381, height: 68 },
    joinRight: 0,
  },
  {
    host: 'host-a',
    pane: '%1',
    window: 'a:0',
    label: '0.1',
    live: true,
    box: { left: 210, top: 705, width: 170, height: 58 },
    windowBox: { left: 6, top: 700, width: 381, height: 68 },
    joinRight: 0,
  },
  {
    host: 'host-a',
    pane: '%2',
    window: 'a:1',
    label: '1.0',
    live: true,
    box: { left: 36, top: 773, width: 344, height: 24 },
    windowBox: { left: 6, top: 768, width: 381, height: 34 },
    joinRight: 0,
  },
];

test('2D schematic: window top/bottom edges reorder windows; middle inserts left/right of panes', () => {
  // Multi-pane W0: top/bottom edges break %0 out above/below W0; middle over %1 inserts left/right of %1.
  assert.equal(pickDrop(source, dropRows, viewport, 250, 704)?.mode, 'window-before');
  assert.equal(pickDrop(source, dropRows, viewport, 250, 764)?.mode, 'window-after');
  const leftOfP1 = pickDrop(source, dropRows, viewport, 230, 734)!;
  assert.equal(leftOfP1.mode, 'before');
  assert.equal(leftOfP1.insideWindow, true);
  assert.equal(leftOfP1.row.pane, '%1');
  const rightOfP1 = pickDrop(source, dropRows, viewport, 350, 734)!;
  assert.equal(rightOfP1.mode, 'after');
  assert.equal(rightOfP1.insideWindow, true);
  // Different window W1: top/bottom edges reorder windows; middle inserts left/right of %2 inside W1.
  assert.equal(pickDrop(source, dropRows, viewport, 200, 771)?.mode, 'window-before');
  assert.equal(pickDrop(source, dropRows, viewport, 200, 799)?.mode, 'window-after');
  const insideW1 = pickDrop(source, dropRows, viewport, 300, 785)!;
  assert.equal(insideW1.mode, 'after');
  assert.equal(insideW1.insideWindow, true);
  assert.equal(insideW1.row.pane, '%2');
});

test('a slight finger tremor preserves the highlighted insertion side; a deliberate crossing flips it', () => {
  // %1 box: left=210, width=170, midX=295
  const left = pickDrop(source, dropRows, viewport, 293, 734)!;
  assert.equal(left.mode, 'before');
  assert.equal(pickDrop(source, dropRows, viewport, 296, 734, left)?.mode, 'before');
  assert.equal(pickDrop(source, dropRows, viewport, 299, 734, left)?.mode, 'after');
});

test('source, offline/foreign machines and outside the visible list cannot accept a drop', () => {
  // Middle over source pane %0 itself returns null.
  assert.equal(pickDrop(source, dropRows, viewport, 120, 734), null);
  for (const change of [{ live: false }, { host: 'host-b' }]) {
    assert.equal(
      pickDrop(
        source,
        dropRows.map((r) => ({ ...r, ...change })),
        viewport,
        250,
        734,
      ),
      null,
    );
  }
  for (const [x, y] of [
    [-1, 734],
    [394, 734],
    [120, 19],
    [120, 820],
  ]) {
    assert.equal(pickDrop(source, dropRows, viewport, x!, y!), null);
  }
});

test('new-window drop zone breaks the source pane out into a new window on the same host', () => {
  const zone = { host: 'host-a', box: { left: 0, top: 802, width: 393, height: 32 } };
  const hit = pickDrop(source, dropRows, viewport, 120, 810, null, [zone]);
  assert.equal(hit?.mode, 'new-window');
  assert.equal(hit?.row.pane, source.pane);
  assert.equal(hit?.label, 'New window');
  assert.equal(hit?.insideWindow, false);
  assert.equal(pickDrop(source, dropRows, viewport, 120, 810, null, [{ host: 'host-b', box: zone.box }]), null);
});

test('simulateLayout previews live window and pane boxes while preserving total height', () => {
  const windows: LayoutWindow[] = [
    {
      key: 'a:0',
      index: '0',
      panes: [
        { pane: '%0', label: '0.0', agent: 'codex', proj: 'app' },
        { pane: '%1', label: '0.1', agent: 'claude', proj: 'web' },
      ],
    },
    { key: 'a:1', index: '1', panes: [{ pane: '%2', label: '1.0', agent: 'agy', proj: 'api' }] },
  ];
  // Moving %2 after %1 grows W0 to 3 panes (102px) and drops empty W1, keeping total height 102px.
  const intoW0 = simulateLayout(
    windows,
    '%2',
    { row: dropRows[1]!, mode: 'after', box: dropRows[1]!.box, label: '', insideWindow: true },
    34,
  );
  assert.equal(intoW0.windows.length, 1);
  assert.equal(intoW0.windows[0]!.heightPx, 102);
  assert.deepEqual(
    intoW0.panes.map((p) => p.pane),
    ['%0', '%1', '%2'],
  );
  // Moving %0 before W1 shrinks W0 to 1 pane (34px) and inserts a new 1-pane window before W1 (total still 102px).
  const beforeW1 = simulateLayout(
    windows,
    '%0',
    { row: dropRows[2]!, mode: 'window-before', box: dropRows[2]!.windowBox, label: '', insideWindow: false },
    34,
  );
  assert.equal(beforeW1.windows.length, 3);
  assert.equal(
    beforeW1.windows.reduce((sum, w) => sum + w.heightPx, 0),
    102,
  );
  assert.deepEqual(
    beforeW1.panes.map((p) => p.pane),
    ['%1', '%0', '%2'],
  );
});

test('in a sidebar too narrow for a drawing the pane under the pointer is the target', () => {
  const row = (pane: string, window: string, top: number, windowBox: DropRow['box']): DropRow => {
    const box = { left: 0, top, width: 180, height: 40 };
    const label = `${window.at(-1)}.${pane.at(-1)}`;
    return { host: 'host-a', pane, window, label, live: true, box, rowBox: box, windowBox, joinRight: 0 };
  };
  const [first, second] = [
    { left: 0, top: 100, width: 180, height: 120 },
    { left: 0, top: 220, width: 180, height: 40 },
  ];
  const rows = [row('%1', 'a:0', 100, first), row('%2', 'a:0', 140, first), row('%3', 'a:0', 180, first)];
  rows.push(row('%4', 'a:1', 220, second));
  const drop = (pane: string, window: string, y: number): string => {
    const target = pickDrop({ host: 'host-a', pane, window }, rows, viewport, 90, y);
    return `${target?.mode} ${target?.row.pane}`;
  };
  assert.equal(drop('%4', 'a:1', 145), 'before %2');
  assert.equal(drop('%1', 'a:0', 215), 'after %3');
});

test('messages held for an ended agent show under its project, even if it was the last one there', () => {
  const held = [
    { project: 'shop', count: 2 },
    { project: '', count: 1 },
    { project: 'shop', count: 1 },
  ];
  const groups = groupProjects([], [], held).map((g) => [g.title, g.held]);
  assert.deepEqual(groups, [
    ['shop', 3],
    ['No project', 1],
  ]);
  const h = { name: 'host-a', url: '' };
  const agent = { target: 'a:0.0', agent: 'codex', cwd: '/', state: 'idle' };
  const at = (project: string) => {
    const { sessions } = parseSessions({ sessions: [{ ...agent, pane: `%${project}`, project }] });
    return { h, live: true, s: sessions[0]! };
  };
  const order = groupProjects([h], [at('zoo'), at('')], held).map((g) => g.title);
  assert.deepEqual(order, ['shop', 'zoo', 'No project'], 'in its place among those with agents');
});
