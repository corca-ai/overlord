// Terminal colors for each theme, and the correction that keeps text readable by day. Agents pick
// many colors for a dark ground, and no light palette can reach those, so in light mode each text
// color that is too faint moves in OKLCH lightness only: hue stays, and as much chroma as fits.
// Dark mode paints exactly what the program asked for. Hex, because canvas and WASM take no oklch.
import type { GhosttyCell } from 'ghostty-web';

export type TerminalTheme = 'light' | 'dark';
type Triple = [number, number, number];

interface TerminalColors {
  background: number;
  foreground: number;
  /** ANSI 0 to 15; absent keeps Ghostty's own. */
  palette?: number[];
}

/** Each `background` matches --ground in color.css; check:design compares them. */
export const TERMINAL_COLORS: Record<TerminalTheme, TerminalColors> = {
  dark: { background: 0x0a0c0f, foreground: 0xcfd5dc },
  light: {
    background: 0xfcfeff,
    foreground: 0x191c1f,
    // GitHub Light, except: yellow is light enough to look yellow, the grays step evenly away from
    // the text, and bright white is strong, because programs use it for emphasis.
    palette: [
      0x1f2328, 0xcf222e, 0x116329, 0x7d4e00, 0x0969da, 0x8250df, 0x1b7c83, 0x59636e, 0x6e7781, 0xa40e26, 0x1a7f37,
      0x633c01, 0x218bff, 0xa475f9, 0x3192aa, 0x424a53,
    ],
  },
};

export const hexColor = (value: number): string => `#${value.toString(16).padStart(6, '0')}`;

export function rendererTheme(theme: TerminalTheme): { background: string; foreground: string; cursor: string } {
  const { background, foreground } = TERMINAL_COLORS[theme];
  return { background: hexColor(background), foreground: hexColor(foreground), cursor: hexColor(foreground) };
}

export function terminalConfig(theme: TerminalTheme): {
  scrollbackLimit: number;
  fgColor: number;
  bgColor: number;
  palette?: number[];
} {
  const { background, foreground, palette } = TERMINAL_COLORS[theme];
  return { scrollbackLimit: 0, fgColor: foreground, bgColor: background, ...(palette && { palette }) };
}

const INVERSE = 16;
const FAINT = 128;
const TEXT_CONTRAST = 4.5;
const FAINT_CONTRAST = 3; // faint text stays quieter than the rest
const LINE_CONTRAST = 1.6; // rules and blocks are shapes, not text

const pack = (r: number, g: number, b: number): number => (r << 16) | (g << 8) | b;
const channels = (value: number): Triple => [value >> 16, (value >> 8) & 255, value & 255];
const linear = (channel: number): number => {
  const v = channel / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};
const encoded = (v: number): number => {
  const clamped = Math.min(1, Math.max(0, v));
  return Math.round(255 * (clamped <= 0.0031308 ? 12.92 * clamped : 1.055 * clamped ** (1 / 2.4) - 0.055));
};

function luminance(value: number): number {
  const [r, g, b] = channels(value);
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

export function contrast(a: number, b: number): number {
  const x = luminance(a),
    y = luminance(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

function toOklab(value: number): Triple {
  const [r, g, b] = channels(value).map(linear) as Triple;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

function oklabToLinear(light: number, a: number, b: number): Triple {
  const l = (light + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (light - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (light - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

/** The color at another lightness, with chroma reduced only as far as sRGB demands. */
function atLightness(light: number, a: number, b: number): number {
  for (let keep = 1; keep > 0; keep -= 0.05) {
    const rgb = oklabToLinear(light, a * keep, b * keep);
    if (rgb.every((v) => v > -0.001 && v < 1.001)) return pack(...(rgb.map(encoded) as Triple));
  }
  return pack(...(oklabToLinear(light, 0, 0).map(encoded) as Triple));
}

/** `ink`, moved just far enough from `ground` in lightness to reach `goal`. */
export function readable(ink: number, ground: number, goal = TEXT_CONTRAST): number {
  if (contrast(ink, ground) >= goal) return ink;
  const [light, a, b] = toOklab(ink);
  const end = contrast(0, ground) > contrast(0xffffff, ground) ? 0 : 1;
  let near = 0,
    far = 1,
    best = end ? 0xffffff : 0;
  for (let step = 0; step < 10; step++) {
    const mid = (near + far) / 2,
      candidate = atLightness(light + (end - light) * mid, a, b);
    if (contrast(candidate, ground) >= goal) {
      far = mid;
      best = candidate;
    } else near = mid;
  }
  return best;
}

function goalFor(cell: GhosttyCell): number {
  const code = cell.codepoint;
  if (code >= 0xe0b0 && code <= 0xe0d4) return 0; // Powerline joins must match the cell beside them
  if (code >= 0x2500 && code <= 0x259f) return LINE_CONTRAST;
  return cell.flags & FAINT ? FAINT_CONTRAST : TEXT_CONTRAST;
}

const known = new Map<number, number>();
function corrected(ink: number, ground: number, goal: number): number {
  const key = (ink * 0x1000000 + ground) * 8 + Math.round(goal);
  let result = known.get(key);
  if (result === undefined) {
    if (known.size >= 4096) known.clear();
    known.set(key, (result = readable(ink, ground, goal)));
  }
  return result;
}

/** The cell as light mode paints it. Mirrors the renderer: inverse swaps the two colors, faint is
 *  half opacity, and a background of zero is the terminal's own. */
export function lightCell(cell: GhosttyCell): GhosttyCell {
  const goal = goalFor(cell);
  if (cell.width === 0 || (!cell.codepoint && !cell.grapheme_len) || !goal) return cell;
  const inverse = (cell.flags & INVERSE) !== 0;
  const front = pack(cell.fg_r, cell.fg_g, cell.fg_b),
    back = pack(cell.bg_r, cell.bg_g, cell.bg_b);
  const ground = (inverse ? front : back) || TERMINAL_COLORS.light.background;
  let ink = inverse ? back : front;
  if (cell.flags & FAINT) {
    const under = channels(ground);
    ink = pack(...(channels(ink).map((v, i) => Math.round((v + (under[i] ?? 0)) / 2)) as Triple));
  }
  const painted = corrected(ink, ground, goal);
  if (painted === front && !inverse && !(cell.flags & FAINT)) return cell;
  const [r, g, b] = channels(painted),
    flags = cell.flags & ~FAINT;
  return inverse ? { ...cell, bg_r: r, bg_g: g, bg_b: b, flags } : { ...cell, fg_r: r, fg_g: g, fg_b: b, flags };
}

/** One row of `cells`, in the colors `theme` paints. */
export function paintedCells(
  theme: TerminalTheme,
  cells: readonly GhosttyCell[],
  start: number,
  cols: number,
): GhosttyCell[] {
  const row = cells.slice(start, start + cols);
  return theme === 'light' ? row.map(lightCell) : row;
}

/** Text still being composed: the terminal's own ink over the program's background, or 0 for none. */
export function preeditColors(theme: TerminalTheme, program: number): { background: number; ink: number } {
  const { background, foreground } = TERMINAL_COLORS[theme],
    ground = program || background;
  return { background: ground, ink: theme === 'light' ? readable(foreground, ground) : foreground };
}
