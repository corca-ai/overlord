// The microphone as 16 kHz PCM, from when it is allowed until it is stopped or goes away.
const TARGET_SAMPLE_RATE = 16000;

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

export interface PcmCapture {
  /** May be called again. */
  stop: () => void;
}

interface CaptureOptions {
  onPcm: (pcm: Int16Array) => void;
  /** The microphone went away by itself: unplugged, forbidden, or taken by a call. */
  onLost: (reason: Error) => void;
  signal: AbortSignal;
}

/** How long the sound may pause, as while another program takes over, before it counts as gone. */
const PAUSE_LIMIT_MS = 1500;

/** A browser may leave a question about sound without an answer, which must not keep the microphone on. */
function unlessAborted<T>(work: Promise<T>, signal: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const abort = (): void => {
      reject(signal.reason as Error);
    };
    if (signal.aborted) abort();
    signal.addEventListener('abort', abort, { once: true });
    void work.then(resolve, reject).finally(() => {
      signal.removeEventListener('abort', abort);
    });
  });
}

export async function startPcmCapture(options: CaptureOptions): Promise<PcmCapture> {
  if (!navigator.mediaDevices?.getUserMedia) throw new Error('Microphone API unavailable');
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  try {
    return await listen(stream, options);
  } catch (e) {
    for (const track of stream.getTracks()) track.stop();
    throw e;
  }
}

/** Tells once when the sound stops though nobody asked for it. */
function watchForLoss(stream: MediaStream, ctx: AudioContext, onLost: (reason: Error) => void): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const unwatch = (): void => {
    clearTimeout(timer);
    ctx.onstatechange = null;
    for (const track of stream.getTracks()) track.onended = null;
  };
  const lost = (): void => {
    unwatch();
    onLost(new Error('The microphone was turned off'));
  };
  for (const track of stream.getTracks()) track.onended = lost;
  ctx.onstatechange = () => {
    clearTimeout(timer);
    if (ctx.state === 'running') return;
    timer = setTimeout(lost, PAUSE_LIMIT_MS);
    void ctx.resume().catch(() => {});
  };
  return unwatch;
}

/** Hands over every bit of sound of `stream`, until the returned function is called. */
function tap(stream: MediaStream, ctx: AudioContext, onPcm: (pcm: Int16Array) => void): () => void {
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
  return () => {
    processor.onaudioprocess = null;
    source.disconnect();
    processor.disconnect();
    sink.disconnect();
  };
}

async function listen(stream: MediaStream, { onPcm, onLost, signal }: CaptureOptions): Promise<PcmCapture> {
  const ctx = new AudioContext();
  const close = (): void => {
    void ctx.close().catch(() => {});
  };
  try {
    if (ctx.state === 'suspended') await unlessAborted(ctx.resume(), signal);
  } catch (e) {
    close();
    throw e;
  }
  const untap = tap(stream, ctx, onPcm);
  const unwatch = watchForLoss(stream, ctx, onLost);
  return {
    stop: () => {
      unwatch();
      untap();
      close();
      for (const track of stream.getTracks()) track.stop();
    },
  };
}
