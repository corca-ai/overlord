// Pure helpers for ANSI snapshot text, kept free of the DOM/WASM so they can be unit tested.
import type { Cell } from './protocol';
const SGR_AT_END = /^\x1b\[[0-?]*[ -/]*[@-~]$/;
/** Removes the spaces that end a line while keeping the escape sequences after them
 * (tmux pads rows and then resets attributes). One pass over the tail: the
 * equivalent lookahead regex restarts inside every interior run of spaces and is
 * quadratic on wide, right-aligned rows. */
export function trimTrailingSpaces(line: string): string {
  let end = line.length;
  for (;;) {
    const start = line.lastIndexOf('\x1b', end - 1);
    if (end === 0 || start < 0 || !SGR_AT_END.test(line.slice(start, end))) break;
    end = start;
  }
  let text = end;
  while (text > 0 && line.charCodeAt(text - 1) === 32) text--;
  return text === end ? line : line.slice(0, text) + line.slice(end);
}

const segmenter = new Intl.Segmenter(undefined, { granularity: 'grapheme' });
export const graphemes = (text: string): string[] => [...segmenter.segment(text)].map((s) => s.segment);
// East Asian Wide/Fullwidth blocks and emoji, as terminals lay them out.
const WIDE: readonly (readonly [number, number])[] = [
  [0x1100, 0x115f],
  [0x2e80, 0x303e],
  [0x3041, 0x33ff],
  [0x3400, 0x4dbf],
  [0x4e00, 0x9fff],
  [0xa000, 0xa4cf],
  [0xac00, 0xd7a3],
  [0xf900, 0xfaff],
  [0xfe30, 0xfe4f],
  [0xff00, 0xff60],
  [0xffe0, 0xffe6],
  [0x1f300, 0x1f64f],
  [0x1f900, 0x1f9ff],
  [0x20000, 0x3fffd],
];
/** Terminal cells one grapheme occupies: wide characters (Hangul, CJK, emoji) take two. */
export function cellWidth(grapheme: string): 1 | 2 {
  const point = grapheme.codePointAt(0) ?? 0;
  if (point < 0x1100) return 1;
  if (/^\p{Emoji_Presentation}/u.test(grapheme)) return 2;
  return WIDE.some(([first, last]) => point >= first && point <= last) ? 2 : 1;
}
/** IME text already sent to the terminal stays drawn at the caret until its echo
 * arrives. Given the caret of two consecutive frames, returns the part still
 * waiting: a caret that moved right along its row echoed that many cells; one that
 * changed rows or moved back cannot be matched, so nothing is kept. */
export function awaitingEcho(pending: string, before: Cell | undefined, after: Cell | undefined): string {
  if (!pending || !before || !after || before.y !== after.y || after.x < before.x) return '';
  const parts = graphemes(pending);
  let cells = after.x - before.x,
    echoed = 0;
  while (echoed < parts.length && cells > 0) cells -= cellWidth(parts[echoed++]!);
  return parts.slice(echoed).join('');
}

/** Cell width at either UTF-16 index of a code point. */
export function widthAt(text: string, i: number): number {
  const code = text.charCodeAt(i);
  if (code < 0xd800 || code > 0xdfff) return cellWidth(text[i]!);
  return cellWidth(code < 0xdc00 ? text.slice(i, i + 2) : text.slice(i - 1, i + 1));
}
export const textWidth = (text: string): number => graphemes(text).reduce((n, g) => n + cellWidth(g), 0);
