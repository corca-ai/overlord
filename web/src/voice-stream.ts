// Real-time 16kHz PCM capture and bidirectional streaming client for Qwen3-ASR.
import { api, errorMessage, headers, isInvalid, isMissing, record } from './protocol';
import type { TranscribeOptions, TranscribeResult, VoiceTarget } from './voice';

const TARGET_SAMPLE_RATE = 16000;
const CHUNK_FLUSH_SAMPLES = 8000; // 0.5s at 16kHz
const CHUNK_POLL_MS = 250;
// A little longer than the daemon waits for the voice server (`src/daemon/voice.rs`), so that
// speech it is still working on is not given up here.
const CHUNK_LIMIT_MS = 22_000;
const FINISH_LIMIT_MS = 47_000;

export interface VoiceStreamCallbacks {
  /** The microphone is on: from now on what is said counts, also before a host is ready. */
  onHearing?: () => void;
  onReady?: (host: string) => void;
  onPartial: (text: string, stableText: string) => void;
  onError?: (message: string) => void;
  /** There is no microphone or no host, and nothing was or will be recognized. */
  onFailed?: (error: unknown) => void;
}

export interface VoiceStreamHandle {
  finish: () => Promise<TranscribeResult>;
  cancel: () => void;
}

export function downsampleTo16k(input: Float32Array, sourceRate: number): Int16Array {
  if (input.length === 0 || sourceRate <= 0) return new Int16Array(0);
  const ratio = sourceRate / TARGET_SAMPLE_RATE;
  const outLen = Math.max(1, Math.floor(input.length / ratio));
  const out = new Int16Array(outLen);
  for (let i = 0; i < outLen; i++) {
    const start = Math.floor(i * ratio);
    const end = Math.min(input.length, Math.max(start + 1, Math.floor((i + 1) * ratio)));
    let sum = 0;
    for (let j = start; j < end; j++) sum += input[j] ?? 0;
    const clamped = Math.max(-1, Math.min(1, sum / (end - start)));
    out[i] = clamped < 0 ? Math.round(clamped * 32768) : Math.round(clamped * 32767);
  }
  return out;
}

export function int16ToBase64(samples: Int16Array): string {
  if (samples.length === 0) return '';
  const bytes = new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
  let binary = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    binary += String.fromCharCode(...bytes.subarray(i, i + step));
  }
  return btoa(binary);
}

export function concatInt16(parts: readonly Int16Array[]): Int16Array {
  let total = 0;
  for (const p of parts) total += p.length;
  const out = new Int16Array(total);
  let offset = 0;
  for (const p of parts) {
    out.set(p, offset);
    offset += p.length;
  }
  return out;
}

export function mergeStreamText(prefix: string, liveText: string): string {
  const clean = liveText.trim();
  if (!prefix) return clean;
  if (!clean) return prefix;
  return /\s$/.test(prefix) ? `${prefix}${clean}` : `${prefix} ${clean}`;
}

interface OpenedStream {
  target: VoiceTarget;
  streamId: string;
}

async function openRemoteStream(targets: readonly VoiceTarget[], opts: TranscribeOptions): Promise<OpenedStream> {
  if (targets.length === 0) throw new Error('No voice host available');
  const body = JSON.stringify({ language: opts.language, context: opts.context });
  let lastErr = 'Failed to start voice stream';
  for (const target of targets) {
    try {
      const res = record(await api(target.url, '/api/transcribe/start', { method: 'POST', headers, body }));
      const streamId = typeof res['stream_id'] === 'string' ? res['stream_id'] : '';
      if (streamId) return { target, streamId };
      lastErr = `${target.name}: missing stream_id`;
    } catch (e: unknown) {
      lastErr = `${target.name}: ${errorMessage(e)}`;
    }
  }
  throw new Error(lastErr);
}

interface PcmCapture {
  /** May be called again. */
  stop: () => void;
}

async function startPcmCapture(onPcm: (pcm: Int16Array) => void): Promise<PcmCapture> {
  if (!navigator.mediaDevices?.getUserMedia) throw new Error('Microphone API unavailable');
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  try {
    return await listen(stream, onPcm);
  } catch (e) {
    for (const track of stream.getTracks()) track.stop();
    throw e;
  }
}

async function listen(stream: MediaStream, onPcm: (pcm: Int16Array) => void): Promise<PcmCapture> {
  const ctx = new AudioContext();
  if (ctx.state === 'suspended') {
    await ctx.resume().catch((e: unknown) => {
      void ctx.close().catch(() => {});
      throw e;
    });
  }
  const source = ctx.createMediaStreamSource(stream);
  const processor = ctx.createScriptProcessor(4096, 1, 1);
  const sink = ctx.createGain();
  sink.gain.value = 0;
  processor.onaudioprocess = (ev) => {
    const channel = ev.inputBuffer.getChannelData(0);
    onPcm(downsampleTo16k(channel, ctx.sampleRate));
  };
  source.connect(processor);
  processor.connect(sink);
  sink.connect(ctx.destination);
  return {
    stop: () => {
      processor.onaudioprocess = null;
      source.disconnect();
      processor.disconnect();
      sink.disconnect();
      void ctx.close().catch(() => {});
      for (const track of stream.getTracks()) track.stop();
    },
  };
}

class StreamRunner {
  private opened: OpenedStream;
  private readonly reopen: () => Promise<OpenedStream>;
  /** What a server that has since forgotten the stream had recognized. */
  private before = '';
  private latest = '';
  private readonly callbacks: VoiceStreamCallbacks;
  private readonly queue: Int16Array[] = [];
  private queuedSamples = 0;
  private inflight: Promise<void> | null = null;
  private closed = false;
  private incomplete = false;
  private timer: ReturnType<typeof setInterval> | undefined;
  private capture: PcmCapture;

  constructor(
    opened: OpenedStream,
    reopen: () => Promise<OpenedStream>,
    capture: PcmCapture,
    callbacks: VoiceStreamCallbacks,
  ) {
    this.opened = opened;
    this.reopen = reopen;
    this.capture = capture;
    this.callbacks = callbacks;
    this.timer = setInterval(() => {
      this.maybeFlush();
    }, CHUNK_POLL_MS);
  }

  push(pcm: Int16Array): void {
    if (this.closed || pcm.length === 0) return;
    this.queue.push(pcm);
    this.queuedSamples += pcm.length;
    if (this.queuedSamples >= CHUNK_FLUSH_SAMPLES) this.maybeFlush();
  }

  private drainBase64(): string {
    if (this.queue.length === 0) return '';
    const merged = concatInt16(this.queue.splice(0, this.queue.length));
    this.queuedSamples = 0;
    return int16ToBase64(merged);
  }

  /** Hands sound to the server. One that has been started again does not know the stream, so it
   * has not heard the sound either: that goes to a new stream. */
  private async send(action: 'chunk' | 'finish', pcm: string, limit: number): Promise<Record<string, unknown>> {
    const post = async (): Promise<Record<string, unknown>> => {
      const body = JSON.stringify({ stream_id: this.opened.streamId, pcm_s16le_base64: pcm });
      const path = `/api/transcribe/${action}`;
      const res = record(await api(this.opened.target.url, path, { method: 'POST', headers, body }, limit));
      this.latest = mergeStreamText(this.before, typeof res['text'] === 'string' ? res['text'] : '');
      return res;
    };
    try {
      return await post();
    } catch (e: unknown) {
      if (!isMissing(e)) throw e;
      this.opened = await this.reopen();
      this.before = this.latest;
      return await post();
    }
  }

  private maybeFlush(): void {
    if (this.closed || this.inflight || this.queuedSamples < CHUNK_FLUSH_SAMPLES) return;
    const pcmB64 = this.drainBase64();
    if (!pcmB64) return;
    this.inflight = this.send('chunk', pcmB64, CHUNK_LIMIT_MS)
      .then((res) => {
        if (this.closed) return;
        const stable = typeof res['stable_text'] === 'string' ? res['stable_text'] : '';
        this.callbacks.onPartial(this.latest, mergeStreamText(this.before, stable));
      })
      .catch((e: unknown) => {
        // Not sent again: the server may have heard it, and would then write it twice.
        this.incomplete = true;
        if (!this.closed) this.callbacks.onError?.(`${this.opened.target.name}: ${errorMessage(e)}`);
      })
      .finally(() => {
        this.inflight = null;
      });
  }

  async finish(): Promise<TranscribeResult> {
    this.closed = true;
    clearInterval(this.timer);
    this.capture.stop();
    if (this.inflight) await this.inflight;
    const started = Date.now();
    await this.send('finish', this.drainBase64(), FINISH_LIMIT_MS);
    return {
      text: this.latest,
      host: this.opened.target.name,
      elapsedMs: Date.now() - started,
      incomplete: this.incomplete,
    };
  }

  cancel(): void {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.timer);
    this.capture.stop();
    const body = JSON.stringify({ stream_id: this.opened.streamId });
    void api(this.opened.target.url, '/api/transcribe/cancel', { method: 'POST', headers, body }).catch(() => {});
  }
}

/** Listens at once and looks for a host meanwhile, so what is said first is not lost. */
class Recording implements VoiceStreamHandle {
  private readonly callbacks: VoiceStreamCallbacks;
  private readonly early: Int16Array[] = [];
  private readonly opening: Promise<StreamRunner>;
  private runner: StreamRunner | null = null;
  private capture: PcmCapture | null = null;
  private canceled = false;

  constructor(open: () => Promise<OpenedStream>, callbacks: VoiceStreamCallbacks) {
    this.callbacks = callbacks;
    this.opening = this.start(open);
    this.opening.catch((e: unknown) => {
      if (!this.canceled) callbacks.onFailed?.(e);
    });
  }

  private async start(open: () => Promise<OpenedStream>): Promise<StreamRunner> {
    const capture = await startPcmCapture((pcm) => {
      if (this.runner) this.runner.push(pcm);
      else this.early.push(pcm);
    });
    this.capture = capture;
    try {
      if (this.canceled) throw new DOMException('Recording cancelled', 'AbortError');
      this.callbacks.onHearing?.();
      const opened = await open();
      return this.connect(new StreamRunner(opened, open, capture, this.callbacks), opened.target.name);
    } catch (e: unknown) {
      capture.stop();
      throw e;
    }
  }

  private connect(runner: StreamRunner, host: string): StreamRunner {
    this.runner = runner;
    if (this.canceled) runner.cancel();
    else this.callbacks.onReady?.(host);
    for (const chunk of this.early.splice(0, this.early.length)) runner.push(chunk);
    return runner;
  }

  async finish(): Promise<TranscribeResult> {
    this.capture?.stop();
    return (await this.opening).finish();
  }

  cancel(): void {
    this.canceled = true;
    this.capture?.stop();
    this.runner?.cancel();
  }
}

export function startVoiceStream(
  findTargets: () => Promise<readonly VoiceTarget[]>,
  opts: TranscribeOptions,
  callbacks: VoiceStreamCallbacks,
): VoiceStreamHandle {
  return new Recording(async () => openRemoteStream(await findTargets(), opts), callbacks);
}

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

function waitCountdown(seconds: number, onTick?: (remainingSec: number) => void, signal?: AbortSignal): Promise<void> {
  let remaining = Math.max(1, Math.round(seconds));
  onTick?.(remaining);
  return new Promise<void>((resolve, reject) => {
    const onAbort = (): void => {
      clearInterval(interval);
      reject(new DOMException('Recording cancelled', 'AbortError'));
    };
    const interval = setInterval(() => {
      remaining -= 1;
      onTick?.(Math.max(0, remaining));
      if (remaining <= 0) {
        clearInterval(interval);
        signal?.removeEventListener('abort', onAbort);
        resolve();
      }
    }, 1000);
    signal?.addEventListener('abort', onAbort, { once: true });
  });
}

export async function recordPcmSample(
  seconds: number,
  onTick?: (remainingSec: number) => void,
  signal?: AbortSignal,
): Promise<Int16Array> {
  if (signal?.aborted) throw new DOMException('Recording cancelled', 'AbortError');
  const chunks: Int16Array[] = [];
  const capture = await startPcmCapture((pcm) => {
    chunks.push(pcm);
  });
  try {
    if (signal?.aborted) throw new DOMException('Recording cancelled', 'AbortError');
    await waitCountdown(seconds, onTick, signal);
  } finally {
    capture.stop();
  }
  return concatInt16(chunks);
}

async function enrollOn(target: VoiceTarget, id: string, sample: object): Promise<unknown> {
  const send = (body: object): Promise<unknown> =>
    api(target.url, '/api/transcribe/speaker/enroll', { method: 'POST', headers, body: JSON.stringify(body) });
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
  let lastErr = 'Enrollment failed';
  for (const target of targets) {
    try {
      const res = record(await enrollOn(target, id, sample));
      lastResult = {
        samples: typeof res['samples'] === 'number' ? res['samples'] : 0,
        simBefore: typeof res['similarity_before'] === 'number' ? res['similarity_before'] : null,
        simAfter: typeof res['similarity_after'] === 'number' ? res['similarity_after'] : null,
      };
    } catch (e: unknown) {
      lastErr = `${target.name}: ${errorMessage(e)}`;
    }
  }
  if (!lastResult) throw new Error(lastErr);
  return lastResult;
}

export async function renameSpeakerSample(targets: readonly VoiceTarget[], id: string, label: string): Promise<void> {
  const body = JSON.stringify({ id, label: label.trim() });
  await Promise.allSettled(
    targets.map((target) => api(target.url, '/api/transcribe/speaker/rename', { method: 'POST', headers, body })),
  );
}

export async function deleteSpeakerSample(targets: readonly VoiceTarget[], id: string): Promise<void> {
  const body = JSON.stringify({ id });
  await Promise.allSettled(
    targets.map((target) => api(target.url, '/api/transcribe/speaker/delete', { method: 'POST', headers, body })),
  );
}

export async function clearSpeakerSamples(targets: readonly VoiceTarget[]): Promise<void> {
  await Promise.allSettled(
    targets.map((target) => api(target.url, '/api/transcribe/speaker/clear', { method: 'POST', headers, body: '{}' })),
  );
}
