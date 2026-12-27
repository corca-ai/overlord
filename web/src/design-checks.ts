// Design Atlas verifier. scripts/check-design.ts loads this module into the running page.
import { ATLAS_TOKEN_GROUPS } from './design-fixtures';
import { CHAPTERS } from './design-manifest';
import { resolveColor } from './design-tokens';
import { hexColor, TERMINAL_COLORS } from './terminal-palette';

export interface CheckResult {
  id: string;
  /** How many things were inspected; a check that inspected nothing fails. */
  count: number;
  details: string[];
}

export interface Box {
  label: string;
  left: number;
  right: number;
  top: number;
}

/** Subpixel layout is fine; anything larger is a visible misalignment. */
const TOLERANCE_PX = 1;
/** Below this OKLab distance two fills read as one color. */
const JUST_NOTICEABLE = 0.02;
const MIN_TEXT_PX = 10;
/** Marks inside charts, badges, and keycaps, plus unit suffixes and the column names over them: read as glyphs, not text. */
const MICRO_LABELS = '.spark, .disk, .account, .frac, .unit, .quota.headings, .vkb-hint';
const MIN_MICRO_PX = 6;
const near = (a: number, b: number): boolean => Math.abs(a - b) <= TOLERANCE_PX;

export function coverageDetails(expected: readonly string[], rendered: readonly string[]): string[] {
  const counts = new Map<string, number>();
  for (const id of rendered) counts.set(id, (counts.get(id) ?? 0) + 1);
  const missing = expected.filter((id) => !counts.has(id)).map((id) => `${id} did not render`);
  const extra = [...counts].flatMap(([id, n]) => {
    if (!expected.includes(id)) return [`${id} is not in design-manifest.ts`];
    return n > 1 ? [`${id} rendered ${n} times`] : [];
  });
  return [...missing, ...extra];
}

export function gridDetails(columns: readonly Box[], figures: readonly Box[]): string[] {
  return figures.flatMap((f) => {
    const onLeft = columns.some((c) => near(c.left, f.left));
    const onRight = columns.some((c) => near(c.right, f.right));
    return onLeft && onRight ? [] : [`${f.label} spans ${f.left}–${f.right}px, off the module edges`];
  });
}

/** Specimens whose captions start on one line must start on one line too. */
export function rowDetails(pairs: readonly { figure: Box; frame: Box }[]): string[] {
  return pairs.flatMap(({ figure, frame }, i) => {
    const first = pairs.slice(0, i).find((p) => near(p.figure.top, figure.top));
    return !first || near(first.frame.top, frame.top)
      ? []
      : [`${frame.label} starts ${Math.round(frame.top - first.frame.top)}px off ${first.frame.label}`];
  });
}

export function overflowDetails(scope: Box, boxes: readonly Box[]): string[] {
  return boxes.flatMap((b) => {
    const by = Math.max(scope.left - b.left, b.right - scope.right);
    return by > TOLERANCE_PX ? [`${b.label} crosses ${scope.label} by ${Math.round(by)}px`] : [];
  });
}

type Oklab = readonly [lightness: number, a: number, b: number];

/** Opaque `oklch()` only: a translucent color has no distance until it is composited. */
export function parseOklch(value: string): Oklab | null {
  const match = /^oklch\(([\d.]+) ([\d.]+) ([\d.]+|none)\)$/.exec(value);
  if (!match) return null;
  // Browsers report hue as `none` when chroma is too low for it to show.
  const chroma = match[3] === 'none' ? 0 : Number(match[2]);
  const radians = match[3] === 'none' ? 0 : (Number(match[3]) * Math.PI) / 180;
  return [Number(match[1]), chroma * Math.cos(radians), chroma * Math.sin(radians)];
}

export const oklabDistance = (x: Oklab, y: Oklab): number => Math.hypot(x[0] - y[0], x[1] - y[1], x[2] - y[2]);

export function distanceDetails(tokens: readonly { name: string; spec: string }[], min: number): string[] {
  const colors = tokens.map(({ name, spec }) => ({ name, lab: parseOklch(spec) }));
  return colors.flatMap((a, i) => {
    if (!a.lab) return [`${a.name} is not an opaque oklch() color`];
    const { lab, name } = a;
    return colors.slice(i + 1).flatMap((b) => {
      const distance = b.lab ? oklabDistance(lab, b.lab) : Infinity;
      return distance < min ? [`${name} and ${b.name} are ${distance.toFixed(3)} apart, need ${min}`] : [];
    });
  });
}

export function fontSizeDetails(texts: readonly { label: string; px: number; micro: boolean }[]): string[] {
  const small = texts.filter(({ px, micro }) => px < (micro ? MIN_MICRO_PX : MIN_TEXT_PX));
  const lines = small.map(
    ({ label, px, micro }) => `${label} is ${px}px, needs ${micro ? MIN_MICRO_PX : MIN_TEXT_PX}px`,
  );
  return [...new Set(lines)];
}

/** Within one document, a deeper heading never outsizes a shallower one. */
export function headingDetails(headings: readonly { label: string; level: number; px: number }[]): string[] {
  return headings.flatMap((h) => {
    const parent = headings.find((other) => other.level < h.level && other.px < h.px);
    return parent
      ? [`h${h.level} "${h.label}" (${h.px}px) outsizes h${parent.level} "${parent.label}" (${parent.px}px)`]
      : [];
  });
}

function boxOf(el: Element, label: string): Box {
  const { left, right, top } = el.getBoundingClientRect();
  return { label, left, right, top };
}

const describe = (el: Element): string => {
  const classes = [...el.classList].filter((c) => !c.startsWith('svelte-'));
  return [el.tagName.toLowerCase(), ...classes].join('.');
};

function moduleColumns(main: Element): Box[] {
  const style = getComputedStyle(main);
  const count = Number(style.getPropertyValue('--modules'));
  const gutter = parseFloat(style.getPropertyValue('--gutter'));
  const { left, width } = main.getBoundingClientRect();
  const module = (width - gutter * (count - 1)) / count;
  return Array.from({ length: count }, (_, i) => {
    const start = left + i * (module + gutter);
    return { label: `module ${i + 1}`, left: start, right: start + module, top: 0 };
  });
}

/** Content inside a clipping or scrolling ancestor is contained on purpose. */
function isClipped(el: Element, scope: Element): boolean {
  for (let p = el.parentElement; p && p !== scope; p = p.parentElement) {
    if (getComputedStyle(p).overflowX !== 'visible') return true;
  }
  return false;
}

function spillingFrom(scope: Element, label: string): string[] {
  const boxes = [...scope.querySelectorAll('*')]
    .filter((el) => el.getClientRects().length > 0)
    .map((el) => ({ el, box: boxOf(el, describe(el)) }));
  const spilling = boxes.filter(({ box }) => overflowDetails(boxOf(scope, label), [box]).length > 0);
  const loose = spilling.filter(({ el }) => !isClipped(el, scope));
  return overflowDetails(
    boxOf(scope, label),
    loose.map(({ box }) => box),
  );
}

function checkCoverage(): CheckResult {
  const expected = CHAPTERS.flatMap((c) => c.areas.map((a) => a.id));
  const captures = [...document.querySelectorAll<HTMLElement>('[data-capture]')];
  const rendered = captures.filter((el) => el.offsetHeight > 0 && el.innerText.trim() !== '');
  const ids = rendered.map((el) => el.dataset['capture'] ?? '');
  return { id: 'atlas-coverage', count: expected.length, details: coverageDetails(expected, ids) };
}

/** The terminal paints its own canvas, so CSS can only match its background by agreement. */
function checkTerminalMatch(): CheckResult {
  const themes = ['dark', 'light'] as const;
  const details = themes.flatMap((theme) => {
    const background = hexColor(TERMINAL_COLORS[theme].background);
    const canvas = parseOklch(resolveColor(`oklch(from ${background} l c h)`));
    const token = parseOklch(resolveColor('var(--ground)', theme));
    const distance = canvas && token ? oklabDistance(canvas, token) : Infinity;
    return distance < JUST_NOTICEABLE / 2 ? [] : [`${theme} --ground is ${distance.toFixed(3)} from the terminal's`];
  });
  return { id: 'terminal-match', count: themes.length, details };
}

function checkGrid(main: Element): CheckResult {
  const figures = [...main.querySelectorAll('.atlas-figure')];
  const boxes = figures.map((el) => boxOf(el, el.querySelector('h3')?.textContent ?? describe(el)));
  const pairs = figures.flatMap((el, i) => {
    const frame = el.querySelector('.atlas-frame');
    const figure = boxes[i];
    return frame && figure ? [{ figure, frame: boxOf(frame, figure.label) }] : [];
  });
  return {
    id: 'module-grid',
    count: boxes.length,
    details: [...gridDetails(moduleColumns(main), boxes), ...rowDetails(pairs)],
  };
}

function checkOverflow(): CheckResult {
  const stages = [...document.querySelectorAll('.atlas-stage')];
  const details = stages.flatMap((stage) => {
    const id = stage.closest<HTMLElement>('[data-capture]')?.dataset['capture'];
    return spillingFrom(stage, id ?? describe(stage));
  });
  const page = document.documentElement;
  const extra = page.scrollWidth - page.clientWidth;
  if (extra > 0) details.push(`page scrolls sideways by ${extra}px`);
  return { id: 'overflow', count: stages.length, details };
}

function checkTokenDistance(): CheckResult {
  const details = ATLAS_TOKEN_GROUPS.flatMap((g) => {
    const distinct = g.tokens.filter((t) => !(isLight() && t.raised));
    const resolved = distinct.map(({ name }) => ({ name, spec: resolveColor(`var(${name})`) }));
    return distanceDetails(resolved, g.minDistance);
  });
  return { id: 'token-distance', count: ATLAS_TOKEN_GROUPS.length, details };
}

/** The nearest painted fill behind an element, or null when it is not a plain opaque one. */
function backdropOf(el: Element): Oklab | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const { backgroundColor } = getComputedStyle(p);
    if (backgroundColor !== 'rgba(0, 0, 0, 0)') return parseOklch(backgroundColor);
  }
  return null;
}

const isLight = (): boolean => document.documentElement.dataset['theme'] === 'light';

/** By day raised surfaces are all near white, and a visible edge does the separating. */
function hasEdge(el: Element): boolean {
  const { borderTopWidth, boxShadow } = getComputedStyle(el);
  const inset = getComputedStyle(el, '::after').boxShadow;
  return parseFloat(borderTopWidth) > 0 || boxShadow !== 'none' || !['none', ''].includes(inset);
}

/** A fill that differs from its backdrop, but too little to see, is drift between near-equal colors. */
function checkSurfaces(root: Element): CheckResult {
  let count = 0;
  // A framed document brings its own background.
  const details = [...root.querySelectorAll(':not(iframe)')].flatMap((el) => {
    const fill = parseOklch(getComputedStyle(el).backgroundColor);
    const backdrop = fill && el.getClientRects().length > 0 ? backdropOf(el) : null;
    if (!fill || !backdrop) return [];
    count += 1;
    if (isLight() && hasEdge(el)) return [];
    const distance = oklabDistance(fill, backdrop);
    return distance > 0 && distance < JUST_NOTICEABLE
      ? [`${describe(el)} is ${distance.toFixed(3)} from the fill behind it`]
      : [];
  });
  return { id: 'surface-distance', count, details: [...new Set(details)] };
}

const fontPx = (el: Element): number => Math.round(parseFloat(getComputedStyle(el).fontSize) * 100) / 100;

function checkFontSizes(root: Element): CheckResult {
  const hasText = (el: Element): boolean =>
    el.getClientRects().length > 0 && [...el.childNodes].some((n) => n instanceof Text && n.data.trim() !== '');
  const texts = [...root.querySelectorAll('*')].filter(hasText).map((el) => ({
    label: describe(el),
    px: fontPx(el),
    micro: el.closest(MICRO_LABELS) !== null,
  }));
  return { id: 'font-size', count: texts.length, details: fontSizeDetails(texts) };
}

function checkHeadings(root: Element): CheckResult {
  const scopes = new Map<Element, { label: string; level: number; px: number }[]>();
  const headings = root.querySelectorAll('h1, h2, h3, h4');
  for (const el of headings) {
    const scope = el.closest('.atlas-stage') ?? root;
    const heading = { label: el.textContent?.trim() ?? '', level: Number(el.tagName[1]), px: fontPx(el) };
    scopes.set(scope, [...(scopes.get(scope) ?? []), heading]);
  }
  return { id: 'heading-size', count: headings.length, details: [...scopes.values()].flatMap(headingDetails) };
}

/** @public Imported by URL inside the page, which knip cannot see. */
export function runDesignChecks(): CheckResult[] {
  const main = document.querySelector('.atlas-page main');
  if (!main) return [{ id: 'atlas-coverage', count: 0, details: ['Design Atlas did not mount'] }];
  return [
    checkCoverage(),
    checkTerminalMatch(),
    checkTokenDistance(),
    checkSurfaces(main),
    checkFontSizes(main),
    checkHeadings(main),
    checkGrid(main),
    checkOverflow(),
  ];
}
