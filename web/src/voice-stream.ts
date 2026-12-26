// Streams 16 kHz PCM to a voice host and hands back what it recognizes.
import { api, errorMessage, headers, isMissing, record } from './protocol';
import { concatInt16, int16ToBase64, startPcmCapture, type PcmCapture } from './microphone';
import type { TranscribeOptions, TranscribeResult, VoiceTarget } from './voice';

const CHUNK_FLUSH_SAMPLES = 8000; // 0.5s at 16kHz
const CHUNK_POLL_MS = 250;
// A little longer than the daemon waits for the voice server (`src/daemon/voice.rs`), so that
// speech it is still working on is not given up here.
const CHUNK_LIMIT_MS = 22_000;
const FINISH_LIMIT_MS = 47_000;
// The first stream of a voice server waits until its model is loaded. With another host to try, not that long.
export const START_LIMIT_MS = FINISH_LIMIT_MS;
const NEXT_HOST_MS = 15_000;

export interface VoiceStreamCallbacks {
  /** The microphone is on: from now on what is said counts, also before a host is ready. */
  onHearing?: () => void;
  onReady?: (host: string) => void;
  onPartial: (text: string, stableText: string) => void;
  onError?: (message: string) => void;
  /** The microphone went away: nothing more is heard, and what was said is still to be finished. */
  onLost?: (message: string) => void;
  /** There is no microphone or no host, and nothing was or will be recognized. */
  onFailed?: (error: unknown) => void;
}

export interface VoiceStreamHandle {
  finish: () => Promise<TranscribeResult>;
  cancel: () => void;
}

export function mergeStreamText(prefix: string, liveText: string): string {
  const clean = liveText.trim();
  if (!prefix) return clean;
  if (!clean) return prefix;
  return /\s$/.test(prefix) ? `${prefix}${clean}` : `${prefix} ${clean}`;
}

/** Words recognized after their composer was gone. `was` is what it had left of them, which `kept`
 *  may begin with, and `words` has too. */
export function takeLate(kept: string, was: string, words: string): string {
  return mergeStreamText(words, kept.startsWith(was) ? kept.slice(was.length) : kept);
}

interface OpenedStream {
  target: VoiceTarget;
  streamId: string;
}

async function openRemoteStream(targets: readonly VoiceTarget[], opts: TranscribeOptions): Promise<OpenedStream> {
  if (targets.length === 0) throw new Error('No voice host available');
  const body = JSON.stringify({ language: opts.language, context: opts.context });
  let lastErr = 'Failed to start voice stream';
  for (const [n, target] of targets.entries()) {
    const limit = n === targets.length - 1 ? START_LIMIT_MS : NEXT_HOST_MS;
    try {
      const res = record(await api(target.url, '/api/transcribe/start', { method: 'POST', headers, body }, limit));
      const streamId = typeof res['stream_id'] === 'string' ? res['stream_id'] : '';
      if (streamId) return { target, streamId };
      lastErr = `${target.name}: missing stream_id`;
    } catch (e: unknown) {
      lastErr = `${target.name}: ${errorMessage(e)}`;
    }
  }
  throw new Error(lastErr);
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
  private readonly abort = new AbortController();

  constructor(open: () => Promise<OpenedStream>, callbacks: VoiceStreamCallbacks) {
    this.callbacks = callbacks;
    this.opening = this.start(open);
    this.opening.catch((e: unknown) => {
      if (!this.canceled) callbacks.onFailed?.(e);
    });
  }

  private async start(open: () => Promise<OpenedStream>): Promise<StreamRunner> {
    const capture = await startPcmCapture({
      onPcm: (pcm) => {
        if (this.runner) this.runner.push(pcm);
        else this.early.push(pcm);
      },
      onLost: (reason) => this.callbacks.onLost?.(reason.message),
      signal: this.abort.signal,
    });
    this.capture = capture;
    try {
      this.abort.signal.throwIfAborted();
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
    this.abort.abort();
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
