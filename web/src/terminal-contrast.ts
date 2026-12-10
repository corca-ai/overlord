import type { GhosttyCell } from 'ghostty-web';

type RGB = [number, number, number];
const INVERSE = 16;
const FAINT = 128;
const MIN_CONTRAST = 4.5;

function luminance(color: RGB): number {
  const linear = color.map((channel) => {
    const s = channel / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * linear[0]! + 0.7152 * linear[1]! + 0.0722 * linear[2]!;
}
function contrast(a: RGB, b: RGB): number {
  const [x, y] = [luminance(a), luminance(b)].sort((v, w) => v - w);
  return (y! + 0.05) / (x! + 0.05);
}
const cache = new Map<string, RGB>();
function readable(fg: RGB, bg: RGB): RGB {
  const key = `${fg.join(',')}/${bg.join(',')}`;
  const cached = cache.get(key);
  if (cached) return cached;
  const result = calculateReadable(fg, bg);
  if (cache.size >= 4096) cache.clear();
  cache.set(key, result);
  return result;
}
function calculateReadable(fg: RGB, bg: RGB): RGB {
  if (contrast(fg, bg) >= MIN_CONTRAST) return fg;
  const target = contrast([0, 0, 0], bg) > contrast([255, 255, 255], bg) ? 0 : 255;
  let low = 0,
    high = 1;
  while (high - low > 1 / 1024) {
    const mid = (low + high) / 2;
    const candidate = fg.map((v) => Math.round(v + (target - v) * mid)) as RGB;
    if (contrast(candidate, bg) >= MIN_CONTRAST) high = mid;
    else low = mid;
  }
  return fg.map((v) => Math.round(v + (target - v) * high)) as RGB;
}

/** Match the canvas renderer's inverse and faint handling before enforcing contrast. */
export function contrastCell(cell: GhosttyCell, defaultBackground: number): GhosttyCell {
  if (cell.width === 0 || (!cell.codepoint && !cell.grapheme_len)) return cell;
  const inverse = (cell.flags & INVERSE) !== 0;
  const rawFg: RGB = inverse ? [cell.bg_r, cell.bg_g, cell.bg_b] : [cell.fg_r, cell.fg_g, cell.fg_b];
  const rawBg: RGB = inverse ? [cell.fg_r, cell.fg_g, cell.fg_b] : [cell.bg_r, cell.bg_g, cell.bg_b];
  // CanvasRenderer treats an all-zero background as its theme background.
  const bg: RGB = rawBg.some(Boolean)
    ? rawBg
    : [defaultBackground >> 16, (defaultBackground >> 8) & 255, defaultBackground & 255];
  const fg = cell.flags & FAINT ? (rawFg.map((v, i) => Math.round((v + bg[i]!) / 2)) as RGB) : rawFg;
  const adjusted = readable(fg, bg);
  return inverse
    ? { ...cell, bg_r: adjusted[0], bg_g: adjusted[1], bg_b: adjusted[2], flags: cell.flags & ~FAINT }
    : { ...cell, fg_r: adjusted[0], fg_g: adjusted[1], fg_b: adjusted[2], flags: cell.flags & ~FAINT };
}

/** The preedit overlay uses the same theme and program background as the terminal. */
export function preeditForeground(foreground: number, background: string): string {
  const match = background.match(/^rgb\(\s*(\d+),\s*(\d+),\s*(\d+)\s*\)$/);
  const value = background.startsWith('#') ? Number.parseInt(background.slice(1), 16) : 0;
  const bg: RGB = match
    ? [Number(match[1]), Number(match[2]), Number(match[3])]
    : [value >> 16, (value >> 8) & 255, value & 255];
  const fg: RGB = [foreground >> 16, (foreground >> 8) & 255, foreground & 255];
  const result = readable(fg, bg);
  return `rgb(${result.join(', ')})`;
}
