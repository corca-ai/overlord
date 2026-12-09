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
  return { api_version: apiVersion, extensions };
}

const capCache = new Map<string, { caps: Capabilities; at: number }>();
const capInflight = new Map<string, Promise<Capabilities | null>>();
const CAP_TTL_MS = 30_000;

export async function fetchCapabilities(baseUrl = ''): Promise<Capabilities> {
  const caps = parseCapabilities(await api(baseUrl, '/api/capabilities'));
  capCache.set(baseUrl, { caps, at: Date.now() });
  return caps;
}

export async function getHostCapabilities(baseUrl = ''): Promise<Capabilities | null> {
  const cached = capCache.get(baseUrl);
  if (cached && Date.now() - cached.at < CAP_TTL_MS) return cached.caps;
  let pending = capInflight.get(baseUrl);
  if (!pending) {
    pending = fetchCapabilities(baseUrl)
      .catch(() => null)
      .finally(() => {
        capInflight.delete(baseUrl);
      });
    capInflight.set(baseUrl, pending);
  }
  return pending;
}

export async function reloadExtensions(baseUrl = ''): Promise<Capabilities> {
  const caps = parseCapabilities(
    await api(baseUrl, '/api/ext/reload', { method: 'POST', headers: HEADERS, body: '{}' }),
  );
  capCache.set(baseUrl, { caps, at: Date.now() });
  return caps;
}

export interface ExtensionPatch {
  id: string;
  enabled?: boolean;
  config?: Record<string, boolean | string | number>;
  secrets?: Record<string, string>;
}

export async function updateExtensionConfig(patch: ExtensionPatch, baseUrl = ''): Promise<Capabilities> {
  const caps = parseCapabilities(
    await api(baseUrl, '/api/ext/config', { method: 'POST', headers: HEADERS, body: JSON.stringify(patch) }),
  );
  capCache.set(baseUrl, { caps, at: Date.now() });
  return caps;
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

/** Linear-time `*` / `?` glob matcher where `*` stays within a single path segment. */
export function matchGlob(pattern: string, path: string): boolean {
  const p = pattern.toLowerCase();
  const t = path.toLowerCase();
  if (!p.includes('/')) return matchSegment(p, t.split('/').at(-1) ?? t);
  const pParts = p.split('/');
  const tParts = t.split('/');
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

export function previewerFrameUrl(baseUrl: string, ext: PublicExtension): string | null {
  if (ext.kind !== 'previewer' || !ext.enabled || !ext.entry) return null;
  const segments = ext.entry.replace(/^\/+/, '').split('/').filter(Boolean);
  if (segments.length === 0 || segments.some((s) => s === '.' || s === '..' || s.startsWith('.'))) return null;
  const encoded = segments.map(encodeURIComponent).join('/');
  return `${baseUrl}/ext/${encodeURIComponent(ext.id)}/${encoded}`;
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
