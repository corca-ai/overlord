// Voice host discovery, round-robin target selection, context biasing, and composer editing helpers.
import { graphemes } from './ansi';
import { getHostCapabilities } from './extensions';
import type { Session } from './protocol';

export interface VoiceHostInfo {
  name: string;
  url: string;
  online: boolean;
  voice: boolean;
}

export interface VoiceTarget {
  name: string;
  url: string;
}

export interface TranscribeOptions {
  language: string;
  context: string;
}

export interface TranscribeResult {
  text: string;
  host: string;
  elapsedMs: number;
  /** Some of the speech may not have reached the server. */
  incomplete: boolean;
}

export const VOICE_LANGUAGES: readonly { value: string; label: string }[] = [
  { value: '', label: 'Auto' },
  { value: 'Korean', label: 'Korean' },
  { value: 'English', label: 'English' },
  { value: 'Japanese', label: 'Japanese' },
  { value: 'Chinese', label: 'Chinese' },
];

const MAX_CONTEXT_CHARS = 1000;
const MAX_REQUEST_SNIPPET = 150;
const MAX_RESPONSE_SNIPPET = 100;

export function parseVoiceHostList(raw: string): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const part of raw.split(/[\s,]+/)) {
    const name = part.trim().toLowerCase();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

function rotateTargets(list: VoiceTarget[], index: number): VoiceTarget[] {
  if (list.length <= 1) return list;
  const shift = ((index % list.length) + list.length) % list.length;
  return shift === 0 ? list : [...list.slice(shift), ...list.slice(0, shift)];
}

export function pickVoiceTargets(hosts: readonly VoiceHostInfo[], configured: string, rrIndex: number): VoiceTarget[] {
  const wanted = parseVoiceHostList(configured);
  let targets: VoiceTarget[];
  if (wanted.length > 0) {
    const byName = new Map(hosts.filter((h) => h.online).map((h) => [h.name.toLowerCase(), h]));
    targets = wanted.flatMap((name) => {
      const host = byName.get(name);
      return host ? [{ name: host.name, url: host.url }] : [];
    });
  } else {
    targets = hosts.filter((h) => h.online && h.voice).map((h) => ({ name: h.name, url: h.url }));
  }
  return rotateTargets(targets, rrIndex);
}

function extractBacktickTerms(text: string): string[] {
  const matches = text.match(/`([^`\n]{2,48})`/g) ?? [];
  return matches.map((m) => m.slice(1, -1).trim()).filter(Boolean);
}

function collectDynamicTerms(session: Session | null): string[] {
  if (!session) return [];
  const terms: string[] = [];
  const dir = session.cwd.replace(/\/+$/, '').split('/').pop();
  if (dir) terms.push(dir);
  if (session.branch) terms.push(session.branch);
  if (session.agent) terms.push(session.agent);
  const recent = `${session.latestRequest ?? ''} ${session.latestResponse ?? ''}`;
  for (const term of extractBacktickTerms(recent).slice(0, 15)) terms.push(term);
  return terms;
}

function cleanSnippet(raw: string | null | undefined, maxChars: number): string {
  if (!raw) return '';
  const stripped = raw
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/[`*_#>-]+/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  return stripped.length <= maxChars ? stripped : stripped.slice(0, maxChars).trimEnd();
}

export function buildVoiceContext(keywords: string, session: Session | null, recentSent = ''): string {
  const raw = [...keywords.split(/[\n,]+/), ...collectDynamicTerms(session)];
  const seen = new Set<string>();
  const kept: string[] = [];
  let length = 0;
  for (const item of raw) {
    const term = item.trim();
    const key = term.toLowerCase();
    if (!term || seen.has(key)) continue;
    const nextLen = length + (kept.length > 0 ? 2 : 0) + term.length;
    if (nextLen > MAX_CONTEXT_CHARS) break;
    seen.add(key);
    kept.push(term);
    length = nextLen;
  }
  const parts: string[] = [];
  if (kept.length > 0) parts.push(kept.join(', '));
  const req = cleanSnippet(recentSent || session?.latestRequest, MAX_REQUEST_SNIPPET);
  const res = cleanSnippet(session?.latestResponse, MAX_RESPONSE_SNIPPET);
  if (req) parts.push(req);
  if (res) parts.push(res);
  return parts.join('\n').slice(0, MAX_CONTEXT_CHARS);
}

export async function discoverVoiceHosts(
  hosts: readonly { name: string; url: string; online: boolean }[],
): Promise<VoiceHostInfo[]> {
  return Promise.all(
    hosts.map(async (h) => {
      if (!h.online) return { ...h, voice: false };
      const caps = await getHostCapabilities(h.url);
      return { ...h, voice: caps?.voice === true };
    }),
  );
}

export interface EditResult {
  value: string;
  caret: number;
}

export function applyComposerText(value: string, sel: readonly [number, number], insert: string): EditResult {
  const [start, end] = sel;
  return { value: value.slice(0, start) + insert + value.slice(end), caret: start + insert.length };
}

const KEY_INSERTS: Record<string, string> = { Enter: '\n', Tab: '  ', Space: ' ' };

const lengthBefore = (value: string, at: number): number => graphemes(value.slice(0, at)).at(-1)?.length ?? 0;
const lengthAfter = (value: string, at: number): number => graphemes(value.slice(at, at + 64))[0]?.length ?? 0;

function deleteBackward(value: string, start: number, end: number): EditResult {
  if (start !== end) return { value: value.slice(0, start) + value.slice(end), caret: start };
  const cut = start - lengthBefore(value, start);
  return { value: value.slice(0, cut) + value.slice(end), caret: cut };
}

function deleteForward(value: string, start: number, end: number): EditResult {
  const cut = start !== end ? end : end + lengthAfter(value, end);
  return { value: value.slice(0, start) + value.slice(cut), caret: start };
}

export function applyComposerKey(
  value: string,
  sel: readonly [number, number],
  key: string,
): EditResult | 'cancel' | null {
  const [start, end] = sel;
  const insert = KEY_INSERTS[key];
  if (insert !== undefined) return applyComposerText(value, sel, insert);
  switch (key) {
    case 'Escape':
      return 'cancel';
    case 'BSpace':
      return deleteBackward(value, start, end);
    case 'DC':
      return deleteForward(value, start, end);
    case 'Left':
      return { value, caret: start === end ? start - lengthBefore(value, start) : start };
    case 'Right':
      return { value, caret: start === end ? end + lengthAfter(value, end) : end };
    case 'Home':
      return { value, caret: 0 };
    case 'End':
      return { value, caret: value.length };
    default:
      return null;
  }
}
