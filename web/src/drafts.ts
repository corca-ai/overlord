// Edits not saved yet, by host and file. The panel that holds them gives way to another
// file, a diff or the list without asking; they are there again when the file is opened.
// A phone ends a page in the background without a word, so a copy is kept on the device.

interface Draft {
  text: string;
  /** Of the file the edits were made to: if it changed since, saving asks first. */
  etag: string;
}
const STORE = 'overlord-draft:';
const KEEP_MS = 14 * 24 * 60 * 60 * 1000;
/** In characters, all together: a site may store about five million. */
const ROOM = 1_000_000;

const drafts = new Map<string, Draft>();
const unwritten = new Set<string>();
let writing: ReturnType<typeof setTimeout> | undefined;
const key = (url: string, path: string): string => `${url}|${path}`;

const warn = (e: Event): void => {
  e.preventDefault();
};
/** The browser asks before it leaves the page, but only while something would be lost. */
function guard(): void {
  if (drafts.size) window.addEventListener('beforeunload', warn);
  else window.removeEventListener('beforeunload', warn);
}

function parse(raw: string | null): (Draft & { at: number }) | null {
  try {
    const v = JSON.parse(raw ?? 'null') as Record<string, unknown> | null;
    const [text, etag, at] = [v?.['text'], v?.['etag'], v?.['at']];
    if (typeof text !== 'string' || typeof etag !== 'string' || typeof at !== 'number') return null;
    return Date.now() - at < KEEP_MS ? { text, etag, at } : null;
  } catch {
    return null;
  }
}

/** Removes what is too old, and the oldest until `needed` characters have room in place of `own`. */
function makeRoom(own: string, needed: number): void {
  const names = Object.keys(localStorage).filter((name) => name.startsWith(STORE) && name !== own);
  const kept = names.map((name) => {
    const raw = localStorage.getItem(name) ?? '';
    return { name, size: raw.length, at: parse(raw)?.at ?? 0 };
  });
  let total = kept.reduce((sum, { size }) => sum + size, needed);
  for (const { name, size, at } of kept.sort((a, b) => a.at - b.at)) {
    if (at && total <= ROOM) return;
    localStorage.removeItem(name);
    total -= size;
  }
}

/** An earlier draft stays where the new one has no room: it is better than none. */
function write(id: string): void {
  try {
    const draft = drafts.get(id);
    if (!draft) {
      localStorage.removeItem(STORE + id);
      return;
    }
    const value = JSON.stringify({ ...draft, at: Date.now() });
    if (value.length > ROOM) return;
    makeRoom(STORE + id, value.length);
    localStorage.setItem(STORE + id, value);
  } catch {
    /* localStorage unavailable or full */
  }
}

function writeAll(): void {
  clearTimeout(writing);
  writing = undefined;
  for (const id of unwritten) write(id);
  unwritten.clear();
}
const hidden = (): void => {
  if (document.hidden) writeAll();
};

function stored(id: string): Draft | undefined {
  try {
    return parse(localStorage.getItem(STORE + id)) ?? undefined;
  } catch {
    return undefined;
  }
}

export function draftOf(url: string, path: string): Draft | undefined {
  const id = key(url, path);
  return drafts.get(id) ?? (unwritten.has(id) ? undefined : stored(id));
}

export function keepDraft(url: string, path: string, draft: Draft): void {
  const id = key(url, path);
  drafts.set(id, draft);
  unwritten.add(id);
  writing ??= setTimeout(writeAll, 1000);
  // Once each, however often it is asked for.
  document.addEventListener('visibilitychange', hidden);
  window.addEventListener('pagehide', writeAll);
  guard();
}

/** With `text`, only if that is still what is kept: more may have been typed meanwhile. */
export function dropDraft(url: string, path: string, text?: string): void {
  if (text !== undefined && draftOf(url, path)?.text !== text) return;
  const id = key(url, path);
  drafts.delete(id);
  unwritten.delete(id);
  write(id);
  guard();
}
