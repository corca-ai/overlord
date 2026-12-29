// A microphone that hears what the test says, and the browser's sound around it.
const processor = { onaudioprocess: null as ((ev: unknown) => void) | null, connect() {}, disconnect() {} };
const node = { connect() {}, disconnect() {}, gain: { value: 1 } };

interface Track {
  onended?: (() => void) | null;
  stop: () => void;
}
export const microphone = {
  /** How often it was turned on. */
  uses: 0,
  tracks: [] as Track[],
  state: 'running',
  resume: (): Promise<void> => Promise.resolve(),
  say(seconds: number): void {
    processor.onaudioprocess?.({ inputBuffer: { getChannelData: () => new Float32Array(16_000 * seconds) } });
  },
};

class Sound {
  state = microphone.state;
  sampleRate = 16_000;
  destination = node;
  createMediaStreamSource = (): typeof node => node;
  createScriptProcessor = (): typeof processor => processor;
  createGain = (): typeof node => node;
  close = (): Promise<void> => Promise.resolve();
  resume = (): Promise<void> => microphone.resume();
}

/** Every test begins with one that works. */
export function plugIn(): void {
  Object.assign(microphone, { uses: 0, tracks: [], state: 'running', resume: () => Promise.resolve() });
  const getUserMedia = (): Promise<object> => {
    microphone.uses++;
    return Promise.resolve({ getTracks: () => microphone.tracks });
  };
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
  Object.assign(globalThis, { AudioContext: Sound });
}
