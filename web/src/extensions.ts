import { api, record, text } from './protocol';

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

function parseConfigField(raw: unknown): PublicConfigField | null {
  const obj = record(raw);
  const spec = record(obj['spec']);
  const type = typeof spec['type'] === 'string' && VALID_FIELD_TYPES.has(spec['type']) ? spec['type'] : null;
  if (!type) return null;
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
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const out: Record<string, PublicConfigField> = {};
  for (const [k, v] of Object.entries(record(raw))) {
    const field = parseConfigField(v);
    if (field) out[k] = field;
  }
  return out;
}

function stringList(raw: unknown): string[] {
  return Array.isArray(raw) ? raw.filter((v): v is string => typeof v === 'string') : [];
}

function parseExtension(raw: unknown): PublicExtension | null {
  const o = record(raw);
  const id = text(o['id']);
  const kind = text(o['kind']);
  if (!id || !VALID_KINDS.has(kind)) return null;
  return {
    id,
    kind: kind as ExtensionKind,
    builtin: o['builtin'] === true,
    enabled: o['enabled'] === true,
    description: typeof o['description'] === 'string' ? o['description'] : null,
    globs: stringList(o['globs']),
    entry: typeof o['entry'] === 'string' ? o['entry'] : null,
    icon_svg: typeof o['icon_svg'] === 'string' ? o['icon_svg'] : null,
    accent_color: typeof o['accent_color'] === 'string' ? o['accent_color'] : null,
    missing_requires: stringList(o['missing_requires']),
    last_error: typeof o['last_error'] === 'string' ? o['last_error'] : null,
    config: parseConfigMap(o['config']),
  };
}

export function parseCapabilities(raw: unknown): Capabilities {
  const o = record(raw);
  const apiVersion = typeof o['api_version'] === 'number' ? o['api_version'] : 1;
  const list = Array.isArray(o['extensions']) ? o['extensions'] : [];
  const extensions = list.map(parseExtension).filter((e): e is PublicExtension => e !== null);
  return { api_version: apiVersion, extensions };
}

export async function fetchCapabilities(baseUrl = ''): Promise<Capabilities> {
  return parseCapabilities(await api(baseUrl, '/api/capabilities'));
}

export async function reloadExtensions(baseUrl = ''): Promise<Capabilities> {
  return parseCapabilities(await api(baseUrl, '/api/ext/reload', { method: 'POST', headers: HEADERS, body: '{}' }));
}

export interface ExtensionPatch {
  id: string;
  enabled?: boolean;
  config?: Record<string, boolean | string | number>;
  secrets?: Record<string, string>;
}

export async function updateExtensionConfig(patch: ExtensionPatch, baseUrl = ''): Promise<Capabilities> {
  return parseCapabilities(
    await api(baseUrl, '/api/ext/config', { method: 'POST', headers: HEADERS, body: JSON.stringify(patch) }),
  );
}

/** Matches a simple `*` / `?` filename glob against a relative path or basename. */
export function matchGlob(pattern: string, path: string): boolean {
  const target = pattern.includes('/') ? path : (path.split('/').at(-1) ?? path);
  const escaped = pattern
    .replace(/[.+^${}()|[\]\\]/g, '\\$&')
    .replace(/\*/g, '.*')
    .replace(/\?/g, '.');
  return new RegExp(`^${escaped}$`, 'i').test(target);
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
