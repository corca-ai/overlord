import assert from 'node:assert/strict';
import test from 'node:test';
import type { GhosttyCell } from 'ghostty-web';
import { contrastCell, preeditForeground } from '../web/src/terminal-contrast';

function ratio(a: number[], b: number[]): number {
  const lum = (c: number[]): number =>
    c
      .map((v) => v / 255)
      .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
      .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i]!, 0);
  const [lo, hi] = [lum(a), lum(b)].sort((x, y) => x - y);
  return (hi! + 0.05) / (lo! + 0.05);
}
const cell: GhosttyCell = {
  codepoint: 65,
  fg_r: 90,
  fg_g: 90,
  fg_b: 90,
  bg_r: 40,
  bg_g: 40,
  bg_b: 40,
  flags: 128,
  width: 1,
  hyperlink_id: 0,
  grapheme_len: 0,
};
test('painted text meets contrast on program colors in both themes, including faint and inverse', () => {
  for (const theme of [0xf8fafd, 0x0a0c0f])
    for (const flags of [0, 16, 128, 144]) {
      for (let value = 0; value < 256; value += 17) {
        const result = contrastCell({ ...cell, flags, fg_r: value, fg_g: 100, fg_b: 150 }, theme);
        const inverse = (flags & 16) !== 0;
        const fg = inverse ? [result.bg_r, result.bg_g, result.bg_b] : [result.fg_r, result.fg_g, result.fg_b];
        const rawBg = inverse ? [result.fg_r, result.fg_g, result.fg_b] : [result.bg_r, result.bg_g, result.bg_b];
        const bg = rawBg.some(Boolean) ? rawBg : [theme >> 16, (theme >> 8) & 255, theme & 255];
        assert.ok(ratio(fg, bg) >= 4.5, `${flags}: ${fg.join(',')} on ${bg.join(',')}`);
        assert.equal(result.flags & 128, 0);
      }
    }
});
test('leaves already readable text intact', () => {
  const original = { ...cell, flags: 0, fg_r: 255, fg_g: 255, fg_b: 255 };
  const result = contrastCell(original, 0xf8fafd);
  assert.deepEqual([result.fg_r, result.fg_g, result.fg_b], [255, 255, 255]);
});

test('preedit remains readable over a program background', () => {
  const fg = preeditForeground(0x1e2226, 'rgb(40, 40, 40)');
  const components = fg.match(/\d+/g)?.map(Number);
  assert.ok(components && ratio(components, [40, 40, 40]) >= 4.5);
});
