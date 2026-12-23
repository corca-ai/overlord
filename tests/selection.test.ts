import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { GhosttyCell } from 'ghostty-web';
import { cellWidth, graphemes } from '../web/src/ansi';
import { selectedText, selectionBetween, selectionMarks } from '../web/src/selection';
import type { Grid } from '../web/src/selection';

function gridOf(cols: number, rows: string[]): Grid {
  const cells: GhosttyCell[] = [],
    marks = new Map<number, string>();
  const cell = (codepoint: number, width: number): GhosttyCell => ({ codepoint, width }) as unknown as GhosttyCell;
  for (const row of rows) {
    const end = cells.length + cols;
    for (const char of graphemes(row)) {
      if (Array.from(char).length > 1) marks.set(cells.length, char);
      const width = cellWidth(char);
      cells.push(cell(char.codePointAt(0)!, width));
      if (width === 2) cells.push(cell(0, 0));
    }
    assert(cells.length <= end, row);
    while (cells.length < end) cells.push(cell(0, 1));
  }
  return { cells, graphemes: marks, cols };
}
const all = (grid: Grid): string =>
  selectedText(grid, { from: { x: 0, y: 0 }, to: { x: grid.cols - 1, y: grid.cells.length / grid.cols - 1 } });

test('a drag selects the cells between its ends in either direction', () => {
  const grid = gridOf(12, ['one two', 'three', 'four five']);
  const a = { x: 4, y: 0 },
    b = { x: 3, y: 2 };
  assert.deepEqual(selectionBetween(grid, a, b), selectionBetween(grid, b, a));
  assert.equal(selectedText(grid, selectionBetween(grid, a, b)), 'two\nthree\nfour');
  assert.equal(selectedText(grid, selectionBetween(grid, { x: 6, y: 0 }, a)), 'two');
  assert.equal(selectedText(grid, selectionBetween(grid, { x: 9, y: 1 }, { x: 11, y: 1 })), '', 'only blanks');
});

test('a wide character is selected whole, and combined characters stay together', () => {
  const grid = gridOf(10, ['가나다 e\u0301x']);
  const middle = selectionBetween(grid, { x: 3, y: 0 }, { x: 4, y: 0 });
  assert.deepEqual(middle, { from: { x: 2, y: 0 }, to: { x: 5, y: 0 } });
  assert.equal(selectedText(grid, middle), '나다');
  assert.equal(all(grid), '가나다 e\u0301x');
});

test('a line the terminal wrapped is copied as one line', () => {
  assert.equal(all(gridOf(8, ['git comm', 'it --all', 'next'])), 'git commit --allnext');
  assert.equal(all(gridOf(8, ['git comm', 'it', 'next'])), 'git commit\nnext');
  // A wide character that did not fit leaves the last column blank.
  assert.equal(all(gridOf(7, ['가나다', '라마'])), '가나다라마');
  assert.equal(all(gridOf(8, ['가나다', '라마'])), '가나다\n라마');
});

test('rules and boxes that fill the row do not swallow the next line', () => {
  for (const rule of ['────────', '========', 'title---', '└──────┘', '╰──────╯'])
    assert.equal(all(gridOf(8, [rule, '> text'])), `${rule}\n> text`);
  assert.equal(all(gridOf(8, ['│ one  │', '│ two  │'])), '│ one  │\n│ two  │');
});

test('at most three boxes mark a selection', () => {
  const size = { width: 10, height: 20 };
  assert.deepEqual(selectionMarks({ from: { x: 2, y: 1 }, to: { x: 4, y: 1 } }, 8, size), [
    { left: 20, top: 20, width: 30, height: 20 },
  ]);
  assert.deepEqual(selectionMarks({ from: { x: 2, y: 1 }, to: { x: 4, y: 2 } }, 8, size), [
    { left: 20, top: 20, width: 60, height: 20 },
    { left: 0, top: 40, width: 50, height: 20 },
  ]);
  assert.deepEqual(selectionMarks({ from: { x: 2, y: 1 }, to: { x: 0, y: 9 } }, 8, size)[1], {
    left: 0,
    top: 40,
    width: 80,
    height: 140,
  });
});
