import { decodeFile, type FileText } from './file-text';
import { fileQuery } from './files';
import type { SaveResult } from './files';
import { api, headers, record } from './protocol';
import type { Snapshot, StreamStatus } from './protocol';
import type { TerminalCommand } from './terminal-input';

export interface PaintFrame {
  text: string;
  wrap: boolean;
  fit: boolean;
  fontSize: number;
  lineHeight: number;
  w: number;
  h: number;
  cw: number;
  ch: number;
  dpr: number;
  cx: number;
  cy: number;
  cv: number;
}

export function buildPaintFrame(
  snap: Snapshot,
  opts: { wrap: boolean; fit: boolean; fontSize: number; lineHeight: number; cw: number; ch: number; dpr: number },
): PaintFrame {
  const c = snap.cursor;
  return {
    text: snap.text,
    wrap: opts.wrap,
    fit: opts.fit,
    fontSize: opts.fontSize,
    lineHeight: opts.lineHeight,
    w: snap.width,
    h: snap.height,
    cw: opts.cw,
    ch: opts.ch,
    dpr: opts.dpr,
    cx: c?.x ?? -1,
    cy: c?.y ?? -1,
    cv: c ? (c.visible ? 1 : 0) : -1,
  };
}

export function samePaintFrame(a: PaintFrame | null, b: PaintFrame): boolean {
  if (a === null) return false;
  return (
    a.text === b.text &&
    a.wrap === b.wrap &&
    a.fit === b.fit &&
    a.fontSize === b.fontSize &&
    a.lineHeight === b.lineHeight &&
    a.w === b.w &&
    a.h === b.h &&
    a.cw === b.cw &&
    a.ch === b.ch &&
    a.dpr === b.dpr &&
    a.cx === b.cx &&
    a.cy === b.cy &&
    a.cv === b.cv
  );
}

export function computeLinkMenuPosition(
  boxes: readonly { top: number; height: number }[],
  originTop: number,
  frame: { left: number; top: number; width: number },
  pointerX: number,
): { left: number; top: number; below: boolean } | null {
  if (!boxes.length) return null;
  const top = originTop + Math.min(...boxes.map((b) => b.top)) - frame.top;
  const bottom = originTop + Math.max(...boxes.map((b) => b.top + b.height)) - frame.top;
  const half = Math.min(150, frame.width / 2 - 6);
  const below = top < 84;
  return {
    left: Math.max(half + 6, Math.min(frame.width - half - 6, pointerX - frame.left)),
    top: below ? bottom + 6 : top - 6,
    below,
  };
}

export function httpFileError(statusCode: number): string {
  if (statusCode === 404) return 'File not found';
  if (statusCode === 413) return 'Too large to preview';
  return `HTTP ${statusCode}`;
}

export function isViewportSettled(opts: {
  resize: boolean;
  status: StreamStatus;
  snapW: number;
  snapH: number;
  cols: number;
  rows: number;
}): boolean {
  return !opts.resize || opts.status === 'polling' || (opts.snapW === opts.cols && opts.snapH === opts.rows);
}

export function shouldWaitForResize(opts: {
  resize: boolean;
  status: StreamStatus;
  preview: boolean;
  revealed: boolean;
  promoting: boolean;
  snapW: number;
  snapH: number;
  cols: number;
  rows: number;
}): boolean {
  // Keep the last physical frame while a tablet/keyboard resize is in flight.
  // Reflowing the old PTY into the new column count corrupts a TUI's layout.
  // Polling has no viewer token, so the pane cannot be given this view's size:
  // waiting for it would drop every polled frame. Show those at the pane's own
  // size (wrapped locally).
  if (!opts.resize || opts.status === 'polling' || (opts.preview && opts.revealed && !opts.promoting)) return false;
  return opts.snapW !== opts.cols || opts.snapH !== opts.rows;
}

export function detailNotice(connectionNotice: string, host: string, queued: number, message: string): string {
  if (connectionNotice) return connectionNotice;
  if (queued > 0) return `${host}: Reconnecting… (${queued} buffered)`;
  return message ? `${host}: ${message}` : '';
}

export function holdTouchSelection(): void {
  // The finger is still down: Safari goes on to select the text now under
  // it, in the panel that just opened. Nothing was meant to be selected, so
  // nothing is selectable until the finger has left.
  const root = document.documentElement;
  const ends = ['touchend', 'touchcancel', 'pointerup', 'pointercancel'];
  let done = false;
  let fallback: ReturnType<typeof setTimeout>;
  const lifted = (): void => {
    if (done) return;
    done = true;
    clearTimeout(fallback);
    for (const type of ends) document.removeEventListener(type, lifted, true);
    setTimeout(() => {
      root.classList.remove('touch-held');
      getSelection()?.removeAllRanges();
    }, 350);
  };
  root.classList.add('touch-held');
  for (const type of ends) document.addEventListener(type, lifted, true);
  fallback = setTimeout(lifted, 10_000); // never left on, whatever becomes of the touch
}

const SAVE_LIMIT_MS = 30_000;

export async function postFileSave(
  url: string,
  opts: { pane: string; path: string; content: string; expectedEtag?: string | undefined; force?: boolean },
): Promise<{ result: SaveResult; size?: number }> {
  const response = await fetch(url + '/api/file', {
    method: 'POST',
    headers,
    // Without an answer nothing else could be saved either. Saving again does no harm.
    signal: AbortSignal.timeout(SAVE_LIMIT_MS),
    body: JSON.stringify({
      pane: opts.pane,
      path: opts.path,
      content: opts.content,
      ...(opts.expectedEtag ? { expected_etag: opts.expectedEtag } : {}),
      force: opts.force ?? false,
    }),
  });
  const data: unknown = await response.json().catch(() => null);
  const obj = typeof data === 'object' && data !== null ? (data as Record<string, unknown>) : {};
  const etag = typeof obj['etag'] === 'string' ? obj['etag'] : '';
  if (response.status === 409) return { result: { ok: false, conflict: true, etag } };
  if (!response.ok) throw new Error(typeof obj['error'] === 'string' ? obj['error'] : `HTTP ${response.status}`);
  if (data === null) throw new Error('No answer: save again');
  const size = typeof obj['size'] === 'number' ? obj['size'] : new TextEncoder().encode(opts.content).byteLength;
  return { result: { ok: true, etag }, size };
}

export async function postKeys(url: string, pane: string, id: string, body: TerminalCommand): Promise<void> {
  // A long paste may take a phone longer to upload than a key ever needs.
  const limit = 'text' in body && body.text.length > 16_384 ? 60_000 : 6000;
  await api(url, '/api/keys', { method: 'POST', headers, body: JSON.stringify({ pane, id, ...body }) }, limit);
}

export async function fetchFileText(
  url: string,
  pane: string,
  path: string,
): Promise<FileText & { etag: string; bytes: ArrayBuffer }> {
  const response = await fetch(url + fileQuery(pane, path), { signal: AbortSignal.timeout(30_000) });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const bytes = await response.arrayBuffer();
  return { ...decodeFile(bytes), etag: response.headers.get('ETag') ?? '', bytes };
}

const NON_DIFF_EXT = /\.(?:png|jpe?g|gif|webp|svg|pdf)$/i;

export async function findGitDiffPath(
  url: string,
  pane: string,
  target: string,
  sinceMs?: number,
): Promise<{ path: string; since?: number } | null> {
  if (NON_DIFF_EXT.test(target)) return null;
  try {
    const since = sinceMs && sinceMs > 0 ? Math.floor(sinceMs) : 0;
    const q = `pane=${encodeURIComponent(pane)}&path=${encodeURIComponent(target)}${since ? `&since=${since}` : ''}`;
    const res = record(await api(url, `/api/git-diff?${q}`));
    const diff = typeof res['diff'] === 'string' ? res['diff'] : '';
    const path = typeof res['path'] === 'string' ? res['path'] : '';
    if (!diff || !path) return null;
    return res['committed'] === true && since ? { path, since } : { path };
  } catch {
    return null;
  }
}
