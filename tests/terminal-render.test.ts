import assert from 'node:assert/strict';
import { test } from 'node:test';
import { textLinks } from '../web/src/links';
import { resolvePreeditLayout, scanLinkRow } from '../web/src/terminal-render';

test('preedit keeps text in order when the first pending glyph needs the next row', () => {
  const layout = resolvePreeditLayout('한', 'a', { x: 9, y: 0 }, { cols: 10, rows: 2 });
  assert.equal(layout.y, 1);
  assert.deepEqual(
    layout.cells.map((c) => c.text),
    ['한', 'a'],
  );
});

test('a supplementary CJK character at the wrap boundary survives in a clickable path', () => {
  const cell = (text: string, width = 1) => ({
    codepoint: text.codePointAt(0) ?? 0,
    width,
    flags: 0,
    hyperlink_id: 0,
    grapheme_len: 0,
    fg_r: 0,
    fg_g: 0,
    fg_b: 0,
    bg_r: 0,
    bg_g: 0,
    bg_b: 0,
  });
  const cells = [cell('a'), cell('/'), cell('𠀀', 2), cell('', 0), cell('.'), cell('t'), cell('s'), cell(' ')];
  const rows = [0, 1].map((row) => scanLinkRow(cells, row, 4).screenRow);
  assert.deepEqual(textLinks(rows, 4), [
    {
      kind: 'file',
      source: true,
      url: 'a/𠀀.ts',
      spans: [
        { row: 0, from: 0, to: 4 },
        { row: 1, from: 0, to: 3 },
      ],
    },
  ]);
});
