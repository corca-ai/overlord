// Selecting text on the rendered screen: which cells a drag covers, where to mark
// them, and the text they hold. Pure, so it can be unit tested.
import type { GhosttyCell } from 'ghostty-web';
import { wrapsInto } from './links';
import type { Cell } from './protocol';
import { cellChar, scanLinkRow } from './terminal-render';

/** The cells of one rendered frame, `cols` to a row. */
export interface Grid {
  cells: readonly GhosttyCell[];
  graphemes: ReadonlyMap<number, string>;
  cols: number;
}
/** Both ends are included, `from` comes first in reading order. */
export interface Selection {
  from: Cell;
  to: Cell;
}
export interface Mark {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Is this cell the second half of a wide character? */
function isTail({ cells, cols }: Grid, x: number, y: number): boolean {
  const at = y * cols + x;
  return x > 0 && cells[at]?.width === 0 && cells[at - 1]?.width === 2;
}
/** What a drag from one cell to another selects; a wide character is never cut in half. */
export function selectionBetween(grid: Grid, a: Cell, b: Cell): Selection {
  const forward = a.y < b.y || (a.y === b.y && a.x <= b.x);
  const [from, to] = forward ? [a, b] : [b, a];
  return {
    from: isTail(grid, from.x, from.y) ? { x: from.x - 1, y: from.y } : from,
    to: isTail(grid, to.x + 1, to.y) ? { x: to.x + 1, y: to.y } : to,
  };
}

function rowText(grid: Grid, row: number, first: number, last: number): string {
  let text = '';
  for (let x = first; x <= last; x++) {
    const at = row * grid.cols + x;
    if (!isTail(grid, x, row)) text += grid.graphemes.get(at) ?? cellChar(grid.cells[at]);
  }
  return text.trimEnd();
}
/** The rows whose line goes on in the next one, with the number of blanks it has at the row's end. */
export type Wraps = ReadonlyMap<number, number>;
/** The selected text. Rows lose the blanks that only fill the screen, and a line the
 *  terminal wrapped is one line again: by `wraps`, or by the look of the rows. */
export function selectedText(grid: Grid, { from, to }: Selection, wraps: Wraps | null = null): string {
  const joins = (row: number): boolean =>
    // A program that draws the whole screen breaks its lines itself, which tmux does not know.
    wraps?.has(row) === true || wrapsInto(screenRow(row), screenRow(row + 1), grid.cols);
  const screenRow = (row: number): ReturnType<typeof scanLinkRow>['screenRow'] =>
    scanLinkRow(grid.cells, row, grid.cols).screenRow;
  let text = '';
  for (let row = from.y; row <= to.y; row++) {
    text += rowText(grid, row, row === from.y ? from.x : 0, row === to.y ? to.x : grid.cols - 1);
    if (row === to.y) break;
    text += joins(row) ? ' '.repeat(wraps?.get(row) ?? 0) : '\n';
  }
  return text.trimEnd();
}

/** The boxes that cover a selection: its first row, the full rows between, its last row. */
export function selectionMarks({ from, to }: Selection, cols: number, cell: { width: number; height: number }): Mark[] {
  const box = (row: number, rows: number, first: number, end: number): Mark => ({
    left: first * cell.width,
    top: row * cell.height,
    width: (end - first) * cell.width,
    height: rows * cell.height,
  });
  if (from.y === to.y) return [box(from.y, 1, from.x, to.x + 1)];
  const between = to.y - from.y - 1;
  return [
    box(from.y, 1, from.x, cols),
    ...(between ? [box(from.y + 1, between, 0, cols)] : []),
    box(to.y, 1, 0, to.x + 1),
  ];
}
