import { record } from './protocol';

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

export function parentDir(dir: string): string {
  const idx = dir.lastIndexOf('/');
  return idx < 0 ? '' : dir.slice(0, idx);
}

/** Every folder from the first inside the project down to `dir`. */
export function pathParts(dir: string): { name: string; dir: string }[] {
  if (!dir) return [];
  const names = dir.split('/');
  return names.map((name, i) => ({ name, dir: names.slice(0, i + 1).join('/') }));
}

export function diffLineClass(line: string): string {
  if (line.startsWith('@@')) return 'hunk';
  if (line.startsWith('+++') || line.startsWith('---')) return 'meta';
  if (line.startsWith('+')) return 'add';
  if (line.startsWith('-')) return 'del';
  return '';
}
