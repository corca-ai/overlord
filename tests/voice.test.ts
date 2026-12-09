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
import { concatInt16, downsampleTo16k, int16ToBase64, mergeStreamText } from '../web/src/voice-stream';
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
