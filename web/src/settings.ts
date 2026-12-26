// User settings persisted locally and synchronized across all Overlord hosts.
import { api, headers, record } from './protocol';

export interface TypographySettings {
  uiScale: number;
  termFontSize: number;
  termLineHeight: number;
  editorFontSize: number;
  editorLineHeight: number;
}

export interface AppSettings extends TypographySettings {
  desktopUiScale: number;
  desktopTermFontSize: number;
  desktopTermLineHeight: number;
  desktopEditorFontSize: number;
  desktopEditorLineHeight: number;
  mobileRail: boolean;
  voiceHosts: string;
  voiceLanguage: string;
  voiceKeywords: string;
  updatedAt: number;
}

export const DEFAULT_TYPOGRAPHY: TypographySettings = {
  uiScale: 1,
  termFontSize: 12,
  termLineHeight: 1,
  editorFontSize: 12,
  editorLineHeight: 1.5,
};

export const DEFAULT_SETTINGS: AppSettings = {
  ...DEFAULT_TYPOGRAPHY,
  desktopUiScale: DEFAULT_TYPOGRAPHY.uiScale,
  desktopTermFontSize: DEFAULT_TYPOGRAPHY.termFontSize,
  desktopTermLineHeight: DEFAULT_TYPOGRAPHY.termLineHeight,
  desktopEditorFontSize: DEFAULT_TYPOGRAPHY.editorFontSize,
  desktopEditorLineHeight: DEFAULT_TYPOGRAPHY.editorLineHeight,
  mobileRail: true,
  voiceHosts: '',
  voiceLanguage: '',
  voiceKeywords: '',
  updatedAt: 0,
};

const STORAGE_KEY = 'overlord:settings';

function clampScale(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_TYPOGRAPHY.uiScale;
  return Math.round(Math.max(0.85, Math.min(1.35, value)) * 100) / 100;
}

function clampFont(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_TYPOGRAPHY.termFontSize;
  return Math.round(Math.max(9, Math.min(22, value)));
}

function clampLineHeight(value: number, fallback: number, max: number): number {
  if (!Number.isFinite(value)) return fallback;
  return Math.round(Math.max(1, Math.min(max, value)) * 10) / 10;
}

function numField(obj: Record<string, unknown>, snake: string, camel: string, fallback: number): number {
  return Number(obj[snake] ?? obj[camel] ?? fallback);
}

function strField(obj: Record<string, unknown>, snake: string, camel: string, maxLen: number): string {
  const raw = obj[snake] ?? obj[camel];
  return typeof raw === 'string' ? raw.trim().slice(0, maxLen) : '';
}

function normalizeTypography(obj: Record<string, unknown>, prefix: '' | 'desktop'): TypographySettings {
  const s = prefix ? `${prefix}_` : '';
  const c = prefix ? 'desktop' : '';
  const key = (snake: string, camel: string): [string, string] => [
    `${s}${snake}`,
    c ? `${c}${camel[0]?.toUpperCase() ?? ''}${camel.slice(1)}` : camel,
  ];
  const [uiS, uiC] = key('ui_scale', 'uiScale');
  const [tfS, tfC] = key('term_font_size', 'termFontSize');
  const [tlS, tlC] = key('term_line_height', 'termLineHeight');
  const [efS, efC] = key('editor_font_size', 'editorFontSize');
  const [elS, elC] = key('editor_line_height', 'editorLineHeight');
  return {
    uiScale: clampScale(numField(obj, uiS, uiC, DEFAULT_TYPOGRAPHY.uiScale)),
    termFontSize: clampFont(numField(obj, tfS, tfC, DEFAULT_TYPOGRAPHY.termFontSize)),
    termLineHeight: clampLineHeight(numField(obj, tlS, tlC, DEFAULT_TYPOGRAPHY.termLineHeight), 1, 1.8),
    editorFontSize: clampFont(numField(obj, efS, efC, DEFAULT_TYPOGRAPHY.editorFontSize)),
    editorLineHeight: clampLineHeight(numField(obj, elS, elC, DEFAULT_TYPOGRAPHY.editorLineHeight), 1.5, 2),
  };
}

function normalizeSettings(raw: unknown): AppSettings {
  const obj = typeof raw === 'object' && raw !== null ? record(raw) : {};
  const mobile = normalizeTypography(obj, '');
  const desktop = normalizeTypography(obj, 'desktop');
  const rawRail = obj['mobile_rail'] ?? obj['mobileRail'];
  const mobileRail = typeof rawRail === 'boolean' ? rawRail : true;
  const rawAt = Number(obj['updated_at'] ?? obj['updatedAt'] ?? 0);
  return {
    ...mobile,
    desktopUiScale: desktop.uiScale,
    desktopTermFontSize: desktop.termFontSize,
    desktopTermLineHeight: desktop.termLineHeight,
    desktopEditorFontSize: desktop.editorFontSize,
    desktopEditorLineHeight: desktop.editorLineHeight,
    mobileRail,
    voiceHosts: strField(obj, 'voice_hosts', 'voiceHosts', 256),
    voiceLanguage: strField(obj, 'voice_language', 'voiceLanguage', 32),
    voiceKeywords: strField(obj, 'voice_keywords', 'voiceKeywords', 2048),
    updatedAt: Number.isFinite(rawAt) && rawAt > 0 ? Math.floor(rawAt) : 0,
  };
}

export function activeTypography(s: AppSettings, desktop: boolean): TypographySettings {
  if (!desktop) {
    return {
      uiScale: s.uiScale,
      termFontSize: s.termFontSize,
      termLineHeight: s.termLineHeight,
      editorFontSize: s.editorFontSize,
      editorLineHeight: s.editorLineHeight,
    };
  }
  return {
    uiScale: s.desktopUiScale,
    termFontSize: s.desktopTermFontSize,
    termLineHeight: s.desktopTermLineHeight,
    editorFontSize: s.desktopEditorFontSize,
    editorLineHeight: s.desktopEditorLineHeight,
  };
}

/** The time of a change, later than what it changes: hosts keep the latest, and that may have
 *  come from a device whose clock is ahead of this one. */
export const nextStamp = (changed: AppSettings): number => Math.max(Date.now(), changed.updatedAt + 1);

export function patchTypography(s: AppSettings, desktop: boolean, patch: Partial<TypographySettings>): AppSettings {
  const updatedAt = nextStamp(s);
  if (!desktop) return { ...s, ...patch, updatedAt };
  return {
    ...s,
    desktopUiScale: patch.uiScale ?? s.desktopUiScale,
    desktopTermFontSize: patch.termFontSize ?? s.desktopTermFontSize,
    desktopTermLineHeight: patch.termLineHeight ?? s.desktopTermLineHeight,
    desktopEditorFontSize: patch.editorFontSize ?? s.desktopEditorFontSize,
    desktopEditorLineHeight: patch.editorLineHeight ?? s.desktopEditorLineHeight,
    updatedAt,
  };
}

export function loadLocalSettings(): AppSettings {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    return raw ? normalizeSettings(JSON.parse(raw)) : { ...DEFAULT_SETTINGS };
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

export function saveLocalSettings(next: AppSettings): void {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    /* localStorage unavailable */
  }
}

function toWire(s: AppSettings): Record<string, unknown> {
  return {
    ui_scale: s.uiScale,
    term_font_size: s.termFontSize,
    term_line_height: s.termLineHeight,
    editor_font_size: s.editorFontSize,
    editor_line_height: s.editorLineHeight,
    desktop_ui_scale: s.desktopUiScale,
    desktop_term_font_size: s.desktopTermFontSize,
    desktop_term_line_height: s.desktopTermLineHeight,
    desktop_editor_font_size: s.desktopEditorFontSize,
    desktop_editor_line_height: s.desktopEditorLineHeight,
    mobile_rail: s.mobileRail,
    voice_hosts: s.voiceHosts,
    voice_language: s.voiceLanguage,
    voice_keywords: s.voiceKeywords,
    updated_at: s.updatedAt,
  };
}
const FIELDS = Object.keys(toWire(DEFAULT_SETTINGS));

/** What was changed from `base` to `mine`, changed in `theirs` too, which came from another device meanwhile. */
export function rebaseSettings(base: AppSettings, mine: AppSettings, theirs: AppSettings): AppSettings {
  const [from, to] = [Object.entries(base), new Map<string, unknown>(Object.entries(mine))];
  const changed = from.filter(([key, value]) => to.get(key) !== value).map(([key]) => [key, to.get(key)]);
  const latest = mine.updatedAt > theirs.updatedAt ? mine : theirs;
  return { ...theirs, ...Object.fromEntries(changed), updatedAt: nextStamp(latest) };
}

interface Copy {
  raw: Record<string, unknown>;
  settings: AppSettings;
  /** An older daemon drops the settings it does not know, and keeps the time of the rest. */
  whole: boolean;
}
async function fetchHostSettings(url: string): Promise<Copy | null> {
  try {
    const raw = record(await api(url, '/api/settings'));
    return { raw, settings: normalizeSettings(raw), whole: FIELDS.every((field) => field in raw) };
  } catch {
    return null;
  }
}

/** The newest settings. What a host has forgotten of them comes from the newest copy that has all. */
function newestOf(local: AppSettings, copies: readonly Copy[]): AppSettings {
  const later = (best: AppSettings, copy: AppSettings): AppSettings => (copy.updatedAt > best.updatedAt ? copy : best);
  const whole = copies
    .filter((copy) => copy.whole)
    .map((copy) => copy.settings)
    .reduce(later, local);
  return copies
    .filter((copy) => !copy.whole)
    .map((copy) => normalizeSettings({ ...toWire(whole), ...copy.raw }))
    .reduce(later, whole);
}

export async function pushSettingsToHosts(urls: readonly string[], next: AppSettings): Promise<number> {
  const body = JSON.stringify(toWire(next));
  const results = await Promise.allSettled(
    urls.map((url) => api(url, '/api/settings', { method: 'POST', headers, body })),
  );
  return results.filter((r) => r.status === 'fulfilled').length;
}

/** Fetches settings from all hosts, adopts the newest `updatedAt`, and replicates it to older hosts. */
export async function syncSettingsAcrossHosts(
  urls: readonly string[],
  currentOrGet: AppSettings | (() => AppSettings),
  /** Hears each host as it answers: one out of reach takes seconds, in which settings may be changed. */
  heard?: (settings: AppSettings) => void,
): Promise<AppSettings> {
  const ask = async (url: string): Promise<{ url: string; data: Copy | null }> => {
    const data = await fetchHostSettings(url);
    if (data?.whole) heard?.(data.settings);
    return { url, data };
  };
  const fetched = await Promise.all(urls.map(ask));
  const current = typeof currentOrGet === 'function' ? currentOrGet() : currentOrGet;
  const stored = loadLocalSettings();
  const latestLocal = stored.updatedAt > current.updatedAt ? stored : current;
  const best = newestOf(
    latestLocal,
    fetched.flatMap((item) => (item.data ? [item.data] : [])),
  );
  if (best.updatedAt > 0) {
    const stale = fetched
      .filter((item) => item.data !== null && item.data.settings.updatedAt < best.updatedAt)
      .map((x) => x.url);
    if (stale.length > 0) void pushSettingsToHosts(stale, best);
  }
  if (best !== latestLocal) saveLocalSettings(best);
  return best;
}
