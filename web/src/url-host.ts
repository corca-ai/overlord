// Where the host of a URL written out as text ends. src/file_state/url_host.rs reads
// recent links with the same code point lists and rules, and tests/bare-urls.json
// holds the cases both must agree on. Pure, so it can be unit tested.

type CodeRange = readonly [number, number];
const inRanges = (cp: number, ranges: readonly CodeRange[]): boolean => ranges.some(([a, b]) => a <= cp && cp <= b);
/** Hangul, Han, kana, Thai, Lao, Myanmar and Khmer, written without spaces: a
 *  particle or the next word can follow a host directly ("example.com에서",
 *  "example.comで", "example.comครับ"). */
const UNSPACED: readonly CodeRange[] = [
  [0x0e00, 0x0eff],
  [0x1000, 0x109f],
  [0x1100, 0x11ff],
  [0x1780, 0x17ff],
  [0x2e80, 0x2fdf],
  [0x3005, 0x3007],
  [0x3021, 0x3029],
  [0x3031, 0x3035],
  [0x3038, 0x303c],
  [0x3041, 0x30ff],
  [0x3131, 0x318e],
  [0x31f0, 0x31ff],
  [0x3400, 0x4dbf],
  [0x4e00, 0x9fff],
  [0xa960, 0xa97f],
  [0xac00, 0xd7ff],
  [0xf900, 0xfaff],
  [0xff66, 0xffdc],
  [0x20000, 0x3ffff],
];
/** What URL parsing reads as a dot, and joiners and invisible characters it keeps
 *  inside or drops from a label: a host cut there would be a different host. */
const HOST_JOINERS = [
  0xad, 0x180e, 0x200b, 0x200c, 0x200d, 0x2060, 0x2061, 0x2062, 0x2063, 0x2064, 0x206a, 0x206b, 0x206c, 0x206d, 0x206e,
  0x206f, 0x3002, 0xfeff, 0xff0e, 0xff61, 0x1bca0, 0x1bca1, 0x1bca2, 0x1bca3, 0x1d173, 0x1d174, 0x1d175, 0x1d176,
  0x1d177, 0x1d178, 0x1d179, 0x1d17a,
];

const isHostChar = (cp: number): boolean => /^[\p{L}\p{Nd}\p{M}._-]$/u.test(String.fromCodePoint(cp));
const isUnspaced = (cp: number): boolean => inRanges(cp, UNSPACED);
const isLabelChar = (cp: number): boolean => isHostChar(cp) && cp !== 0x2d && cp !== 0x2e && cp !== 0x5f;
function hasUnspaced(text: string): boolean {
  for (const ch of text) if (isUnspaced(ch.codePointAt(0)!)) return true;
  return false;
}

/** "user@host" and "token:secret@host": the host is not where the text starts. */
function userinfoEnd(rest: string): number {
  return /^[^\p{White_Space}/?#"<>@]*@/u.exec(rest)?.[0].length ?? 0;
}
/** The host characters at the start of `rest`, each with its UTF-16 offset. */
function hostRun(rest: string): { chars: { at: number; cp: number }[]; end: number } {
  const chars: { at: number; cp: number }[] = [];
  let end = 0;
  for (const ch of rest) {
    const cp = ch.codePointAt(0)!;
    if (!isHostChar(cp)) break;
    chars.push({ at: end, cp });
    end += ch.length;
  }
  return { chars, end };
}
function stopsInsideHost(rest: string, end: number): boolean {
  const stop = rest.codePointAt(end);
  if (rest[end] === '%') return true;
  if (stop === undefined || !HOST_JOINERS.includes(stop)) return false;
  const after = rest.codePointAt(end + String.fromCodePoint(stop).length);
  return after !== undefined && (after === 0x25 || isHostChar(after) || HOST_JOINERS.includes(after));
}
/** An unspaced script straight after another script's letter or digit, in the
 *  last label, is the sentence going on: the host ends there (`cut`). In an
 *  earlier label ("abc한국.kr") it may be part of the host when that script runs to
 *  the dot (`mixed`); when other letters follow it ("example.com에서v2.json") the
 *  end is unknown: null. */
function particleStart(
  rest: string,
  run: { chars: { at: number; cp: number }[]; end: number },
): { end: number; cut: boolean; mixed: boolean } | null {
  let mixed = false;
  for (let k = 1; k < run.chars.length; k++) {
    const { at, cp } = run.chars[k]!,
      prev = run.chars[k - 1]!.cp;
    if (!isUnspaced(cp) || isUnspaced(prev) || !isLabelChar(prev)) continue;
    const tail = rest.slice(at, run.end);
    if (!/\.[^.]/.test(tail)) return { end: at, cut: true, mixed };
    if (!onlyUnspaced(tail.slice(0, tail.indexOf('.')))) return null;
    mixed = true;
  }
  return { end: run.end, cut: false, mixed };
}
function onlyUnspaced(text: string): boolean {
  for (const ch of text) if (!isUnspaced(ch.codePointAt(0)!)) return false;
  return true;
}
/** A path or port after the host: "?", "#" or a bare ":" may close the sentence. */
const pathOrPortAt = (rest: string, end: number): boolean => rest[end] === '/' || /^:\d/.test(rest.slice(end));
function portEnd(rest: string, end: number): number {
  const port = /^:\d+/.exec(rest.slice(end));
  return port ? end + port[0].length : end;
}

/** The length of the host and port at the start of `rest`, or null when no host
 *  can be told apart from the text around it: a link to a different host is worse
 *  than none. */
function authorityEnd(rest: string): number | null {
  if (rest.startsWith('[')) {
    const ipv6 = /^\[[0-9a-fA-F:]+\]/.exec(rest);
    return ipv6 ? portEnd(rest, ipv6[0].length) : null;
  }
  if (userinfoEnd(rest)) return null;
  const run = hostRun(rest),
    host = particleStart(rest, run);
  if (!host?.end || (!host.cut && stopsInsideHost(rest, run.end))) return null;
  // A last label in an unspaced script ("도메인.한국에서") or such a script inside
  // an earlier label gives no sign of where the sentence starts, unless a path or
  // port follows the host.
  const name = rest.slice(0, host.end).replace(/\.+$/, '');
  if ((host.mixed || hasUnspaced(name.slice(name.lastIndexOf('.') + 1))) && !pathOrPortAt(rest, host.end)) return null;
  return portEnd(rest, host.end);
}

const URL_START = /https?:\/\//giu;
/** How far text that starts like an address but names no host reaches: to a
 *  space, a quote, bracket or comma, or punctuation beyond ASCII ("，", "。"), so
 *  that no address or path inside it is offered and a later one still is. */
function rejectedLength(rest: string): number {
  // Do not restart inside userinfo or an encoded host and expose a nested URL.
  let end = userinfoEnd(rest);
  for (const ch of rest.slice(end)) {
    const cp = ch.codePointAt(0)!;
    if (HOST_JOINERS.includes(cp) && rest[end + ch.length] === '%') {
      end += ch.length;
      continue;
    }
    if (/[\s"'`<>(),]/u.test(ch) || (cp >= 0x80 && !isHostChar(cp))) break;
    end += ch.length;
  }
  return end;
}
// Two stars or tildes are Markdown around the address.
const URL_PATH = /[/?#](?:(?!\*\*|~~)[\p{L}\p{Nd}\p{M}\-._~:/?#[\]@!$&'()*+,;=%])*/uy;

/** A Korean particle right behind a path ("…/pull/12를") belongs to the sentence. A name in that
 *  script ("/wiki/한국어") is more than one, and "?q=가" asks for it. */
const PATH_PARTICLE =
  /(?<=[A-Za-z0-9/])(?:에서는|에서도|이라는|입니다|으로|에는|에도|에서|까지|부터|처럼|보다|이고|이며|라는|을|를|은|는|이|가|의|와|과|도|만|로|에)[.,;:!?'*)\]]*$/u;

/** An address without what follows once the quote or star `before` it comes again:
 *  'https://a.example/x','https://a.example/y' */
function unquoted(url: string, before: string | undefined): string {
  const end = before === "'" || before === '*' ? url.indexOf(before) : -1;
  return end < 0 ? url : url.slice(0, end);
}

/** The address that starts at `index` with a scheme of `scheme` characters. */
export function urlAt(text: string, index: number, scheme: number): { url: string | null; end: number } {
  const from = index + scheme,
    auth = authorityEnd(text.slice(from));
  if (auth === null) return { url: null, end: from + rejectedLength(text.slice(from)) };
  URL_PATH.lastIndex = from + auth;
  const end = URL_PATH.test(text) ? URL_PATH.lastIndex : from + auth,
    whole = unquoted(text.slice(index, end), text[index - 1]),
    particle = PATH_PARTICLE.exec(whole.slice(scheme + auth)),
    url = particle ? whole.slice(0, scheme + auth + particle.index) : whole;
  return { url, end: index + url.length };
}

/** The http(s) addresses written out in `text`, before the sentence's
 *  punctuation is trimmed. `url` is null where the text starts like an address
 *  but names no host that can be told apart; `end` then says how far it reaches. */
export function bareUrls(text: string): { index: number; url: string | null; end: number }[] {
  const found: { index: number; url: string | null; end: number }[] = [];
  let consumed = 0;
  for (const start of text.matchAll(URL_START)) {
    if (start.index < consumed) continue;
    const { url, end } = urlAt(text, start.index, start[0].length);
    consumed = end;
    found.push({ index: start.index, url, end });
  }
  return found;
}
