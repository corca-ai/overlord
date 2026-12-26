// A small Markdown reader for file previews. It produces a tree, never HTML: the
// preview builds elements from it, so nothing a file contains can become markup
// on this page. Raw HTML in a document is shown as the text it is. Covers what
// READMEs and agent-written notes use; anything else stays readable as text.
import { Budget, LIMIT, parseInline, readInline, type Inline } from './markdown-inline';

export { parseInline, type Inline };
export interface Item {
  checked: boolean | null;
  c: Block[];
}
export type Block =
  | { t: 'heading'; level: number; c: Inline[] }
  | { t: 'p'; c: Inline[] }
  | { t: 'code'; lang: string; v: string }
  | { t: 'math'; v: string }
  | { t: 'list'; ordered: boolean; start: number; items: Item[] }
  | { t: 'quote'; c: Block[] }
  | { t: 'table'; align: ('left' | 'center' | 'right' | '')[]; head: Inline[][]; rows: Inline[][][] }
  | { t: 'hr' };

// Separate the fence from its info string: adjacent whitespace repetitions here
// made an invalid fence followed by spaces/backticks backtrack quadratically.
const FENCE = /^ {0,3}(`{3,}|~{3,})([^`]*)$/;
const MATH_DOLLAR = /^ {0,3}\$\$(.*)$/;
const MATH_BRACKET = /^ {0,3}\\\[(.*)$/;
const HEADING = /^ {0,3}(#{1,6})(?=\s|$)/;
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])(?:\s+(.*)|\s*)$/;
const QUOTE = /^ {0,3}>\s?/;
const HTML_COMMENT = /^ {0,3}<!--/;
const divider = (line: string): boolean =>
  line
    .trim()
    .replace(/^\|/, '')
    .replace(/\|$/, '')
    .split('|')
    .every((cell) => /^:?-+:?$/.test(cell.trim()));
const startsTable = (lines: readonly string[], i: number): boolean =>
  lines[i]!.includes('|') && (lines[i + 1] ?? '').includes('-') && divider(lines[i + 1]!);
const indent = (line: string): number => /^\s*/.exec(line)![0].replace(/\t/g, '    ').length;
/** The cells of a table row; a pipe inside code or escaped is not a separator. */
function cells(line: string): string[] {
  const out: string[] = [];
  let cell = '',
    code = false;
  const body = line.trim().replace(/^\|/, '').replace(/\|$/, '');
  for (let i = 0; i < body.length; i++) {
    const char = body[i]!;
    if (char === '\\' && body[i + 1] === '|') {
      cell += '|';
      i++;
    } else if (char === '`') {
      code = !code;
      cell += char;
    } else if (char === '|' && !code) {
      out.push(cell.trim());
      cell = '';
    } else cell += char;
  }
  out.push(cell.trim());
  return out;
}

export function parseMarkdown(source: string): Block[] {
  try {
    return parseBlocks(source.replace(/\r\n?/g, '\n').split('\n'), new Budget(source.length), 0);
  } catch (e) {
    if (e !== LIMIT) throw e;
    return [{ t: 'code', lang: '', v: source }];
  }
}
const UNDERLINE = /^ {0,3}(=+|-+)\s*$/;
const startsBlock = (line: string): boolean =>
  FENCE.test(line) ||
  MATH_DOLLAR.test(line) ||
  MATH_BRACKET.test(line) ||
  HEADING.test(line) ||
  RULE.test(line) ||
  QUOTE.test(line) ||
  ITEM.test(line) ||
  isStandaloneComment(line);

function isStandaloneComment(line: string): boolean {
  if (!HTML_COMMENT.test(line)) return false;
  const close = line.indexOf('-->', line.indexOf('<!--') + 4);
  return close < 0 || !line.slice(close + 3).trim();
}

function skipHtmlComment(lines: readonly string[], start: number): number {
  const first = lines[start]!;
  const open = first.indexOf('<!--') + 4;
  if (first.indexOf('-->', open) >= 0) return start + 1;
  for (let i = start + 1; i < lines.length; i++) {
    if (lines[i]!.includes('-->')) return i + 1;
  }
  return lines.length;
}

function readMathBlock(
  lines: readonly string[],
  start: number,
  [rest, closeToken]: readonly [string, '$$' | '\\]'],
  budget: Budget,
): { block: Block; next: number } | null {
  const trimmed = rest.trim();
  if (trimmed.includes(closeToken) && !trimmed.endsWith(closeToken)) return null;
  if (trimmed.endsWith(closeToken) && trimmed.length > closeToken.length) {
    return { block: { t: 'math', v: trimmed.slice(0, -closeToken.length).trim() }, next: start + 1 };
  }
  const body: string[] = trimmed ? [trimmed] : [];
  let i = start + 1;
  for (; i < lines.length; i++) {
    const cur = lines[i]!;
    budget.spend(cur.length + 1);
    if (cur.trimEnd().endsWith(closeToken)) {
      body.push(cur.trimEnd().slice(0, -closeToken.length));
      return { block: { t: 'math', v: body.join('\n').trim() }, next: i + 1 };
    }
    body.push(cur);
  }
  return null; // never closed: the text it is, not a formula of all that follows
}

function readFenceBlock(
  lines: readonly string[],
  start: number,
  fence: RegExpExecArray,
): { block: Block; next: number } {
  const body: string[] = [],
    mark = fence[1]!,
    closes = new RegExp(`^ {0,3}\\${mark[0]!}{${mark.length},}\\s*$`);
  let i = start + 1;
  for (; i < lines.length && !closes.test(lines[i]!); i++) body.push(lines[i]!);
  const lang = fence[2]!.trim().split(/\s/, 1)[0] ?? '';
  if (lang.toLowerCase() === 'math') return { block: { t: 'math', v: body.join('\n').trim() }, next: i + 1 };
  return { block: { t: 'code', lang, v: body.join('\n') }, next: i + 1 };
}
function readQuoteBlock(
  lines: readonly string[],
  start: number,
  budget: Budget,
  depth: number,
): { block: Block; next: number } {
  const body: string[] = [];
  let i = start;
  for (; i < lines.length && QUOTE.test(lines[i]!); i++) body.push(lines[i]!.replace(QUOTE, ''));
  return { block: { t: 'quote', c: parseBlocks(body, budget, depth + 1) }, next: i };
}
/** The first line from `i` on that is not blank. */
function pastBlank(lines: readonly string[], i: number): number {
  while (i < lines.length && !lines[i]!.trim()) i++;
  return i;
}
/** Takes so many columns of indentation off a line, counted as `indent` does. */
function outdent(line: string, columns: number): string {
  let i = 0,
    taken = 0;
  for (; taken < columns && /\s/.test(line[i] ?? ''); i++) taken += line[i] === '\t' ? 4 : 1;
  return ' '.repeat(Math.max(0, taken - columns)) + line.slice(i);
}
function readListItemBody(
  lines: readonly string[],
  start: number,
  base: number,
  item: RegExpExecArray,
): { body: string[]; next: number } {
  // What belongs to the item: its first line and all that is indented under it.
  const inner = base + item[2]!.length + 1,
    minIndent = Math.min(inner, base + 2),
    body = [item[3] ?? ''];
  let i = start + 1;
  while (i < lines.length) {
    const next = pastBlank(lines, i);
    if (next === lines.length || indent(lines[next]!) < minIndent) break;
    for (; i < next; i++) body.push('');
    body.push(outdent(lines[i++]!, inner));
  }
  return { body, next: i };
}
function skipBlankBetweenItems(lines: readonly string[], start: number, base: number): number {
  const next = pastBlank(lines, start);
  return next < lines.length && ITEM.test(lines[next]!) && indent(lines[next]!) === base ? next : start;
}
function readListBlock(
  lines: readonly string[],
  start: number,
  first: RegExpExecArray,
  ctx: { budget: Budget; depth: number },
): { block: Block; next: number } {
  const { budget, depth } = ctx;
  const ordered = /\d/.test(first[2]!),
    base = indent(lines[start]!),
    items: Item[] = [];
  let i = start;
  while (i < lines.length) {
    budget.node();
    const item = ITEM.exec(lines[i]!);
    // Another bullet character or number style starts another list.
    if (!item || indent(lines[i]!) !== base || item[2]!.at(-1) !== first[2]!.at(-1)) break;
    const { body, next } = readListItemBody(lines, i, base, item);
    const task = /^\[([ xX])\]\s+/.exec(body[0]!);
    if (task) body[0] = body[0]!.slice(task[0].length);
    items.push({ checked: task ? task[1] !== ' ' : null, c: parseBlocks(body, budget, depth + 1) });
    i = skipBlankBetweenItems(lines, next, base);
  }
  return {
    block: { t: 'list', ordered, start: ordered ? Number(/\d+/.exec(first[2]!)![0]) : 1, items },
    next: i,
  };
}
function parseAlign(cell: string): 'left' | 'center' | 'right' | '' {
  if (cell.startsWith(':') && cell.endsWith(':')) return 'center';
  if (cell.endsWith(':')) return 'right';
  if (cell.startsWith(':')) return 'left';
  return '';
}
function readTableBlock(
  lines: readonly string[],
  start: number,
  budget: Budget,
  depth: number,
): { block: Block; next: number } {
  const inlines = (source: string): Inline[] => readInline(source, budget, depth + 1);
  const head = cells(lines[start]!),
    align = cells(lines[start + 1]!).map(parseAlign),
    rows: Inline[][][] = [];
  let i = start + 2;
  for (; i < lines.length && lines[i]!.trim() && lines[i]!.includes('|'); i++) {
    const row = cells(lines[i]!);
    rows.push(head.map((_, column) => inlines(row[column] ?? '')));
  }
  return {
    block: { t: 'table', align: head.map((_, column) => align[column] ?? ''), head: head.map(inlines), rows },
    next: i,
  };
}
function continuesParagraph(lines: readonly string[], i: number): boolean {
  const line = lines[i] ?? '';
  return line.trim() !== '' && !startsBlock(line) && !UNDERLINE.test(line) && !startsTable(lines, i);
}
function readParagraphOrSetext(
  lines: readonly string[],
  start: number,
  budget: Budget,
  depth: number,
): { block: Block; next: number } {
  const inlines = (source: string): Inline[] => readInline(source, budget, depth + 1);
  const line = lines[start]!,
    body = [line];
  let i = start + 1;
  for (; continuesParagraph(lines, i); i++) body.push(lines[i]!);
  // "Title" over a row of = or - is a heading too.
  const under = UNDERLINE.exec(lines[i] ?? '');
  if (under && body.length === 1) {
    return {
      block: { t: 'heading', level: under[1]!.startsWith('=') ? 1 : 2, c: inlines(line.trim()) },
      next: i + 1,
    };
  }
  return {
    block: { t: 'p', c: inlines(body.map((part) => part.replace(/^\s+/, '')).join('\n')) },
    next: i,
  };
}
function readHeading(line: string, budget: Budget, depth: number): Block | null {
  const marks = HEADING.exec(line);
  if (!marks) return null;
  // The marks that may close it are not part of it.
  const title = line
    .slice(marks[0].length)
    .trim()
    .replace(/(^|\s)#+$/, '')
    .trimEnd();
  return { t: 'heading', level: marks[1]!.length, c: readInline(title, budget, depth + 1) };
}
function parseBlockAt(
  lines: readonly string[],
  i: number,
  budget: Budget,
  depth: number,
): { block: Block; next: number } {
  const line = lines[i]!;
  const fence = FENCE.exec(line);
  if (fence) return readFenceBlock(lines, i, fence);
  const dollarMath = MATH_DOLLAR.exec(line),
    bracketMath = MATH_BRACKET.exec(line);
  const math =
    (dollarMath && readMathBlock(lines, i, [dollarMath[1]!, '$$'], budget)) ??
    (bracketMath && readMathBlock(lines, i, [bracketMath[1]!, '\\]'], budget));
  if (math) return math;
  const heading = readHeading(line, budget, depth);
  if (heading) return { block: heading, next: i + 1 };
  if (RULE.test(line)) return { block: { t: 'hr' }, next: i + 1 };
  if (QUOTE.test(line)) return readQuoteBlock(lines, i, budget, depth);
  const first = ITEM.exec(line);
  if (first) return readListBlock(lines, i, first, { budget, depth });
  if (startsTable(lines, i)) return readTableBlock(lines, i, budget, depth);
  return readParagraphOrSetext(lines, i, budget, depth);
}
function parseBlocks(lines: readonly string[], budget: Budget, depth: number): Block[] {
  budget.enter(depth);
  budget.spend(lines.reduce((length, line) => length + line.length + 1, 0));
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    budget.node();
    if (!lines[i]!.trim()) {
      i++;
      continue;
    }
    if (isStandaloneComment(lines[i]!)) {
      i = skipHtmlComment(lines, i);
      continue;
    }
    const { block, next } = parseBlockAt(lines, i, budget, depth);
    blocks.push(block);
    i = next;
  }
  return blocks;
}
