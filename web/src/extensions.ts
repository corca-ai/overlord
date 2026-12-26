import { api } from './protocol';

type ExtensionKind = 'agent' | 'quota' | 'notifier' | 'previewer';
type ConfigFieldType = 'bool' | 'string' | 'number';

interface PublicConfigField {
  spec: { type: ConfigFieldType; secret: boolean; label: string | null };
  value: boolean | string | number | null;
  configured: boolean;
}

export interface PublicExtension {
  id: string;
  kind: ExtensionKind;
  builtin: boolean;
  enabled: boolean;
  description: string | null;
  command: string | null;
  globs: string[];
  entry: string | null;
  icon_svg: string | null;
  accent_color: string | null;
  missing_requires: string[];
  last_error: string | null;
  config: Record<string, PublicConfigField>;
}

export interface Capabilities {
  api_version: number;
  voice: boolean;
  extensions: PublicExtension[];
}

const VALID_KINDS = new Set<string>(['agent', 'quota', 'notifier', 'previewer']);
const VALID_FIELD_TYPES = new Set<string>(['bool', 'string', 'number']);
const HEADERS = { 'Content-Type': 'application/json', 'X-Overlord': '1' };

function asObject(raw: unknown): Record<string, unknown> | null {
  return raw && typeof raw === 'object' && !Array.isArray(raw) ? (raw as Record<string, unknown>) : null;
}

function parseConfigField(raw: unknown): PublicConfigField | null {
  const obj = asObject(raw);
  const spec = asObject(obj?.['spec']);
  const type = typeof spec?.['type'] === 'string' && VALID_FIELD_TYPES.has(spec['type']) ? spec['type'] : null;
  if (!obj || !spec || !type) return null;
  const val = obj['value'];
  const parsed = typeof val === 'boolean' || typeof val === 'string' || typeof val === 'number' ? val : null;
  return {
    spec: {
      type: type as ConfigFieldType,
      secret: spec['secret'] === true,
      label: typeof spec['label'] === 'string' ? spec['label'] : null,
    },
    value: spec['secret'] === true ? null : parsed,
    configured: obj['configured'] === true,
  };
}

function parseConfigMap(raw: unknown): Record<string, PublicConfigField> {
  const obj = asObject(raw);
  if (!obj) return {};
  const out: Record<string, PublicConfigField> = {};
  for (const [k, v] of Object.entries(obj)) {
    const field = parseConfigField(v);
    if (field) out[k] = field;
  }
  return out;
}

function stringList(raw: unknown): string[] {
  return Array.isArray(raw) ? raw.filter((v): v is string => typeof v === 'string') : [];
}

function optString(raw: unknown): string | null {
  return typeof raw === 'string' ? raw : null;
}

function parseExtension(raw: unknown): PublicExtension | null {
  const o = asObject(raw);
  const id = optString(o?.['id']);
  const kind = optString(o?.['kind']);
  if (!o || !id || !kind || !VALID_KINDS.has(kind)) return null;
  return {
    id,
    kind: kind as ExtensionKind,
    builtin: o['builtin'] === true,
    enabled: o['enabled'] === true,
    description: optString(o['description']),
    command: optString(o['command']),
    globs: stringList(o['globs']),
    entry: optString(o['entry']),
    icon_svg: optString(o['icon_svg']),
    accent_color: optString(o['accent_color']),
    missing_requires: stringList(o['missing_requires']),
    last_error: optString(o['last_error']),
    config: parseConfigMap(o['config']),
  };
}

export function parseCapabilities(raw: unknown): Capabilities {
  const o = asObject(raw);
  const apiVersion = typeof o?.['api_version'] === 'number' ? o['api_version'] : 1;
  const list = Array.isArray(o?.['extensions']) ? o['extensions'] : [];
  const extensions = list.map(parseExtension).filter((e): e is PublicExtension => e !== null);
  return { api_version: apiVersion, voice: o?.['voice'] === true, extensions };
}

const capCache = new Map<string, { caps: Capabilities; at: number }>();
const capInflight = new Map<string, Promise<Capabilities | null>>();
const capListeners = new Map<string, Set<(caps: Capabilities) => void>>();
const CAP_TTL_MS = 30_000;

function storeCapabilities(baseUrl: string, caps: Capabilities): Capabilities {
  const key = baseUrl.replace(/\/+$/, '');
  capCache.set(key, { caps, at: Date.now() });
  capListeners.get(key)?.forEach((fn) => {
    fn(caps);
  });
  return caps;
}

export function subscribeCapabilities(baseUrl: string, fn: (caps: Capabilities) => void): () => void {
  const key = baseUrl.replace(/\/+$/, '');
  let set = capListeners.get(key);
  if (!set) {
    set = new Set();
    capListeners.set(key, set);
  }
  set.add(fn);
  return () => {
    set.delete(fn);
    if (set.size === 0) capListeners.delete(key);
  };
}

export async function fetchCapabilities(baseUrl = ''): Promise<Capabilities> {
  return storeCapabilities(baseUrl, parseCapabilities(await api(baseUrl, '/api/capabilities')));
}

export async function getHostCapabilities(baseUrl = ''): Promise<Capabilities | null> {
  const key = baseUrl.replace(/\/+$/, '');
  const cached = capCache.get(key);
  if (cached && Date.now() - cached.at < CAP_TTL_MS) return cached.caps;
  let pending = capInflight.get(key);
  if (!pending) {
    pending = fetchCapabilities(key)
      .catch(() => null)
      .finally(() => {
        capInflight.delete(key);
      });
    capInflight.set(key, pending);
  }
  return pending;
}

export async function reloadExtensions(baseUrl = ''): Promise<Capabilities> {
  return storeCapabilities(
    baseUrl,
    parseCapabilities(await api(baseUrl, '/api/ext/reload', { method: 'POST', headers: HEADERS, body: '{}' })),
  );
}

export interface ExtensionPatch {
  id: string;
  enabled?: boolean;
  config?: Record<string, boolean | string | number | null>;
  secrets?: Record<string, string>;
}

export async function updateExtensionConfig(patch: ExtensionPatch, baseUrl = ''): Promise<Capabilities> {
  return storeCapabilities(
    baseUrl,
    parseCapabilities(
      await api(baseUrl, '/api/ext/config', { method: 'POST', headers: HEADERS, body: JSON.stringify(patch) }),
    ),
  );
}

function matchSegment(pattern: string, text: string): boolean {
  let pi = 0,
    ti = 0,
    star = -1,
    mark = 0;
  while (ti < text.length) {
    if (pi < pattern.length && (pattern[pi] === '?' || pattern[pi] === text[ti])) {
      pi++;
      ti++;
    } else if (pi < pattern.length && pattern[pi] === '*') {
      star = pi++;
      mark = ti;
    } else if (star !== -1) {
      pi = star + 1;
      ti = ++mark;
    } else {
      return false;
    }
  }
  while (pi < pattern.length && pattern[pi] === '*') pi++;
  return pi === pattern.length;
}

/** Linear-time `*` / `?` glob matcher where `*` stays within a single path segment. A pattern that
 *  does not start at the root is about the end of the path. */
export function matchGlob(pattern: string, path: string): boolean {
  const p = pattern.toLowerCase();
  const t = path.toLowerCase();
  if (!p.includes('/')) return matchSegment(p, t.split('/').at(-1) ?? t);
  const pParts = p.split('/');
  const tParts = t.split('/');
  if (!p.startsWith('/')) tParts.splice(0, tParts.length - pParts.length);
  return pParts.length === tParts.length && pParts.every((seg, i) => matchSegment(seg, tParts[i] ?? ''));
}

export function findPreviewerExtension(caps: Capabilities | null, path: string): PublicExtension | null {
  if (!caps) return null;
  for (const ext of caps.extensions) {
    if (ext.kind === 'previewer' && ext.enabled && ext.entry && ext.globs.some((g) => matchGlob(g, path))) {
      return ext;
    }
  }
  return null;
}

const VALID_EXT_ID = /^[a-z0-9][a-z0-9_-]*$/;

export function previewerFrameUrl(baseUrl: string, ext: PublicExtension): string | null {
  if (ext.kind !== 'previewer' || !ext.enabled || !ext.entry || !VALID_EXT_ID.test(ext.id)) return null;
  const segments = ext.entry.replace(/^\/+/, '').split('/').filter(Boolean);
  if (segments.length === 0 || segments.some((s) => s === '.' || s === '..' || s.startsWith('.'))) return null;
  const base = baseUrl.replace(/\/+$/, '');
  const encoded = segments.map(encodeURIComponent).join('/');
  return `${base}/ext/${encodeURIComponent(ext.id)}/${encoded}`;
}

function normalizePosix(raw: string): string | null {
  if (!raw.startsWith('/') || raw.includes('\0')) return null;
  const out: string[] = [];
  for (const seg of raw.split('/')) {
    if (!seg || seg === '.') continue;
    if (seg === '..') {
      if (out.length === 0) return null;
      out.pop();
    } else {
      out.push(seg);
    }
  }
  return '/' + out.join('/');
}

/** Resolves a previewer `open-file` request against the open file's directory and confines it within `cwd`. */
export function resolveSafeOpenPath(requested: string, currentFile: string, cwd: string): string | null {
  const trimmed = requested.trim();
  if (!trimmed || trimmed.startsWith('~') || trimmed.includes('\0')) return null;
  const baseDir = currentFile.includes('/') ? currentFile.slice(0, currentFile.lastIndexOf('/')) || '/' : cwd;
  const rawAbs = trimmed.startsWith('/') ? trimmed : `${baseDir.replace(/\/+$/, '')}/${trimmed}`;
  const resolved = normalizePosix(rawAbs);
  if (!resolved) return null;
  const normCwd = cwd ? normalizePosix(cwd) : null;
  if (normCwd && resolved !== normCwd && !resolved.startsWith(`${normCwd}/`)) return null;
  return resolved;
}

/** The files that `target`, written in the document `currentFile`, may name, likeliest first: beside the
 *  document, even one outside `cwd`; then, with `fromCwd`, under `cwd`, because notes kept elsewhere also
 *  name files of the project. Only the host knows which of them exists. */
export function linkedPaths(target: string, currentFile: string, cwd: string, fromCwd = false): string[] {
  const dir = currentFile.slice(0, Math.max(0, currentFile.lastIndexOf('/')));
  const beside =
    resolveSafeOpenPath(target, currentFile, cwd) ??
    (currentFile ? resolveSafeOpenPath(target, currentFile, dir) : null);
  const under = fromCwd && cwd ? resolveSafeOpenPath(target, `${cwd.replace(/\/+$/, '')}/_`, cwd) : null;
  return [...new Set([beside, under])].filter((path) => path !== null);
}

export type PreviewerMessage =
  | { type: 'ready' }
  | { type: 'copy'; text: string }
  | { type: 'open-file'; path: string }
  | { type: 'resize'; height: number };

const MAX_COPY_LEN = 1_000_000;
const MAX_PATH_LEN = 4096;
const MAX_FRAME_HEIGHT = 100_000;

function boundedString(raw: unknown, min: number, max: number): string | null {
  return typeof raw === 'string' && raw.length >= min && raw.length <= max ? raw : null;
}

function validHeight(raw: unknown): number | null {
  return typeof raw === 'number' && Number.isFinite(raw) && raw >= 0 && raw <= MAX_FRAME_HEIGHT ? raw : null;
}

export function parsePreviewerMessage(raw: unknown): PreviewerMessage | null {
  const o = asObject(raw);
  const type = optString(o?.['type']);
  if (!o || !type) return null;
  if (type === 'ready') return { type: 'ready' };
  if (type === 'copy') {
    const text = boundedString(o['text'], 0, MAX_COPY_LEN);
    return text !== null ? { type: 'copy', text } : null;
  }
  if (type === 'open-file') {
    const path = boundedString(o['path'], 1, MAX_PATH_LEN);
    return path !== null ? { type: 'open-file', path } : null;
  }
  if (type === 'resize') {
    const height = validHeight(o['height']);
    return height !== null ? { type: 'resize', height } : null;
  }
  return null;
}
