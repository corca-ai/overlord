import { isCoarsePointer } from './dom-guards';
import { baseName, PREVIEW_DOC_EXT } from './files';
import { api, record } from './protocol';

export interface GitFile {
  path: string;
  abs: string;
  status: string;
  previewable: boolean;
}

export interface FileEntry {
  name: string;
  rel: string;
  path: string;
  is_dir: boolean;
  previewable: boolean;
}

function str(v: unknown, fallback = ''): string {
  return typeof v === 'string' ? v : fallback;
}

export function parseGitFiles(raw: unknown): GitFile[] {
  if (!Array.isArray(raw)) return [];
  return raw.map((item) => {
    const r = record(item);
    return {
      path: str(r['path']),
      abs: str(r['abs']),
      status: str(r['status'], 'M'),
      previewable: r['previewable'] === true,
    };
  });
}

export function parseFileEntries(raw: unknown): FileEntry[] {
  if (!Array.isArray(raw)) return [];
  return raw.map((item) => {
    const r = record(item);
    return {
      name: str(r['name']),
      rel: str(r['rel']),
      path: str(r['path']),
      is_dir: r['is_dir'] === true,
      previewable: r['previewable'] === true,
    };
  });
}

/** What a folder of the project has in it; '' is the project itself. */
export async function listFolder(url: string, pane: string, dir: string): Promise<FileEntry[]> {
  const params = `pane=${encodeURIComponent(pane)}&dir=${encodeURIComponent(dir)}&q=`;
  return parseFileEntries(record(await api(url, `/api/files?${params}`))['entries']);
}

/** On a phone a document is opened to be read: rendered, not in the editor with the keyboard up. */
export const readFirst = (path: string): boolean | undefined =>
  isCoarsePointer() && PREVIEW_DOC_EXT.test(path) ? true : undefined;

/** Folders are named from the project, or outside it by their whole path. */
export const isOutside = (dir: string): boolean => dir.startsWith('/');

/** Where a file lies: the way to it from the folder `project`, or its whole path when it is elsewhere. */
export function placeOf(project: string, path: string): { root: string; dir: string } {
  const base = project.replace(/\/+$/, '');
  if (!base || !path.startsWith(`${base}/`)) return { root: '/', dir: path };
  return { root: baseName(base), dir: path.slice(base.length + 1) };
}

export function parentDir(dir: string): string {
  const idx = dir.lastIndexOf('/');
  if (idx === 0) return '/';
  return idx < 0 ? '' : dir.slice(0, idx);
}

/** Every folder from the first inside the project, or inside `/`, down to `dir`. */
export function pathParts(dir: string): { name: string; dir: string }[] {
  const names = dir.split('/').filter(Boolean),
    lead = isOutside(dir) ? '/' : '';
  return names.map((name, i) => ({ name, dir: lead + names.slice(0, i + 1).join('/') }));
}

/** The lines of a diff in runs of 100, which a browser lays out only as they come near. Only
 *  before the first hunk do `---` and `+++` name files; after it they are changed lines. */
export function diffRuns(diff: string): { line: string; kind: string }[][] {
  const runs: { line: string; kind: string }[][] = [];
  let inHunk = false;
  diff.split('\n').forEach((line, i) => {
    if (i % 100 === 0) runs.push([]);
    if (line.startsWith('@@')) inHunk = true;
    else if (line.startsWith('diff ')) inHunk = false;
    runs.at(-1)!.push({ line, kind: diffLineClass(inHunk && /^[+-]/.test(line) ? line[0]! : line) });
  });
  return runs;
}

function diffLineClass(line: string): string {
  if (line.startsWith('@@')) return 'hunk';
  if (line.startsWith('+++') || line.startsWith('---')) return 'meta';
  if (line.startsWith('+')) return 'add';
  if (line.startsWith('-')) return 'del';
  return '';
}
