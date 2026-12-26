import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  applyComposerKey,
  applyComposerText,
  buildVoiceContext,
  parseVoiceHostList,
  pickVoiceTargets,
  type VoiceHostInfo,
} from '../web/src/voice';
import {
  concatInt16,
  downsampleTo16k,
  int16ToBase64,
  mergeStreamText,
  startVoiceStream,
} from '../web/src/voice-stream';
import type { Session } from '../web/src/protocol';

const HOSTS: readonly VoiceHostInfo[] = [
  { name: 'host-a', url: 'https://host-a.example', online: true, voice: true },
  { name: 'host-b', url: 'https://host-b.example', online: true, voice: true },
  { name: 'host-c', url: 'https://host-c.example', online: true, voice: false },
  { name: 'offline', url: 'https://off.example', online: false, voice: true },
];

test('parseVoiceHostList splits commas/spaces, lowercases, and deduplicates', () => {
  assert.deepEqual(parseVoiceHostList(' host-b, HOST-A  host-b\n'), ['host-b', 'host-a']);
  assert.deepEqual(parseVoiceHostList('  '), []);
});

test('pickVoiceTargets auto-discovers voice hosts and rotates round-robin', () => {
  assert.deepEqual(
    pickVoiceTargets(HOSTS, '', 0).map((t) => t.name),
    ['host-a', 'host-b'],
  );
  assert.deepEqual(
    pickVoiceTargets(HOSTS, '', 1).map((t) => t.name),
    ['host-b', 'host-a'],
  );
});

test('pickVoiceTargets honors configured host order, filters offline, and rotates', () => {
  assert.deepEqual(
    pickVoiceTargets(HOSTS, 'host-b, offline, host-a', 0).map((t) => t.name),
    ['host-b', 'host-a'],
  );
  assert.deepEqual(
    pickVoiceTargets(HOSTS, 'host-b, offline, host-a', 1).map((t) => t.name),
    ['host-a', 'host-b'],
  );
  assert.deepEqual(
    pickVoiceTargets(HOSTS, 'host-b', 3).map((t) => t.name),
    ['host-b'],
  );
});

test('buildVoiceContext merges keywords, dynamic terms, and prefers actually sent text over latestRequest', () => {
  const session = {
    cwd: '/workspace/overlord',
    branch: 'feat/voice',
    agent: 'claude',
    latestRequest: 'Update `VoiceComposer.svelte` and `voice.ts`',
    latestResponse: 'Edited `voice.ts` and `overlord` config',
  } as unknown as Session;

  const ctx = buildVoiceContext('Overlord, Qwen3-ASR\ntmux', session);
  assert.equal(
    ctx,
    [
      'Overlord, Qwen3-ASR, tmux, feat/voice, claude, VoiceComposer.svelte, voice.ts',
      'Update VoiceComposer.svelte and voice.ts',
      'Edited voice.ts and overlord config',
    ].join('\n'),
  );

  const withSent = buildVoiceContext('Overlord', session, '내가 수정해서 보낸 최종 텍스트');
  assert.ok(withSent.includes('\n내가 수정해서 보낸 최종 텍스트\n'));
  assert.ok(!withSent.includes('Update VoiceComposer.svelte'));
});

test('composer text and key helpers support insertion, backspace, navigation, and escape', () => {
  assert.deepEqual(applyComposerText('hello world', [5, 11], '!'), { value: 'hello!', caret: 6 });
  assert.deepEqual(applyComposerKey('hello', [5, 5], 'BSpace'), { value: 'hell', caret: 4 });
  assert.deepEqual(applyComposerKey('hello', [1, 4], 'BSpace'), { value: 'ho', caret: 1 });
  assert.deepEqual(applyComposerKey('hello', [2, 2], 'Left'), { value: 'hello', caret: 1 });
  assert.deepEqual(applyComposerKey('hello', [2, 2], 'Enter'), { value: 'he\nllo', caret: 3 });
  assert.equal(applyComposerKey('hello', [0, 0], 'Escape'), 'cancel');
});

test('downsampleTo16k, concatInt16, int16ToBase64, and mergeStreamText handle PCM streaming', () => {
  const pcm48k = new Float32Array([0.5, 0.5, 0.5, -1, -1, -1]);
  const pcm16k = downsampleTo16k(pcm48k, 48000);
  assert.equal(pcm16k.length, 2);
  assert.ok(pcm16k[0]! > 16000 && pcm16k[0]! < 16500);
  assert.equal(pcm16k[1], -32768);

  const joined = concatInt16([new Int16Array([1, 2]), new Int16Array([3])]);
  assert.deepEqual([...joined], [1, 2, 3]);
  assert.equal(int16ToBase64(new Int16Array([0x0102])), 'AgE=');

  assert.equal(mergeStreamText('', '안녕'), '안녕');
  assert.equal(mergeStreamText('기존 텍스트', '추가'), '기존 텍스트 추가');
  assert.equal(mergeStreamText('기존 ', '추가'), '기존 추가');
  assert.equal(mergeStreamText('기존', ''), '기존');
});

/** A microphone that says what it is told, and a voice server that answers with `reply`. */
function fakeVoice(reply: (path: string) => Response | Promise<Response>) {
  const processor = { onaudioprocess: null as ((ev: unknown) => void) | null, connect() {}, disconnect() {} };
  const node = { connect() {}, disconnect() {}, gain: { value: 1 } };
  class FakeAudioContext {
    state = 'running';
    sampleRate = 16000;
    destination = node;
    createMediaStreamSource = () => node;
    createScriptProcessor = () => processor;
    createGain = () => node;
    close = () => Promise.resolve();
  }
  const mediaDevices = { getUserMedia: () => Promise.resolve({ getTracks: () => [] }) };
  Object.defineProperty(globalThis, 'navigator', { value: { mediaDevices }, configurable: true });
  Object.assign(globalThis, {
    AudioContext: FakeAudioContext,
    fetch: (url: string) => Promise.resolve(reply(new URL(url).pathname.replace('/api/transcribe/', ''))),
  });
  return {
    say: (samples: number) => {
      processor.onaudioprocess?.({ inputBuffer: { getChannelData: () => new Float32Array(samples) } });
    },
  };
}

const HOST = [{ name: 'host-a', url: 'https://host-a.example' }];
const json = (body: unknown, status = 200): Response => new Response(JSON.stringify(body), { status });

test('speech that did not reach the server is admitted, at once and with the final text', async (t) => {
  const real = { fetch: globalThis.fetch, navigator: Object.getOwnPropertyDescriptor(globalThis, 'navigator') };
  t.after(() => {
    globalThis.fetch = real.fetch;
    if (real.navigator) Object.defineProperty(globalThis, 'navigator', real.navigator);
  });
  for (const failing of [false, true]) {
    const voice = fakeVoice((path) => {
      if (path === 'start') return json({ stream_id: 's' });
      if (path === 'chunk') return failing ? json({ error: 'busy' }, 502) : json({ text: 'hi' });
      return json({ text: 'hi there' });
    });
    const errors: string[] = [];
    const callbacks = { onPartial: () => {}, onError: (message: string) => errors.push(message) };
    const stream = await startVoiceStream(HOST, { language: '', context: '' }, callbacks);
    voice.say(8000);
    await new Promise((done) => setTimeout(done, 20));
    assert.equal(errors.length, failing ? 1 : 0);
    const result = await stream.finish();
    assert.deepEqual([result.text, result.incomplete], ['hi there', failing]);
  }
});

test('the browser waits for the voice server as long as the daemon does', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  const waiting: string[] = [];
  const voice = fakeVoice((path) => {
    if (path === 'start') return json({ stream_id: 's' });
    waiting.push(path);
    return new Promise(() => {});
  });
  const real = globalThis.fetch;
  globalThis.fetch = ((url: string, init?: RequestInit) =>
    Promise.race([
      real(url),
      new Promise((_, reject) => init?.signal?.addEventListener('abort', () => reject(new Error('aborted')))),
    ])) as typeof fetch;
  const settle = async (): Promise<void> => {
    for (let i = 0; i < 20; i++) await Promise.resolve();
  };
  const stream = await startVoiceStream(HOST, { language: '', context: '' }, { onPartial: () => {} });
  voice.say(8000);
  let failure = '';
  const finished = stream.finish().catch((e: unknown) => {
    failure = String(e);
  });
  await settle();
  t.mock.timers.tick(20_000);
  await settle();
  assert.deepEqual(waiting, ['chunk'], 'the daemon may still answer');
  t.mock.timers.tick(2_000);
  await settle();
  assert.deepEqual(waiting, ['chunk', 'finish']);
  t.mock.timers.tick(45_000);
  await settle();
  assert.equal(failure, '');
  t.mock.timers.tick(2_000);
  await finished;
  assert.match(failure, /timeout/);
});
