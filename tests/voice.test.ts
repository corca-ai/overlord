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
import type { Session } from '../web/src/protocol';

const HOSTS: readonly VoiceHostInfo[] = [
  { name: 'm4', url: 'https://m4.ts', online: true, voice: true },
  { name: 'm5m', url: 'https://m5m.ts', online: true, voice: true },
  { name: 'm2', url: 'https://m2.ts', online: true, voice: false },
  { name: 'offline', url: 'https://off.ts', online: false, voice: true },
];

test('parseVoiceHostList splits commas/spaces, lowercases, and deduplicates', () => {
  assert.deepEqual(parseVoiceHostList(' m5m, M4  m5m\n'), ['m5m', 'm4']);
  assert.deepEqual(parseVoiceHostList('  '), []);
});

test('pickVoiceTargets auto-discovers voice hosts and rotates round-robin', () => {
  assert.deepEqual(
    pickVoiceTargets(HOSTS, '', 0).map((t) => t.name),
    ['m4', 'm5m'],
  );
  assert.deepEqual(
    pickVoiceTargets(HOSTS, '', 1).map((t) => t.name),
    ['m5m', 'm4'],
  );
});

test('pickVoiceTargets honors configured host order, filters offline, and rotates', () => {
  assert.deepEqual(
    pickVoiceTargets(HOSTS, 'm5m, offline, m4', 0).map((t) => t.name),
    ['m5m', 'm4'],
  );
  assert.deepEqual(
    pickVoiceTargets(HOSTS, 'm5m, offline, m4', 1).map((t) => t.name),
    ['m4', 'm5m'],
  );
  assert.deepEqual(
    pickVoiceTargets(HOSTS, 'm5m', 3).map((t) => t.name),
    ['m5m'],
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
