// Inline Markdown parser for file previews. Produces an Inline[] AST (never HTML).
import { trimUrl, webUrl } from './links';
import { urlAt } from './url-host';

export type Inline =
  | { t: 'text'; v: string }
  | { t: 'code'; v: string }
  | { t: 'math'; v: string; display?: boolean }
  | { t: 'strong' | 'em' | 'del'; c: Inline[] }
  | { t: 'link'; href: string; c: Inline[] }
  | { t: 'file'; path: string; line: number; c: Inline[] }
  | { t: 'image'; src: string; alt: string; external: boolean }
  | { t: 'wikilink'; target: string; label: string }
  | { t: 'br' };

const text = (v: string): Inline => ({ t: 'text', v });
const WORD = /[\p{L}\p{N}]/u;

// Both parsing work and the tree the panel renders are bounded. Malformed marks
// must not rescan a suffix indefinitely, nor can a small file build thousands of
// nested components. On exhaustion the complete source is still readable/copyable.
export const LIMIT = Symbol('Markdown complexity limit');

export class Budget {
  private work: number;
  private nodes = 50_000;
  constructor(length: number) {
    this.work = Math.max(1024, length * 12);
  }
  spend(amount: number): void {
    if ((this.work -= amount) < 0) throw LIMIT;
  }
  enter(depth: number): void {
    if (depth > 32 || --this.nodes < 0) throw LIMIT;
  }
  node(): void {
    this.enter(0);
  }
  find(source: string, needle: string, from: number): number {
    const at = source.indexOf(needle, from);
    this.spend((at < 0 ? source.length : at + needle.length) - from);
    return at;
  }
}

const PLAIN = /[^\\`[!*_~<h$\n]+/y;
const trimSpaces = (value: string): string => {
  let end = value.length;
  while (end > 0 && value[end - 1] === ' ') end--;
  return value.slice(0, end);
};

interface InlineCtx {
  source: string;
  budget: Budget;
  depth: number;
  push: (node: Inline) => void;
}

/** `source[at]` opens a bracket: the index of the one that closes it, skipping nested pairs and code. */
function closing(source: string, at: number, [open, close]: readonly [string, string], budget: Budget): number {
  let depth = 0;
  for (let i = at; i < source.length; i++) {
    budget.spend(1);
    const char = source[i]!;
    if (char === '\\') i++;
    else if (char === '`') {
      const end = budget.find(source, '`', i + 1);
      if (end < 0) return -1;
      i = end;
    } else if (char === open) depth++;
    else if (char === close && --depth === 0) return i;
  }
  return -1;
}

export function parseInline(source: string): Inline[] {
  try {
    return readInline(source, new Budget(source.length), 0);
  } catch (e) {
    if (e !== LIMIT) throw e;
    return source.trimEnd() ? [text(source.trimEnd())] : [];
  }
}

function countRun(source: string, at: number, budget: Budget): number {
  let n = 1;
  while (source[at + n] === source[at]) n++;
  budget.spend(n);
  return n;
}

function tryLatexMath(source: string, i: number, budget: Budget, push: (node: Inline) => void): number {
  if (source[i + 1] !== '(') return -1;
  const end = budget.find(source, '\\)', i + 2);
  if (end < 0) return -1;
  const body = source.slice(i + 2, end);
  if (!body.trim() || body.includes('\n\n')) return -1;
  push({ t: 'math', v: body.trim() });
  return end + 2;
}

// Around a dollar that begins the next variable of a shell, as in `$HOME:$PATH`, `${a}/${b}` or
// `$a/$b`, rather than ending a formula. A word may go on after one: the $n$th.
const VARIABLE = /^(?:.\$[A-Z_\d{]|[/:.=_-]\$[a-z])/;

function findClosingDollar(source: string, from: number, budget: Budget): number {
  for (let j = from; j < source.length; j++) {
    budget.spend(1);
    const ch = source[j]!;
    if (ch === '\\') {
      j++;
      continue;
    }
    if (ch === '\n' && source[j + 1] === '\n') return -1;
    if (ch === '$' && !/\s/.test(source[j - 1] ?? ' ') && !VARIABLE.test(source.slice(j - 1, j + 2))) return j;
  }
  return -1;
}

function tryDollarMath(source: string, i: number, budget: Budget, push: (node: Inline) => void): number {
  if (source.startsWith('$$', i)) {
    const end = budget.find(source, '$$', i + 2);
    if (end < 0) return -1;
    const body = source.slice(i + 2, end);
    if (!body.trim() || body.includes('\n\n')) return -1;
    push({ t: 'math', v: body.trim(), display: true });
    return end + 2;
  }
  const after = source[i + 1] ?? ' ';
  if (/\s/.test(after)) return -1;
  const end = findClosingDollar(source, i + 1, budget);
  if (end <= i + 1) return -1;
  push({ t: 'math', v: source.slice(i + 1, end) });
  return end + 1;
}

function tryEscape(source: string, i: number, budget: Budget, push: (node: Inline) => void): number {
  if (i + 1 >= source.length) return -1;
  const latex = tryLatexMath(source, i, budget, push);
  if (latex >= 0) return latex;
  const next = source[i + 1]!;
  if (next === '\n') {
    push({ t: 'br' });
    return i + 2;
  }
  if (/[!-/:-@[-`{-~]/.test(next)) {
    push(text(next));
    return i + 2;
  }
  return -1;
}

function readCodeSpan(source: string, i: number, budget: Budget, push: (node: Inline) => void): number {
  const ticks = '`'.repeat(countRun(source, i, budget));
  let end = budget.find(source, ticks, i + ticks.length);
  // The closing run must be exactly as long as the opening one.
  while (end >= 0 && source[end + ticks.length] === '`') {
    end += countRun(source, end, budget);
    end = budget.find(source, ticks, end);
  }
  if (end < 0) {
    push(text(ticks));
    return i + ticks.length;
  }
  const body = source.slice(i + ticks.length, end).replace(/\n/g, ' ');
  const trimmed = body.length > 2 && body.startsWith(' ') && body.endsWith(' ') ? body.slice(1, -1) : body;
  push({ t: 'code', v: trimmed });
  return end + ticks.length;
}

/** Normalizes an Obsidian wikilink target (`ABC`, `sub/ABC`, `photo.png`) to a relative file path (`./ABC.md`). */
export function wikilinkPath(target: string): string {
  const withExt = /\.[a-z0-9]{1,8}$/i.test(target) ? target : `${target}.md`;
  return /^(?:\/|\.\.?\/)/.test(withExt) ? withExt : `./${withExt}`;
}

/** A link target that names a file of the host rather than an address: no scheme, and
 *  more than an anchor of this page. `#L12` names a line; any other fragment is dropped. */
export function fileTarget(target: string): { path: string; line: number } | null {
  if (!target || target.startsWith('#') || target.startsWith('//') || /^[a-z][a-z0-9+.-]*:/i.test(target)) return null;
  const hash = target.indexOf('#'),
    raw = hash < 0 ? target : target.slice(0, hash),
    line = Number(/^#L(\d+)/.exec(hash < 0 ? '' : target.slice(hash))?.[1] ?? 0);
  let path = raw;
  try {
    path = decodeURIComponent(raw);
  } catch {
    // Not percent-encoded after all: the name as written.
  }
  return path ? { path, line } : null;
}

function pushImage(ctx: InlineCtx, label: string, target: string): void {
  const href = webUrl(target);
  if (href) {
    ctx.push({ t: 'image', src: href, alt: label, external: true });
    return;
  }
  const file = fileTarget(target);
  if (file) ctx.push({ t: 'image', src: file.path, alt: label, external: false });
  else ctx.push(text(label ? `[${label}]` : '[image]'));
}

function pushLinkOrImage(ctx: InlineCtx, item: { image: boolean; label: string; target: string }): void {
  const { image, label, target } = item;
  if (image) {
    pushImage(ctx, label, target);
    return;
  }
  const href = webUrl(target),
    file = href ? null : fileTarget(target);
  const shown = (): Inline[] => readInline(label, ctx.budget, ctx.depth + 1);
  if (href) ctx.push({ t: 'link', href, c: shown() });
  else if (file) ctx.push({ t: 'file', ...file, c: shown() });
  else for (const node of shown()) ctx.push(node);
}

function tryWikilink(ctx: InlineCtx, i: number): number {
  const { source, budget, push } = ctx;
  if (!source.startsWith('[[', i)) return -1;
  const close = budget.find(source, ']]', i + 2);
  if (close <= i + 2) return -1;
  const inner = source.slice(i + 2, close);
  if (inner.includes('\n') || inner.includes('[') || inner.includes(']')) return -1;
  const pipe = inner.indexOf('|');
  const rawTarget = (pipe >= 0 ? inner.slice(0, pipe) : inner).trim();
  const alias = pipe >= 0 ? inner.slice(pipe + 1).trim() : '';
  const target = (rawTarget.split('#')[0] ?? '').trim();
  if (!target) return -1;
  push({ t: 'wikilink', target, label: alias || rawTarget });
  return close + 2;
}

function tryLinkOrImage(ctx: InlineCtx, i: number): number {
  const { source, budget } = ctx;
  const image = source[i] === '!';
  if (image && source[i + 1] !== '[') return -1;
  const open = i + (image ? 1 : 0);
  const close = closing(source, open, ['[', ']'], budget);
  if (close <= 0 || source[close + 1] !== '(') return -1;
  const end = closing(source, close + 1, ['(', ')'], budget);
  if (end <= 0) return -1;
  const label = source.slice(open + 1, close),
    found = /^\s*(?:<([^>\n]*)>|([^\s>]*))/.exec(source.slice(close + 2, end)),
    target = found?.[1] ?? found?.[2] ?? '';
  pushLinkOrImage(ctx, { image, label, target });
  return end + 1;
}

function tryHtmlComment(source: string, i: number, budget: Budget): number {
  if (!source.startsWith('<!--', i)) return -1;
  const end = budget.find(source, '-->', i + 4);
  return end >= 0 ? end + 3 : -1;
}

function tryAutolink(source: string, i: number, push: (node: Inline) => void): number {
  if (!source.startsWith('<http', i)) return -1;
  const auto = /^<(https?:\/\/[^\s<>]+)>/.exec(source.slice(i, i + 2100)),
    href = auto && webUrl(auto[1]!);
  if (!auto || !href) return -1;
  push({ t: 'link', href, c: [text(auto[1]!)] });
  return i + auto[0].length;
}

function tryBareUrl(source: string, i: number, push: (node: Inline) => void): number {
  const scheme = /^https?:\/\//.exec(source.slice(i, i + 8))?.[0].length;
  if (!scheme || WORD.test(source[i - 1] ?? '')) return -1;
  const before = Math.max(0, i - 1),
    found = urlAt(source.slice(before, i + 2100), i - before, scheme).url,
    url = found && trimUrl(found),
    href = url ? webUrl(url) : null;
  if (!url || !href) return -1;
  push({ t: 'link', href, c: [text(url)] });
  return i + url.length;
}

interface Marker {
  char: string;
  size: number;
}

/** Where emphasis closes in the run of its markers at `at`, or -1. `inner`: emphasis of the other
 *  strength began inside, and may end in the same run: **a *b*** */
function closerInRun(
  source: string,
  { at, run, inner }: { at: number; run: number; inner: boolean },
  { char, size }: Marker,
): number {
  if (/\s/.test(source[at - 1] ?? ' ')) return -1;
  if (char === '_' && WORD.test(source[at + size] ?? '')) return -1;
  if (inner && run === 3) return at + 3 - size;
  // A lone marker, not half of a longer run.
  return size === 1 ? (run === 1 ? at : -1) : run >= size ? at : -1;
}

/** Tildes have one strength only. */
const opensInner = (source: string, after: number, char: string): boolean =>
  char !== '~' && !/\s/.test(source[after] ?? ' ');

/** The last tick of the code that starts at `at`, or of the ticks if they start none. */
function codeEnd(source: string, at: number, budget: Budget): number {
  const ticks = countRun(source, at, budget),
    close = budget.find(source, '`'.repeat(ticks), at + ticks);
  return (close < 0 ? at : close) + ticks - 1;
}

function findClosingEmphasis(source: string, from: number, marker: Marker, budget: Budget): number {
  const { char, size } = marker;
  let inner = false;
  // The closing marker is looked for in text, not inside code or behind a backslash.
  for (let at = from; at < source.length; at++) {
    budget.spend(1);
    if (source[at] === '\\') at++;
    else if (source[at] === '`') at = codeEnd(source, at, budget);
    else if (source[at] === char) {
      const run = countRun(source, at, budget),
        end = closerInRun(source, { at, run, inner }, marker);
      if (end >= 0) return end;
      if (run === 3 - size) inner = !inner && opensInner(source, at + run, char);
      at += run - 1;
    }
  }
  return -1;
}

function wrapEmphasis(char: string, size: number, inner: Inline[]): Inline {
  if (char === '~') return { t: 'del', c: inner };
  if (size === 1) return { t: 'em', c: inner };
  if (size === 2) return { t: 'strong', c: inner };
  return { t: 'strong', c: [{ t: 'em', c: inner }] };
}

function readEmphasis(ctx: InlineCtx, i: number): number {
  const { source, budget, depth, push } = ctx;
  const char = source[i]!,
    length = countRun(source, i, budget),
    before = source[i - 1] ?? ' ',
    after = source[i + length] ?? ' ';
  // One marker is emphasis, two strong, three both; a tilde strikes only doubled.
  const size = char === '~' ? (length >= 2 ? 2 : 0) : Math.min(length, 3);
  // Opens only against text, and an underscore never inside a word (snake_case).
  const canOpen = size > 0 && !/\s/.test(after) && !(char === '_' && WORD.test(before));
  const end = canOpen ? findClosingEmphasis(source, i + size, { char, size }, budget) : -1;
  if (end > i + size && !source.slice(i + size, end).includes('\n\n')) {
    const inner = readInline(source.slice(i + size, end), budget, depth + 1);
    push(wrapEmphasis(char, size, inner));
    return end + size;
  }
  push(text(char.repeat(length)));
  return i + length;
}

function tryInlineToken(ctx: InlineCtx, i: number, char: string): number {
  const { source, budget, push } = ctx;
  if (char === '\\') return tryEscape(source, i, budget, push);
  if (char === '$') return tryDollarMath(source, i, budget, push);
  if (char === '[') {
    const wiki = tryWikilink(ctx, i);
    if (wiki >= 0) return wiki;
  }
  if (char === '!' || char === '[') return tryLinkOrImage(ctx, i);
  if (char === '<') {
    const comment = tryHtmlComment(source, i, budget);
    if (comment >= 0) return comment;
    return tryAutolink(source, i, push);
  }
  if (char === 'h') return tryBareUrl(source, i, push);
  return -1;
}

function stepInline(ctx: InlineCtx, i: number): number {
  const { source, budget, push } = ctx;
  const char = source[i]!;
  if (char === '`') return readCodeSpan(source, i, budget, push);
  if (char === '*' || char === '_' || char === '~') return readEmphasis(ctx, i);
  if (char === '\n') {
    // Two trailing spaces break the line; otherwise a line end is a space.
    push(source.slice(Math.max(0, i - 2), i) === '  ' ? { t: 'br' } : text(' '));
    return i + 1;
  }
  const next = tryInlineToken(ctx, i, char);
  if (next >= 0) return next;
  push(text(char));
  return i + 1;
}

function makeInlinePusher(out: Inline[], budget: Budget): (node: Inline) => void {
  // Count emitted nodes, not characters appended to the same text node.
  return (node: Inline): void => {
    const last = out.at(-1);
    if (node.t === 'text' && !node.v) return;
    if (node.t === 'text' && last?.t === 'text') last.v += node.v;
    else {
      budget.node();
      out.push(node);
    }
  };
}

export function readInline(source: string, budget: Budget, depth: number): Inline[] {
  budget.enter(depth);
  budget.spend(source.length);
  const out: Inline[] = [];
  const push = makeInlinePusher(out, budget);
  const ctx: InlineCtx = { source, budget, depth, push };
  let i = 0;
  while (i < source.length) {
    // A paragraph's ordinary text is one slice, rather than one allocation and
    // concatenation per UTF-16 unit (especially costly near the 2 MiB file limit).
    PLAIN.lastIndex = i;
    const plain = PLAIN.exec(source);
    if (plain) {
      i = PLAIN.lastIndex;
      // Taken off here, not off all the text before the line end: that would copy it once a line.
      push(text(source[i] === '\n' ? trimSpaces(plain[0]) : plain[0]));
      continue;
    }
    i = stepInline(ctx, i);
  }
  const last = out.at(-1);
  if (last?.t === 'text') {
    last.v = last.v.trimEnd();
    if (!last.v) out.pop();
  }
  return out;
}
