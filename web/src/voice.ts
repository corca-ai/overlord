// Client-side voice recording, context biasing, and P2P transcription failover.
import { getHostCapabilities } from './extensions';
import { api, errorMessage, headers, record, type Session } from './protocol';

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
}

export interface AudioRecorder {
  stop: () => Promise<Blob>;
  cancel: () => void;
}

export const VOICE_LANGUAGES: readonly { value: string; label: string }[] = [
  { value: '', label: 'Auto' },
  { value: 'Korean', label: 'Korean' },
  { value: 'English', label: 'English' },
  { value: 'Japanese', label: 'Japanese' },
  { value: 'Chinese', label: 'Chinese' },
];

const MAX_CONTEXT_CHARS = 1500;
const MIME_CANDIDATES = ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4'];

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

export function buildVoiceContext(keywords: string, session: Session | null): string {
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
  return kept.join(', ');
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

async function blobToBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    binary += String.fromCharCode(...bytes.subarray(i, i + step));
  }
  return btoa(binary);
}

export async function transcribeAudio(
  targets: readonly VoiceTarget[],
  blob: Blob,
  opts: TranscribeOptions,
): Promise<TranscribeResult> {
  if (targets.length === 0) throw new Error('No voice host available');
  const audio = await blobToBase64(blob);
  const body = JSON.stringify({
    audio_base64: audio,
    mime: blob.type || 'audio/webm',
    language: opts.language,
    context: opts.context,
  });
  let lastErr = 'Transcription failed';
  for (const target of targets) {
    const start = Date.now();
    try {
      const res = record(await api(target.url, '/api/transcribe', { method: 'POST', headers, body }));
      const text = typeof res['text'] === 'string' ? res['text'].trim() : '';
      return { text, host: target.name, elapsedMs: Date.now() - start };
    } catch (e: unknown) {
      lastErr = `${target.name}: ${errorMessage(e)}`;
    }
  }
  throw new Error(lastErr);
}

function pickRecorderMime(): string {
  if (typeof MediaRecorder === 'undefined' || typeof MediaRecorder.isTypeSupported !== 'function') return '';
  return MIME_CANDIDATES.find((m) => MediaRecorder.isTypeSupported(m)) ?? '';
}

function stopTracks(stream: MediaStream): void {
  for (const track of stream.getTracks()) track.stop();
}

function stopRecorder(recorder: MediaRecorder, stream: MediaStream, chunks: Blob[], mime: string): Promise<Blob> {
  const buildBlob = (): Blob => new Blob(chunks, { type: recorder.mimeType || mime || 'audio/webm' });
  if (recorder.state === 'inactive') {
    stopTracks(stream);
    return Promise.resolve(buildBlob());
  }
  return new Promise<Blob>((resolve, reject) => {
    recorder.addEventListener('error', () => {
      stopTracks(stream);
      reject(new Error('Recording failed'));
    });
    recorder.addEventListener('stop', () => {
      stopTracks(stream);
      resolve(buildBlob());
    });
    recorder.stop();
  });
}

export async function startAudioRecorder(): Promise<AudioRecorder> {
  if (!navigator.mediaDevices?.getUserMedia) throw new Error('Microphone API unavailable');
  const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
  const mime = pickRecorderMime();
  const recorder = mime ? new MediaRecorder(stream, { mimeType: mime }) : new MediaRecorder(stream);
  const chunks: Blob[] = [];
  recorder.addEventListener('dataavailable', (e) => {
    if (e.data.size > 0) chunks.push(e.data);
  });
  recorder.start();
  return {
    stop: () => stopRecorder(recorder, stream, chunks, mime),
    cancel: () => {
      if (recorder.state !== 'inactive') recorder.stop();
      stopTracks(stream);
    },
  };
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

function deleteBackward(value: string, start: number, end: number): EditResult {
  if (start !== end) return { value: value.slice(0, start) + value.slice(end), caret: start };
  const cut = Math.max(0, start - 1);
  return { value: value.slice(0, cut) + value.slice(end), caret: cut };
}

function deleteForward(value: string, start: number, end: number): EditResult {
  const cut = start !== end ? end : Math.min(value.length, end + 1);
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
      return { value, caret: Math.max(0, start - 1) };
    case 'Right':
      return { value, caret: Math.min(value.length, end + 1) };
    case 'Home':
      return { value, caret: 0 };
    case 'End':
      return { value, caret: value.length };
    default:
      return null;
  }
}
