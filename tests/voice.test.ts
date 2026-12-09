import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  applyComposerKey,
  applyComposerText,
  buildVoiceContext,
  parseVoiceHostList,
  pickVoiceTargets,
  transcribeAudio,
  type VoiceHostInfo,
} from '../web/src/voice';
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

test('buildVoiceContext merges user keywords with dynamic session terms and deduplicates', () => {
  const session = {
    cwd: '/workspace/overlord',
    branch: 'feat/voice',
    agent: 'claude',
    latestRequest: 'Update `VoiceComposer.svelte` and `voice.ts`',
    latestResponse: 'Edited `voice.ts` and `overlord` config',
  } as unknown as Session;

  const ctx = buildVoiceContext('Overlord, Qwen3-ASR\ntmux', session);
  assert.equal(ctx, 'Overlord, Qwen3-ASR, tmux, feat/voice, claude, VoiceComposer.svelte, voice.ts');
});

test('composer text and key helpers support insertion, backspace, navigation, and escape', () => {
  assert.deepEqual(applyComposerText('hello world', [5, 11], '!'), { value: 'hello!', caret: 6 });
  assert.deepEqual(applyComposerKey('hello', [5, 5], 'BSpace'), { value: 'hell', caret: 4 });
  assert.deepEqual(applyComposerKey('hello', [1, 4], 'BSpace'), { value: 'ho', caret: 1 });
  assert.deepEqual(applyComposerKey('hello', [2, 2], 'Left'), { value: 'hello', caret: 1 });
  assert.deepEqual(applyComposerKey('hello', [2, 2], 'Enter'), { value: 'he\nllo', caret: 3 });
  assert.equal(applyComposerKey('hello', [0, 0], 'Escape'), 'cancel');
});

test('transcribeAudio sends audio_base64 wire field and fails over to next host', async () => {
  const seen: { url: string; body: Record<string, unknown> }[] = [];
  const prevFetch = globalThis.fetch;
  globalThis.fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    seen.push({ url, body: JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown> });
    if (seen.length === 1) return new Response(JSON.stringify({ error: 'busy' }), { status: 503 });
    return new Response(JSON.stringify({ text: 'hello world' }), { status: 200 });
  };
  try {
    const blob = new Blob([new Uint8Array([1, 2, 3])], { type: 'audio/mp4' });
    const res = await transcribeAudio(
      [
        { name: 'host-a', url: 'https://host-a.example' },
        { name: 'host-b', url: 'https://host-b.example' },
      ],
      blob,
      { language: 'Korean', context: 'overlord' },
    );
    assert.equal(res.host, 'host-b');
    assert.equal(res.text, 'hello world');
    assert.equal(seen.length, 2);
    assert.deepEqual(Object.keys(seen[0]?.body ?? {}).sort(), ['audio_base64', 'context', 'language', 'mime']);
    assert.equal(seen[0]?.body['audio_base64'], 'AQID');
  } finally {
    globalThis.fetch = prevFetch;
  }
});
