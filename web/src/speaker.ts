// The voiceprint: samples of one voice, which every voice host keeps for itself.
import { concatInt16, int16ToBase64, startPcmCapture } from './microphone';
import { api, errorMessage, headers, isInvalid, isMissing, record } from './protocol';
import type { VoiceTarget } from './voice';
import { START_LIMIT_MS } from './voice-stream';

interface SpeakerSample {
  id: string;
  label: string;
  durationSec: number;
}

export interface SpeakerStatus {
  available: boolean;
  enabled: boolean;
  samples: number;
  threshold: number;
  host: string;
  url: string;
  items: SpeakerSample[];
}

export interface EnrollResult {
  samples: number;
  simBefore: number | null;
  simAfter: number | null;
  /** The hosts that did not take it, and why. */
  failed: string[];
}

function parseSampleItems(raw: unknown): SpeakerSample[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((entry) => {
    const obj = entry && typeof entry === 'object' ? record(entry) : null;
    const id = typeof obj?.['id'] === 'string' ? obj['id'] : '';
    if (!id) return [];
    return [
      {
        id,
        label: typeof obj?.['label'] === 'string' ? obj['label'] : '',
        durationSec: typeof obj?.['duration_sec'] === 'number' ? obj['duration_sec'] : 0,
      },
    ];
  });
}

export async function fetchSpeakerStatus(targets: readonly VoiceTarget[]): Promise<SpeakerStatus | null> {
  for (const target of targets) {
    try {
      const res = record(await api(target.url, '/api/transcribe/speaker'));
      return {
        available: res['available'] === true,
        enabled: res['enabled'] === true,
        samples: typeof res['samples'] === 'number' ? res['samples'] : 0,
        threshold: typeof res['threshold'] === 'number' ? res['threshold'] : 0.25,
        host: target.name,
        url: target.url,
        items: parseSampleItems(res['items']),
      };
    } catch {
      /* try next voice host */
    }
  }
  return null;
}

export interface SamplePlayback {
  stop: () => void;
}

async function decodeAndStart(
  ctx: AudioContext,
  url: string,
  isStopped: () => boolean,
  onEnd: () => void,
): Promise<AudioBufferSourceNode | null> {
  const resp = await fetch(url);
  if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
  const buf = await ctx.decodeAudioData(await resp.arrayBuffer());
  if (isStopped()) return null;
  const node = ctx.createBufferSource();
  node.buffer = buf;
  node.connect(ctx.destination);
  node.onended = onEnd;
  node.start();
  return node;
}

function closePlayback(ctx: AudioContext, source: AudioBufferSourceNode | null): void {
  try {
    source?.stop();
  } catch {
    /* already stopped */
  }
  void ctx.close().catch(() => {});
}

export function playSpeakerSample(
  baseUrl: string,
  id: string,
  onDone: () => void,
  onError: (msg: string) => void,
): SamplePlayback {
  const ctx = new AudioContext();
  if (ctx.state === 'suspended') void ctx.resume();
  const url = `${baseUrl.replace(/\/+$/, '')}/api/transcribe/speaker/sample?id=${encodeURIComponent(id)}`;
  let stopped = false;
  let source: AudioBufferSourceNode | null = null;
  const stop = (): void => {
    stopped = true;
    closePlayback(ctx, source);
    source = null;
  };
  const onEnd = (): void => {
    stop();
    onDone();
  };
  const onFail = (e: unknown): void => {
    if (stopped) return;
    stop();
    onError(errorMessage(e));
  };
  void decodeAndStart(ctx, url, () => stopped, onEnd).then((n) => {
    source = n;
  }, onFail);
  return { stop };
}

function waitCountdown(seconds: number, signal: AbortSignal, onTick?: (remainingSec: number) => void): Promise<void> {
  signal.throwIfAborted();
  let remaining = seconds;
  onTick?.(remaining);
  return new Promise<void>((resolve, reject) => {
    const onAbort = (): void => {
      clearInterval(interval);
      reject(signal.reason as Error);
    };
    const interval = setInterval(() => {
      remaining -= 1;
      onTick?.(Math.max(0, remaining));
      if (remaining <= 0) {
        clearInterval(interval);
        signal.removeEventListener('abort', onAbort);
        resolve();
      }
    }, 1000);
    signal.addEventListener('abort', onAbort, { once: true });
  });
}

export async function recordPcmSample(
  seconds: number,
  onTick?: (remainingSec: number) => void,
  signal?: AbortSignal,
): Promise<Int16Array> {
  const chunks: Int16Array[] = [];
  const over = new AbortController();
  const cancel = (): void => {
    over.abort(signal?.reason);
  };
  if (signal?.aborted) cancel();
  signal?.addEventListener('abort', cancel, { once: true });
  const capture = await startPcmCapture({
    onPcm: (pcm) => {
      chunks.push(pcm);
    },
    onLost: (reason) => {
      over.abort(reason);
    },
    signal: over.signal,
  });
  try {
    await waitCountdown(seconds, over.signal, onTick);
  } finally {
    signal?.removeEventListener('abort', cancel);
    capture.stop();
  }
  return concatInt16(chunks);
}

async function enrollOn(target: VoiceTarget, id: string, sample: object): Promise<unknown> {
  const send = (body: object): Promise<unknown> =>
    api(
      target.url,
      '/api/transcribe/speaker/enroll',
      { method: 'POST', headers, body: JSON.stringify(body) },
      START_LIMIT_MS,
    );
  try {
    return await send({ id, ...sample });
  } catch (e: unknown) {
    // A host of an earlier version refuses the name, and gives one itself.
    if (isInvalid(e)) return send(sample);
    throw e;
  }
}

export async function enrollSpeakerSample(
  targets: readonly VoiceTarget[],
  pcm: Int16Array,
  label = '',
): Promise<EnrollResult> {
  if (targets.length === 0) throw new Error('No voice host available');
  // One id for all hosts, by which it is renamed and deleted.
  const id = `sample_${Math.floor(Date.now() / 1000)}`;
  const sample = { pcm_s16le_base64: int16ToBase64(pcm), label: label.trim() };
  let lastResult: EnrollResult | null = null;
  const failed: string[] = [];
  for (const target of targets) {
    try {
      const res = record(await enrollOn(target, id, sample));
      lastResult = {
        samples: typeof res['samples'] === 'number' ? res['samples'] : 0,
        simBefore: typeof res['similarity_before'] === 'number' ? res['similarity_before'] : null,
        simAfter: typeof res['similarity_after'] === 'number' ? res['similarity_after'] : null,
        failed,
      };
    } catch (e: unknown) {
      failed.push(`${target.name}: ${errorMessage(e)}`);
    }
  }
  if (!lastResult) throw new Error(failed.join(' · '));
  return lastResult;
}

/** Asks every host, and names those that did not do it. One that lacks the sample has nothing to do. */
async function changeEverywhere(targets: readonly VoiceTarget[], action: string, body: object): Promise<void> {
  const options = { method: 'POST', headers, body: JSON.stringify(body) };
  const ask = async (target: VoiceTarget): Promise<string[]> => {
    try {
      await api(target.url, `/api/transcribe/speaker/${action}`, options);
      return [];
    } catch (e: unknown) {
      return isMissing(e) ? [] : [`${target.name}: ${errorMessage(e)}`];
    }
  };
  const failed = (await Promise.all(targets.map(ask))).flat();
  if (failed.length) throw new Error(failed.join(' · '));
}

export async function renameSpeakerSample(targets: readonly VoiceTarget[], id: string, label: string): Promise<void> {
  await changeEverywhere(targets, 'rename', { id, label: label.trim() });
}

export async function deleteSpeakerSample(targets: readonly VoiceTarget[], id: string): Promise<void> {
  await changeEverywhere(targets, 'delete', { id });
}

export async function clearSpeakerSamples(targets: readonly VoiceTarget[]): Promise<void> {
  await changeEverywhere(targets, 'clear', {});
}
