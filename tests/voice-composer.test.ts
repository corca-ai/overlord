import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import './page/svelte-loader';
import './page/browser';
import { pause, until } from './page/page';

const { flushSync, mount, unmount } = await import('svelte');
const { default: VoiceComposer } = await import('../web/src/VoiceComposer.svelte');

type Composer = { text: (value: string) => void; key: (key: string) => void };
const processor = { onaudioprocess: null as ((ev: unknown) => void) | null, connect() {}, disconnect() {} };
const node = { connect() {}, disconnect() {}, gain: { value: 1 } };
const real = { fetch: globalThis.fetch, media: Object.getOwnPropertyDescriptor(navigator, 'mediaDevices') };
let composer: Composer;
let syllable = '';
let closed = false;
/** Lets the voice host answer its first request. */
let ready: () => void;
/** Samples the host received with each request. */
let heard: number[] = [];
let microphone: () => Promise<unknown>;

const say = (seconds: number): void => {
  processor.onaudioprocess?.({ inputBuffer: { getChannelData: () => new Float32Array(16_000 * seconds) } });
};
const field = (): HTMLTextAreaElement => document.querySelector('textarea')!;
const button = (name: string): HTMLButtonElement =>
  [...document.querySelectorAll('button')].find((b) => (b.getAttribute('aria-label') ?? b.textContent) === name)!;

beforeEach(() => {
  heard = [];
  closed = false;
  const opened = new Promise<void>((resolve) => {
    ready = resolve;
  });
  microphone = () => Promise.resolve({ getTracks: () => [] });
  Object.defineProperty(navigator, 'mediaDevices', {
    value: { getUserMedia: () => microphone() },
    configurable: true,
  });
  Object.assign(globalThis, {
    AudioContext: class {
      state = 'running';
      sampleRate = 16_000;
      destination = node;
      createMediaStreamSource = () => node;
      createScriptProcessor = () => processor;
      createGain = () => node;
      close = () => Promise.resolve();
    },
    fetch: async (url: string, init?: RequestInit) => {
      if (url.endsWith('/api/capabilities')) return Response.json({ voice: true });
      if (url.endsWith('/start')) {
        await opened;
        return Response.json({ stream_id: 's' });
      }
      const body = JSON.parse(String(init?.body)) as { pcm_s16le_base64?: string };
      heard.push(atob(body.pcm_s16le_base64 ?? '').length / 2);
      return Response.json({ text: url.endsWith('/finish') ? 'all of it' : 'a part' });
    },
  });
  composer = mount(VoiceComposer, {
    target: document.body,
    props: {
      hosts: [{ name: 'mac', url: 'https://voice.example', online: true }],
      voiceHosts: 'mac',
      language: '',
      keywords: '',
      session: null,
      // The keyboard hands over the syllable it is composing.
      onflush: () => {
        if (syllable) composer.text(syllable);
        syllable = '';
      },
      onsend: () => {},
      onclose: () => {
        closed = true;
      },
    },
  }) as unknown as Composer;
  flushSync();
});
afterEach(async () => {
  await unmount(composer);
  document.body.innerHTML = '';
  globalThis.fetch = real.fetch;
  if (real.media) Object.defineProperty(navigator, 'mediaDevices', real.media);
});

test('what is said before a host is ready is recognized, also if that was all', async () => {
  await until('the microphone', () => document.body.textContent?.includes('Listening'));
  say(2);
  button('Done').click();
  await pause(20);
  say(1);
  ready();
  await until('the text', () => field().value === 'all of it');
  assert.equal(
    heard.reduce((a, b) => a + b, 0),
    32_000,
    'only what was said before Done',
  );
});

test('nothing can be typed that the next words would take away', async () => {
  ready();
  await until('the host', () => document.body.textContent?.includes('Live (mac)'));
  say(1);
  await until('some words', () => field().value === 'a part');
  assert.equal(field().readOnly, true);
  composer.text('typed');
  composer.key('Backspace');
  flushSync();
  assert.equal(field().value, 'a part');
  button('Done').click();
  await until('all words', () => field().value === 'all of it' && !field().readOnly);
  composer.text('!');
  flushSync();
  assert.equal(field().value, 'all of it!');
  composer.key('Escape');
  assert.equal(closed, true);
});

test('a syllable still being composed is kept when the recording begins', async () => {
  ready();
  await until('the host', () => document.body.textContent.includes('Live (mac)'));
  button('Done').click();
  await until('the text', () => field().value === 'all of it' && !field().readOnly);
  composer.text(' plus ');
  syllable = '한';
  button('Record voice').click();
  await until('the host again', () => document.body.textContent.includes('Live (mac)'));
  button('Done').click();
  await until('the end', () => !field().readOnly);
  assert.match(field().value, /^all of it plus 한/);
});

test('what was typed while a recording ran does not turn up afterwards', async () => {
  ready();
  await until('the host', () => document.body.textContent.includes('Live (mac)'));
  syllable = '한';
  button('Done').click();
  await until('the end', () => !field().readOnly);
  assert.equal(syllable, '', 'the keyboard has nothing left to hand over');
  assert.equal(field().value, 'all of it');
});
