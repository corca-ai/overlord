// Finds what can be opened from a terminal screen: web links (URLs written out as
// text, and OSC 8 hyperlinks whose visible text can be anything, "PR #12"), and
// the paths of image, document and source files. Pure, so it can be unit tested;
// terminal.ts supplies the cells.
import { textWidth, widthAt } from './ansi';
import type { Cell } from './protocol';
import { bareUrls } from './url-host';

/** Columns `from` (inclusive) to `to` (exclusive) of one screen row. */
export interface LinkSpan {
  row: number;
  from: number;
  to: number;
}
/** `web`: `url` is an http(s) address. `file`: `url` is a path as the terminal
 *  names it (absolute, `~/…` or relative to the pane's directory), which may or
 *  may not exist: the host has to be asked. */
export interface Link {
  kind: 'web' | 'file';
  url: string;
  spans: LinkSpan[];
  /** A file only. `source`: code or configuration, of which a screen is full: a
   *  fingertip opens one by a long press, so that a tap still raises the keyboard. */
  source?: boolean;
  /** The line a source path points at ("src/main.rs:42"), from 1. */
  line?: number;
}
/** One screen row as text: `text[i]` is the character whose first cell is column
 *  `cols[i]`. Blank cells are spaces; both UTF-16 units of a supplementary character share a column. */
export interface ScreenRow {
  text: string;
  cols: readonly number[];
}
/** A stretch of a row's visible text and the OSC 8 target it carries ('' for none). */
export interface Segment {
  url: string;
  text: string;
}

/** Only http(s) targets are offered: they are what a browser tab can open, and
 *  nothing else (javascript:, file:, data:) should be reachable from terminal output. */
export function webUrl(value: string): string | null {
  try {
    const url = new URL(value);
    return (url.protocol === 'http:' || url.protocol === 'https:') && url.hostname ? value : null;
  } catch {
    return null;
  }
}

function trimUnbalancedClosers(text: string): string {
  let parens = 0,
    brackets = 0;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === '(') parens++;
    else if (ch === '[') brackets++;
    else if (ch === ')' && --parens < 0) return text.slice(0, i);
    else if (ch === ']' && --brackets < 0) return text.slice(0, i);
  }
  return text;
}
/** Drops what belongs to the sentence around a URL rather than to it: any closing
 *  bracket that was never opened inside the URL, and trailing sentence punctuation. */
export function trimUrl(text: string): string {
  let trimmed = trimUnbalancedClosers(text);
  while (trimmed.length > 0 && ".,;:!?'*".includes(trimmed.at(-1)!)) {
    trimmed = trimmed.slice(0, -1);
  }
  return trimmed;
}

/** The files a preview exists for: images and documents, and source files (the
 *  host's list in src/files.rs). */
const DOCUMENT = 'png|jpe?g|gif|webp|svg|pdf|md|markdown|txt|html?';
const SOURCE =
  'rs|tsx?|[mc]ts|jsx?|[mc]js|py|rb|go|java|kt|swift|c|h|cc|cpp|hpp|cs|php|sh|bash|zsh|fish|toml|ya?ml|json|s?css|svelte|vue|sql|xml|lua|zig|exs?|hs|ml|nix|tf|proto|graphql|gradle|ini|conf|cfg|diff|patch|log|csv';
const NAME = String.raw`\p{L}\p{N}_\-~+@%`;
// A run of path characters ending in one of those extensions. It may be followed
// by the sentence's full stop, but not by more of a name ("notes.md.bak"), and
// by a line number as compilers and agents write it ("src/main.rs:42:7").
const ESCAPED = String.raw`\\[ \t"'\x60\\]`;
// "app/[id]/page.tsx", "report(final).pdf"; a bracket around a whole path is not a part of it,
// nor is one before it ("[main]README.md").
const GROUP = String.raw`(?<=[${NAME}./])(?:\([${NAME}.]{1,64}\)|\[[${NAME}.]{1,64}\])`;
const ATOM = String.raw`(?:[${NAME}./]|${ESCAPED}|${GROUP})`;
const FILE = String.raw`(?:[${NAME}]|${GROUP})\.(?:${DOCUMENT}|${SOURCE})`;
// File extensions are ASCII, so a following CJK/Hangul particle ("WORLD.md에")
// terminates the path while ASCII suffixes ("notes.md.bak", "README.mdx") do not.
const END = String.raw`(?![A-Za-z0-9_\-/]|\.[A-Za-z0-9_\-])(?::(\d{1,7})(?::\d{1,7})?(?!\d))?`;
// A token starts only at its boundary: a failed match must not retry at every
// character or turn "notes.md.bak" into a link to a suffix of the name.
const PATH_TEXT = new RegExp(String.raw`(?<![${NAME}./\\])(${ATOM}*?${FILE})${END}`, 'giu');
// Without quotes, spaces are unambiguous only after a path prefix ("shots/Shot
// 1.png", "~/My Docs/a.pdf"). Stop at the first complete extension, so surrounding
// prose such as "and docs/plan.md" never becomes part of a valid earlier path.
// A space after a slash, or before such a word and another path, is one of the sentence.
const SPACE = String.raw`(?<!/)[ \t](?!(?:and|or|to|from|into|is|are|was|with)[ \t][^ \t]*/)(?=[${NAME}./])`;
const SPACED_PATH = new RegExp(
  String.raw`(?<![${NAME}./\\])((?:(?:[${NAME}.]|${ESCAPED})+/|/)(?:${ATOM}|${SPACE})*?${FILE})${END}`,
  'giu',
);
const QUOTED_PATH = /(?<![\p{L}\p{N}_])(?:"(?:\\.|[^"\\\r\n])*"|'(?:\\.|[^'\\\r\n])*'|`(?:\\.|[^`\\\r\n])*`)/gu;
/** A command in backquotes, whose arguments are the paths. */
const COMMAND =
  /^`(?:\$ )?(?:cat|less|vim?|nano|node|python3?|npx|npm|tsx|bash|sh|zsh|git|rm|cp|mv|ls|head|tail|sed|grep|rg|cargo|diff|touch|bat) /;
const unescapePath = (path: string): string => path.replace(/\\([ \t"'`\\])/g, '$1');

interface PathMatch {
  url: string;
  from: number;
  length: number;
  line: number | undefined;
}
function overlapsRange(from: number, to: number, ranges: readonly { from: number; to: number }[]): boolean {
  return ranges.some((r) => from < r.to && r.from < to);
}
function quotedPathMatches(text: string): { matches: PathMatch[]; quoted: { from: number; to: number }[] } {
  const matches: PathMatch[] = [],
    quoted: { from: number; to: number }[] = [];
  // What is quoted inside a command is a path again.
  const plain = text.replace(QUOTED_PATH, (all) => (COMMAND.test(all) ? ` ${all.slice(1, -1)} ` : all));
  for (const match of plain.matchAll(QUOTED_PATH)) {
    quoted.push({ from: match.index, to: match.index + match[0].length });
    const value = unescapePath(match[0].slice(1, -1)),
      line = /:(\d{1,7})(?::\d{1,7})?$/.exec(value);
    const path = line ? value.slice(0, line.index) : value;
    if (previewable(path) && !webUrl(path))
      matches.push({
        url: path,
        from: match.index + 1,
        length: match[0].length - 2,
        line: line ? Number(line[1]) : undefined,
      });
  }
  return { matches, quoted };
}
function collectBarePathMatches(
  text: string,
  pattern: RegExp,
  blocked: readonly { from: number; to: number }[],
  matches: PathMatch[],
): void {
  for (const match of text.matchAll(pattern)) {
    const from = match.index,
      to = from + match[0].length;
    if (overlapsRange(from, to, blocked) || matches.some((m) => from < m.from + m.length && m.from < to)) continue;
    matches.push({
      url: unescapePath(match[1]!),
      from,
      length: match[0].length,
      line: match[2] === undefined ? undefined : Number(match[2]),
    });
  }
}
function pathMatches(text: string, occupied: readonly { from: number; to: number }[]): PathMatch[] {
  const { matches, quoted } = quotedPathMatches(text);
  const blocked = [...occupied, ...quoted];
  // More explicit forms win before bare tokens; sort afterwards to retain the
  // screen order, also when a quoted path lies between two ordinary paths.
  collectBarePathMatches(text, SPACED_PATH, blocked, matches);
  collectBarePathMatches(text, PATH_TEXT, blocked, matches);
  return matches.sort((a, b) => a.from - b.from);
}
const classOf = (expression: string): RegExp => new RegExp(String.raw`[^/]\.(?:${expression})$`, 'i');
const IS_DOCUMENT = classOf(DOCUMENT),
  IS_SOURCE = classOf(SOURCE);
export function fileClass(path: string): 'document' | 'source' | null {
  return IS_DOCUMENT.test(path) ? 'document' : IS_SOURCE.test(path) ? 'source' : null;
}
export const previewable = (path: string): boolean => fileClass(path) !== null;

/** The path a `file:` hyperlink names, when it is one a preview exists for. */
export function filePath(value: string): string | null {
  try {
    const url = new URL(value);
    const path = url.protocol === 'file:' ? decodeURIComponent(url.pathname) : '';
    return path.startsWith('/') && previewable(path) ? path : null;
  } catch {
    return null;
  }
}
const fileLink = (url: string, spans: LinkSpan[], line?: number): Link => ({
  kind: 'file',
  url,
  spans,
  ...(fileClass(url) === 'source' && { source: true }),
  ...(line !== undefined && line > 0 && { line }),
});

interface WrappedLine {
  text: string;
  rowOf: number[] | null;
  colOf: readonly number[];
  next: number;
}
interface RowSlice {
  start: number;
  end: number;
  border: string;
  contentCol: number;
  endCol: number;
  rightEdge: number;
}
const BOX_BORDERS = '│┃║';
/** Of a list, or as agents begin what they say (⏺) and what a tool answered (⎿). */
const BULLET_PREFIX = /^(?:[•\-*>⏺●] |⎿ {1,2})/;
function isRowFilled(row: ScreenRow, width: number): boolean {
  const col = row.cols.at(-1);
  return col !== undefined && !row.text.endsWith(' ') && col + widthAt(row.text, row.text.length - 1) >= width;
}
function rowBeginsWithText(row: ScreenRow | undefined): boolean {
  return row !== undefined && row.text.length > 0 && row.text[0] !== ' ';
}
function isRawWrap(row: ScreenRow, next: ScreenRow | undefined, width: number): boolean {
  if (!next || !rowBeginsWithText(next) || BOX_BORDERS.includes(next.text[0]!)) return false;
  if (isRowFilled(row, width)) return !BOX_BORDERS.includes(row.text.at(-1)!);
  const trimmed = row.text.trimEnd();
  if (!trimmed || BOX_BORDERS.includes(trimmed.at(-1)!)) return false;
  const last = trimmed.length - 1;
  return row.cols[last]! + widthAt(trimmed, last) === width - 1 && widthAt(next.text, 0) === 2;
}
// The end of a rule or a box: it fills its row, but the text does not go on below it.
const DRAWN = /[\u2500-\u259f]$|([^\p{L}\p{N}\s])\1\1$/u;
/** Did the terminal wrap this row's line into the next row? Only the look of the two rows can tell. */
export function wrapsInto(row: ScreenRow, next: ScreenRow, width: number): boolean {
  return isRawWrap(row, next, width) && !DRAWN.test(row.text.trimEnd());
}
function trimBounds(text: string): { first: number; last: number } {
  let first = 0,
    last = text.length - 1;
  while (first <= last && text[first] === ' ') first++;
  while (last >= first && text[last] === ' ') last--;
  return { first, last };
}
function stripBoxBorders(
  row: ScreenRow,
  first: number,
  last: number,
  width: number,
): { border: string; start: number; end: number; rightEdge: number } {
  const ch = row.text[first]!;
  if (!BOX_BORDERS.includes(ch)) return { border: '', start: first, end: last + 1, rightEdge: width };
  let start = first + 1,
    end = last + 1,
    rightEdge = width;
  while (start < end && row.text[start] === ' ') start++;
  if (last > first && row.text[last] === ch) {
    rightEdge = row.cols[last]!;
    end = last;
    while (end > start && row.text[end - 1] === ' ') end--;
  }
  return { border: ch, start, end, rightEdge };
}
function sliceRow(row: ScreenRow, width: number): RowSlice {
  const { first, last } = trimBounds(row.text);
  if (first > last) return { start: 0, end: 0, border: '', contentCol: 0, endCol: 0, rightEdge: width };
  const { border, start, end, rightEdge } = stripBoxBorders(row, first, last, width);
  if (end <= start) return { start, end, border, contentCol: 0, endCol: 0, rightEdge };
  const bullet = BULLET_PREFIX.exec(row.text.slice(start, end))?.[0].length ?? 0;
  const contentCol = row.cols[start + bullet < end ? start + bullet : start]!;
  const endCol = row.cols[end - 1]! + widthAt(row.text, end - 1);
  return { start, end, border, contentCol, endCol, rightEdge };
}
function looksLikeLinkTail(text: string): boolean {
  const tail = text.slice(text.lastIndexOf(' ') + 1);
  return tail.includes('/') || /^https?:\/\//i.test(tail);
}
/** The row starts with an address or an item of a list, neither of which goes on from the row above. */
const startsAnew = (head: string): boolean => /^https?:\/\//i.test(head) || BULLET_PREFIX.test(head);
const FILE_AT_END = new RegExp(String.raw`[^/]\.(?:${DOCUMENT}|${SOURCE})(?::\d{1,7}){0,2}$`, 'iu');
/** Whether an address or path that ends at the row's edge is complete there, and `head` the sentence after
 *  it. Words are wrapped whole: only what is longer than a row of `room` columns is cut in two. */
function endsAtEdge(text: string, head: string, room: number): boolean {
  const tail = text.slice(text.lastIndexOf(' ') + 1),
    word = /^\S*/.exec(head)![0].replace(/[.,;:!?)]+$/, '');
  if (!tail.includes('://') && FILE_AT_END.test(tail) && !FILE_AT_END.test(tail + word)) return true;
  return /^[\p{L}'’-]+$/u.test(word) && tail.length + word.length <= room;
}
function shouldContinueTui(
  cur: RowSlice,
  next: RowSlice,
  base: RowSlice,
  ctx: { accText: string; nextRow: ScreenRow },
): boolean {
  if (cur.end <= cur.start || next.end <= next.start || cur.border !== next.border) return false;
  const margin = cur.border ? 2 : Math.max(2, base.contentCol);
  if (cur.rightEdge - cur.endCol > margin || next.contentCol !== base.contentCol) return false;
  if (!looksLikeLinkTail(ctx.accText)) return false;
  const head = ctx.nextRow.text.slice(next.start, next.end);
  return !startsAnew(head) && !endsAtEdge(ctx.accText, head, cur.rightEdge - base.contentCol - margin);
}
function stepWrappedRow(
  row: ScreenRow,
  next: ScreenRow | undefined,
  ctx: { isFirst: boolean; width: number; base: RowSlice; accText: string },
): { from: number; to: number; more: boolean } {
  const { isFirst, width, base, accText } = ctx;
  if (next && isRawWrap(row, next, width) && !startsAnew(next.text)) {
    return { from: 0, to: isRowFilled(row, width) ? row.text.length : row.text.trimEnd().length, more: true };
  }
  const cur = sliceRow(row, width);
  const from = isFirst ? 0 : cur.start;
  if (
    next &&
    shouldContinueTui(cur, sliceRow(next, width), base, {
      accText: accText + row.text.slice(from, cur.end),
      nextRow: next,
    })
  ) {
    return { from, to: cur.end, more: true };
  }
  return { from, to: isFirst ? row.text.length : cur.end, more: false };
}
function readWrappedLine(rows: readonly ScreenRow[], first: number, width: number): WrappedLine {
  let text = '',
    last = first;
  const rowOf: number[] = [],
    colOf: number[] = [];
  const base = sliceRow(rows[first]!, width);
  for (; ; last++) {
    const row = rows[last]!;
    const step = stepWrappedRow(row, rows[last + 1], { isFirst: last === first, width, base, accText: text });
    if (last === first && !step.more) return { text: row.text, rowOf: null, colOf: row.cols, next: first + 1 };
    text += row.text.slice(step.from, step.to);
    for (let i = step.from; i < step.to; i++) {
      rowOf.push(last);
      colOf.push(row.cols[i]!);
    }
    if (!step.more) break;
  }
  return { text, rowOf, colOf, next: last + 1 };
}
function buildLinkSpans(line: WrappedLine, from: number, to: number): LinkSpan[] {
  const spans: LinkSpan[] = [];
  for (let i = from; i < to; i++) {
    const row = line.rowOf?.[i] ?? line.next - 1,
      col = line.colOf[i]!,
      span = spans.at(-1);
    // A wide character (in a file name) covers two columns.
    const end = col + widthAt(line.text, i);
    if (span?.row === row) span.to = end;
    else spans.push({ row, from: col, to: end });
  }
  return spans;
}
function collectLineLinks(line: WrappedLine, links: Link[]): void {
  if (!line.text.includes('.') && !line.text.includes('://')) return;
  const found: { from: number; to: number }[] = [];
  const add = (
    kind: Link['kind'],
    url: string,
    from: number,
    opts?: { length?: number; lineNum?: number | undefined },
  ): void => {
    const to = from + (opts?.length ?? url.length);
    if (overlapsRange(from, to, found)) return;
    const spans = buildLinkSpans(line, from, to);
    found.push({ from, to });
    links.push(kind === 'file' ? fileLink(url, spans, opts?.lineNum) : { kind, url, spans });
  };
  // Text that starts like a URL but is not one stays unlinked: no path inside it either.
  for (const match of bareUrls(line.text)) {
    const url = match.url === null ? null : trimUrl(match.url);
    if (url !== null && webUrl(url)) add('web', url, match.index);
    else found.push({ from: match.index, to: match.end });
  }
  for (const match of pathMatches(line.text, found))
    add('file', match.url, match.from, { length: match.length, lineNum: match.line });
}
/** URLs and file paths written on the screen. A row filled to its last column whose
 *  text goes on in the first column of the next was wrapped by the terminal: what
 *  it cut continues there. A path inside a URL is part of the URL. */
export function textLinks(rows: readonly ScreenRow[], width: number): Link[] {
  const links: Link[] = [];
  for (let first = 0; first < rows.length;) {
    const line = readWrappedLine(rows, first, width);
    collectLineLinks(line, links);
    first = line.next;
  }
  return links;
}

const OSC8 = /^\x1b\]8;[^;\x07\x1b]*;([^\x07\x1b]*)(?:\x07|\x1b\\)/;
const ESCAPE = /^(?:\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]|\x1b[@-Z\\^_])/;
function consumeEscape(line: string, at: number, currentUrl: string): { next: number; url: string } {
  const rest = line.slice(at);
  const link = OSC8.exec(rest);
  const escape = link ?? ESCAPE.exec(rest);
  return {
    next: at + (escape ? escape[0].length : 1),
    url: link ? (link[1] ?? '') : currentUrl,
  };
}
function appendSegment(segments: Segment[], url: string, visible: string): void {
  const last = segments.at(-1);
  if (last?.url === url) last.text += visible;
  else segments.push({ url, text: visible });
}
function parseHyperlinkLine(line: string, currentUrl: string): { segments: Segment[]; url: string } {
  let url = currentUrl;
  const segments: Segment[] = [];
  for (let i = 0; i < line.length;) {
    if (line[i] === '\x1b') {
      const consumed = consumeEscape(line, i, url);
      url = consumed.url;
      i = consumed.next;
      continue;
    }
    const next = line.indexOf('\x1b', i),
      visible = line.slice(i, next < 0 ? line.length : next);
    appendSegment(segments, url, visible);
    i += visible.length;
  }
  return { segments, url };
}
/** Splits each row of ANSI text into stretches of visible text by OSC 8 target.
 *  A hyperlink left open at the end of a row still applies to the next. */
export function hyperlinkRows(text: string): Segment[][] {
  let url = '';
  return text.split('\n').map((line) => {
    const parsed = parseHyperlinkLine(line, url);
    url = parsed.url;
    return parsed.segments;
  });
}

/** Places a row's hyperlinks on its cells. `flagged` are the row's runs of cells
 *  the terminal marked as linked, which say where but not to what; the targets
 *  come from the row's text in the same order. Links that touch share one run and
 *  are divided by the width of their text. A row where the two disagree yields none. */
export function hyperlinkSpans(
  segments: readonly Segment[],
  flagged: readonly LinkSpan[],
): (LinkSpan & { url: string })[] {
  const groups: Segment[][] = [];
  let open: Segment[] | null = null;
  for (const segment of segments) {
    if (!segment.url) {
      open = null;
      continue;
    }
    if (open) open.push(segment);
    else groups.push((open = [segment]));
  }
  if (groups.length !== flagged.length) return [];
  return groups.flatMap((group, i) => {
    const run = flagged[i]!;
    let from = run.from;
    return group
      .map((segment, j) => {
        const to = j === group.length - 1 ? run.to : Math.min(run.to, from + textWidth(segment.text)),
          span = { row: run.row, from, to, url: segment.url };
        from = to;
        return span;
      })
      .filter((span) => span.to > span.from);
  });
}

function appendHyperlink(links: Link[], target: string, span: LinkSpan): void {
  const path = filePath(target),
    kind = path === null ? 'web' : 'file',
    url = path ?? webUrl(target);
  if (url === null) return;
  const last = links.at(-1),
    end = last?.spans.at(-1);
  // The same target on the next row is the same link, wrapped.
  if (last && end && last.kind === kind && last.url === url && end.row === span.row - 1) last.spans.push(span);
  else links.push(kind === 'file' ? fileLink(url, [span]) : { kind, url, spans: [span] });
}
/** Everything on the screen that can be opened. A hyperlink says exactly where it
 *  leads, so it wins over a URL or path read from the same cells (its text may be
 *  cut short, wrapped, or relative to another directory). */
export function findLinks(
  rows: readonly ScreenRow[],
  width: number,
  hyperlinks: readonly (LinkSpan & { url: string })[],
): Link[] {
  const links: Link[] = [];
  for (const { url: target, ...span } of hyperlinks) appendHyperlink(links, target, span);
  const taken = links.flatMap((link) => link.spans);
  const overlaps = (a: LinkSpan): boolean => taken.some((b) => a.row === b.row && a.from < b.to && b.from < a.to);
  return [...links, ...textLinks(rows, width).filter((link) => !link.spans.some(overlaps))];
}

function spanDistance(span: LinkSpan, cell: Cell, slop: number): number {
  const rows = Math.abs(span.row - cell.y),
    cols = cell.x < span.from ? span.from - cell.x : cell.x >= span.to ? cell.x - span.to + 1 : 0;
  if (rows > slop || cols > slop * 2) return Infinity;
  return rows * 4 + cols; // a row is several columns tall
}
/** The link at a cell. `slop` widens the target for a fingertip: the nearest link
 *  within that many rows and twice as many columns. `skip` leaves out what is known
 *  not to be a link after all, so that it cannot hide a real one beside it. */
export function linkAt(links: readonly Link[], cell: Cell, slop = 0, skip?: (link: Link) => boolean): Link | null {
  let best: Link | null = null,
    distance = Infinity;
  for (const link of links) {
    if (!link.spans.length || skip?.(link)) continue;
    for (const span of link.spans) {
      const d = spanDistance(span, cell, slop);
      if (d < distance) {
        best = link;
        distance = d;
      }
    }
  }
  return best;
}

export const sameLink = (a: Link | null, b: Link | null): boolean =>
  a === b ||
  (a !== null &&
    b !== null &&
    a.kind === b.kind &&
    a.url === b.url &&
    a.line === b.line &&
    a.spans.length === b.spans.length &&
    a.spans.every((span, i) => {
      const other = b.spans[i]!;
      return span.row === other.row && span.from === other.from && span.to === other.to;
    }));

export interface LinkMenu {
  link: Link;
  left: number;
  top: number;
  below: boolean;
  note: string;
}
