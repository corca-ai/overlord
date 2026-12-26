import { record } from './protocol';

export interface TerminalRoute {
  host: string;
  pane: string;
}

export interface FileRoute {
  path: string;
  line: number;
  preview: boolean;
}

export interface DrawerRoute {
  tab: 'changes' | 'files';
  dir: string;
  diff: string;
  since?: number;
}

function encodeDrawerQuery(params: URLSearchParams, drawer: DrawerRoute): void {
  params.set('drawer', drawer.tab);
  if (drawer.tab === 'files' && drawer.dir) params.set('dir', drawer.dir);
  if (drawer.tab === 'changes' && drawer.diff) {
    params.set('diff', drawer.diff);
    if (drawer.since && drawer.since > 0) params.set('since', String(drawer.since));
  }
}

/** `file=...[&line=N][&preview=1]`: the query naming an open file, as `parseFileQuery` reads it back. */
export function fileSearch(file: { path: string; line?: number; preview?: boolean }): string {
  const params = new URLSearchParams({ file: file.path });
  if (file.line && file.line > 0) params.set('line', String(file.line));
  if (file.preview) params.set('preview', '1');
  return params.toString();
}

/** Encodes a file that belongs to no terminal into `/f/<host>?file=...`. */
export const filePagePath = (host: string, file: FileRoute): string =>
  `/f/${encodeURIComponent(host)}?${fileSearch(file)}`;

function encodeOverlayQuery(
  file?: { path: string; line?: number; preview?: boolean } | null,
  drawer?: DrawerRoute | null,
): string {
  if (file?.path) return fileSearch(file);
  const params = new URLSearchParams();
  if (drawer) encodeDrawerQuery(params, drawer);
  return params.toString();
}

/** Encodes a terminal selection (and optional open file or drawer) into `/t/<host>/<paneId>[?...]`. */
export function terminalPath(
  host: string,
  pane: string,
  file?: { path: string; line?: number; preview?: boolean } | null,
  drawer?: DrawerRoute | null,
): string {
  const id = pane.startsWith('%') ? pane.slice(1) : pane;
  const base = `/t/${encodeURIComponent(host)}/${encodeURIComponent(id)}`;
  const q = encodeOverlayQuery(file, drawer);
  return q ? `${base}?${q}` : base;
}

/** Parses `?file=...&line=...&preview=1` back into a file route. */
export function parseFileQuery(search: string): FileRoute | null {
  const params = new URLSearchParams(search);
  const path = params.get('file')?.trim() ?? '';
  if (!path) return null;
  const rawLine = Number(params.get('line') ?? '0');
  const line = Number.isInteger(rawLine) && rawLine > 0 ? rawLine : 0;
  const preview = params.get('preview') === '1';
  return { path, line, preview };
}

/** Parses `?drawer=changes|files[&dir=...][&diff=...]` back into a drawer route. */
export function parseDrawerQuery(search: string): DrawerRoute | null {
  const params = new URLSearchParams(search);
  const tab = params.get('drawer');
  if (tab !== 'changes' && tab !== 'files') return null;
  const dir = tab === 'files' ? (params.get('dir')?.trim() ?? '') : '';
  const diff = tab === 'changes' ? (params.get('diff')?.trim() ?? '') : '';
  const rawSince = tab === 'changes' && diff ? Number(params.get('since') ?? '0') : 0;
  const since = Number.isInteger(rawSince) && rawSince > 0 ? rawSince : undefined;
  return since ? { tab, dir, diff, since } : { tab, dir, diff };
}

/** How many pages of this one lie behind the present entry; the browser itself does not tell. */
const depth = (): number => {
  const held = record(globalThis.history?.state ?? {})['depth'];
  return typeof held === 'number' ? held : 0;
};
let lastDepth = depth();
function enter(url: string, state: Record<string, unknown>, replace: boolean): void {
  lastDepth = depth() + (replace ? 0 : 1);
  const kept = { ...state, depth: lastDepth };
  if (replace) history.replaceState(kept, '', url);
  else history.pushState(kept, '', url);
}

/** Pushes or replaces browser history when the URL actually changes. */
export function syncHistory(url: string, state: Record<string, unknown>, replace = false): void {
  if (location.pathname + location.search !== url) enter(url, state, replace);
}

/** Lays the list under the page of a terminal that was opened by its address, for Back to lead to. */
export function layListUnder(state: Record<string, unknown>): void {
  const url = location.pathname + location.search;
  enter('/', { list: true }, true);
  enter(url, state, false);
}

/** After the browser moved in the history: whether it went back. */
export function wentBack(): boolean {
  const before = lastDepth;
  lastDepth = depth();
  return lastDepth < before;
}

/** Parses `/f/<host>` into the host name: the page of a file that belongs to no terminal,
 *  `/f/<host>?file=<absolute path>[&line=N][&preview=1]`, with the query of `parseFileQuery`. */
export function parseFilePage(pathname: string): string | null {
  const match = /^\/f\/([^/]+)\/?$/.exec(pathname);
  if (!match) return null;
  try {
    return decodeURIComponent(match[1]!) || null;
  } catch {
    return null;
  }
}

/** Parses `/t/<host>/<paneId>` back into a host name and tmux pane ID (e.g. `%0`). */
export function parseRoute(pathname: string): TerminalRoute | null {
  const match = /^\/t\/([^/]+)\/([^/]+)\/?$/.exec(pathname);
  if (!match) return null;
  try {
    const host = decodeURIComponent(match[1]!);
    const raw = decodeURIComponent(match[2]!);
    if (!host || !raw) return null;
    const pane = /^\d+$/.test(raw) ? `%${raw}` : raw;
    return { host, pane };
  } catch {
    return null;
  }
}
