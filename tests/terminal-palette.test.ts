import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { GhosttyCell } from 'ghostty-web';
import { contrast, lightCell, readable, TERMINAL_COLORS } from '../web/src/terminal-palette';

const GROUND = TERMINAL_COLORS.light.background;
const FAINT = 128;
const INVERSE = 16;

function cell(fg: number, bg = 0, flags = 0, codepoint = 65): GhosttyCell {
  const [fg_r, fg_g, fg_b, bg_r, bg_g, bg_b] = [fg, bg].flatMap((v) => [v >> 16, (v >> 8) & 255, v & 255]) as [
    number,
    number,
    number,
    number,
    number,
    number,
  ];
  return { codepoint, fg_r, fg_g, fg_b, bg_r, bg_g, bg_b, flags, width: 1, hyperlink_id: 0, grapheme_len: 0 };
}
const front = (c: GhosttyCell): number => (c.fg_r << 16) | (c.fg_g << 8) | c.fg_b;
const back = (c: GhosttyCell): number => (c.bg_r << 16) | (c.bg_g << 8) | c.bg_b;

test('text of any color is readable on light, dark and middle grounds', () => {
  for (const ground of [GROUND, 0x282828, 0x808080, 0x0969da])
    for (let ink = 0; ink <= 0xffffff; ink += 0x050b17)
      assert.ok(contrast(readable(ink, ground), ground) >= 4.5, `${ink.toString(16)} on ${ground.toString(16)}`);
});

test('correction keeps a pastel recognisably its own hue', () => {
  const pink = readable(0xf38ba8, GROUND);
  const [r, g, b] = [pink >> 16, (pink >> 8) & 255, pink & 255] as const;
  assert.ok(r - g > 90 && b > g, pink.toString(16)); // mixing with black would leave a muddy brown
});

test('readable cells are passed through untouched', () => {
  const plain = cell(TERMINAL_COLORS.light.foreground);
  assert.equal(lightCell(plain), plain);
});

test('faint text is corrected once and stays quieter than normal text', () => {
  const faint = lightCell(cell(0xa8a8a8, 0, FAINT)),
    normal = lightCell(cell(0xa8a8a8));
  assert.equal(faint.flags & FAINT, 0);
  assert.ok(contrast(front(faint), GROUND) >= 3);
  assert.ok(contrast(front(faint), GROUND) < contrast(front(normal), GROUND));
});

test('inverse cells correct the color that is drawn as text', () => {
  const shown = lightCell(cell(0xffff00, 0xffffff, INVERSE));
  assert.equal(front(shown), 0xffff00);
  assert.ok(contrast(back(shown), 0xffff00) >= 4.5);
});

test('shapes move less than text, and Powerline joins not at all', () => {
  const join = cell(0xffd700, 0, 0, 0xe0b0);
  assert.equal(lightCell(join), join);
  const rule = contrast(front(lightCell(cell(0xf0f0f0, 0, 0, 0x2500))), GROUND);
  assert.ok(rule >= 1.6 && rule < 3);
});
