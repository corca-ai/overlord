// The host's answer about a file named on a terminal, and how its bytes may be
// shown. Pure, so it can be unit tested.
import { api, headers, record, text, number } from './protocol';
import { fileClass } from './links';

/** Persisted scroll offsets for open file previews across terminal switches. */
export const previewScrolls = new Map<string, number>();

export interface FileInfo {
  path: string;
  size: number;
  kind: 'image' | 'pdf' | 'text';
  mime: string;
  previewable: boolean;
}

/** `null`: the host has no such file (or none it would show). */
export function parseFileInfo(value: unknown): FileInfo | null {
  const r = record(value);
  if (r['exists'] !== true) return null;
  const kind = text(r['kind']);
  if (kind !== 'image' && kind !== 'pdf' && kind !== 'text') throw Error('invalid file kind');
  return {
    path: text(r['path']),
    size: number(r['size']),
    kind,
    mime: text(r['mime']),
    previewable: r['previewable'] === true,
  };
}

/** Without a pane (`''`) the path must be absolute: the host has no directory to resolve it against. */
export const fileQuery = (pane: string, path: string, meta = false): string =>
  `/api/file?${pane ? `pane=${encodeURIComponent(pane)}&` : ''}path=${encodeURIComponent(path)}${meta ? '&meta=1' : ''}`;

export function viewUrl(baseUrl: string, pane: string, path: string): string {
  const id = pane.startsWith('%') ? pane.slice(1) : pane;
  const encoded = path.replace(/^\/+/, '').split('/').map(encodeURIComponent).join('/');
  return `${baseUrl.replace(/\/+$/, '')}/view/${encodeURIComponent(id)}/${encoded}`;
}

/** Obtain a scoped preview address from the trusted dashboard, never from a frame navigation. */
export async function grantPreview(baseUrl: string, target: string): Promise<string> {
  const path = target.slice(baseUrl.replace(/\/+$/, '').length);
  const answer = record(
    await api(baseUrl, '/api/preview-capability', {
      method: 'POST',
      headers,
      body: JSON.stringify({ target: path }),
    }),
  );
  return baseUrl.replace(/\/+$/, '') + text(answer['url']);
}

const IMAGES: readonly string[] = ['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/svg+xml'];
/** The type the fetched bytes are given in this page, whatever the host called
 *  them. Documents are text, never markup: a blob shares this page's origin, and
 *  this page can type into agents. */
export function shownType(info: FileInfo): string {
  if (info.kind === 'pdf') return 'application/pdf';
  if (info.kind === 'image' && IMAGES.includes(info.mime)) return info.mime;
  return info.kind === 'image' ? 'application/octet-stream' : 'text/plain;charset=utf-8';
}
/** Whether those bytes may also be opened as a page of their own. An SVG may not:
 *  as a document, unlike as an image, it runs its scripts. */
export const opensInTab = (info: FileInfo): boolean =>
  shownType(info) !== 'image/svg+xml' && shownType(info) !== 'application/octet-stream';

/** How a file is laid out in the preview. Markdown, HTML and source are text the host
 *  serves like any other; the name says which. */
export type View = 'image' | 'pdf' | 'html' | 'markdown' | 'code' | 'text';
export function viewOf(info: FileInfo): View {
  if (info.kind !== 'text') return info.kind;
  if (/\.html?$/i.test(info.path)) return 'html';
  return /\.(?:md|markdown)$/i.test(info.path) ? 'markdown' : fileClass(info.path) === 'source' ? 'code' : 'text';
}

/** What the preview panel shows: a file from the host, or text taken from the terminal. */
export interface Shown {
  title: string;
  detail: string;
  /** The file's full path, offered for copying; '' when this is not a file. */
  path: string;
  /** Host-reported MIME type, forwarded to sandboxed previewer extensions. */
  mime?: string;
  view: View;
  status: 'loading' | 'ready' | 'failed';
  note: string;
  /** An object URL of the bytes, typed by `shownType`; '' until loaded or when there are none. */
  src: string;
  /** Direct sandboxed `/view/` URL for HTML documents so relative JS/CSS/images resolve in a new tab. */
  tabUrl?: string;
  blob: Blob | null;
  text: string;
  /** Content ETag from GET /api/file for optimistic concurrency checks on save. */
  etag?: string;
  /** The line to show first in source, from 1; 0 for none. */
  line: number;
  /** Whether `src` may be opened as a page of its own. */
  tab: boolean;
  /** Start at the end, as a terminal does. */
  bottom: boolean;
}

export type SaveResult = { ok: true; etag: string } | { ok: false; conflict: true; etag: string };

export const baseName = (path: string): string => path.slice(path.lastIndexOf('/') + 1) || path;
export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB'];
  let value = bytes / 1024,
    unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit++;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]!}`;
}
