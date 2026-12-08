import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createHangulComposer } from '../web/src/hangul';
import {
  boundedDragOffset,
  middleDragAxis,
  pickVerticalAltIndex,
  spaceDirection,
  stepSnapIndex,
  swipeDownFirst,
  swipeUpCancelled,
  swipeUpShift,
} from '../web/src/vkb-gesture';

function compose(jamos: string[]): string {
  const c = createHangulComposer();
  let out = '';
  for (const j of jamos) out += c.input(j).commit;
  return out + c.flush();
}

test('composes standard Dubeolsik syllables, compound vowels, and compound finals', () => {
  assert.equal(compose(['ㅎ', 'ㅏ', 'ㄴ', 'ㄱ', 'ㅡ', 'ㄹ']), '한글');
  assert.equal(compose(['ㅇ', 'ㅏ', 'ㄴ', 'ㄴ', 'ㅕ', 'ㅇ', 'ㅎ', 'ㅏ', 'ㅅ', 'ㅔ', 'ㅇ', 'ㅛ']), '안녕하세요');
  assert.equal(compose(['ㄷ', 'ㅏ', 'ㄹ', 'ㄱ']), '닭');
  assert.equal(compose(['ㄱ', 'ㅗ', 'ㅏ', 'ㅇ', 'ㅇ', 'ㅜ', 'ㅓ', 'ㄴ']), '광원');
  assert.equal(compose(['ㅇ', 'ㅡ', 'ㅣ', 'ㅅ', 'ㅏ']), '의사');
  assert.equal(compose(['ㅃ', 'ㅏ', 'ㄹ', 'ㄱ', 'ㅏ', 'ㄴ']), '빨간');
  assert.equal(compose(['ㅇ', 'ㅒ', 'ㄱ', 'ㅣ']), '얘기');
});

test('splits single and compound final consonants on following vowel (도깨비불)', () => {
  assert.equal(compose(['ㅎ', 'ㅏ', 'ㄴ', 'ㅏ']), '하나');
  assert.equal(compose(['ㄷ', 'ㅏ', 'ㄹ', 'ㄱ', 'ㅏ']), '달가');
  assert.equal(compose(['ㄷ', 'ㅏ', 'ㄹ', 'ㄱ', 'ㅇ', 'ㅣ']), '닭이');
  assert.equal(compose(['ㄱ', 'ㅏ', 'ㅂ', 'ㅅ', 'ㅇ', 'ㅡ', 'ㄴ']), '값은');
  assert.equal(compose(['ㄱ', 'ㅏ', 'ㅂ', 'ㅅ', 'ㅏ']), '갑사');
});

test('handles consonants that cannot be final consonants (ㄸ, ㅃ, ㅉ)', () => {
  assert.equal(compose(['ㅎ', 'ㅏ', 'ㄸ', 'ㅏ']), '하따');
  assert.equal(compose(['ㅇ', 'ㅏ', 'ㅃ', 'ㅏ']), '아빠');
  assert.equal(compose(['ㄱ', 'ㅏ', 'ㅉ', 'ㅏ']), '가짜');
});

test('backspace unwinds compound finals, compound vowels, and initial consonants step by step', () => {
  const c = createHangulComposer();
  for (const j of ['ㄱ', 'ㅗ', 'ㅏ', 'ㄹ', 'ㄱ']) c.input(j);
  assert.equal(c.composing(), '괅');
  assert.deepEqual(c.backspace(), { composing: '괄', handled: true });
  assert.deepEqual(c.backspace(), { composing: '과', handled: true });
  assert.deepEqual(c.backspace(), { composing: '고', handled: true });
  assert.deepEqual(c.backspace(), { composing: 'ㄱ', handled: true });
  assert.deepEqual(c.backspace(), { composing: '', handled: true });
  assert.deepEqual(c.backspace(), { composing: '', handled: false });
});

test('non-jamo characters and standalone vowels commit cleanly', () => {
  assert.equal(compose(['ㅎ', 'ㅏ', 'ㄴ', ' ', 'ㄱ', 'ㅡ', 'ㄹ', '!']), '한 글!');
  assert.equal(compose(['ㅋ', 'ㅋ', 'ㅋ']), 'ㅋㅋㅋ');
  assert.equal(compose(['ㅗ', 'ㅏ', 'ㅓ']), 'ㅘㅓ');
});

test('swipeUpShift activates above upward threshold and uses hysteresis when dragging back down', () => {
  assert.equal(swipeUpShift(100, 90, false), false);
  assert.equal(swipeUpShift(100, 84, false), true);
  assert.equal(swipeUpShift(100, 87, true), true);
  assert.equal(swipeUpShift(100, 89, true), false);
});

test('swipeDownFirst activates below downward threshold and uses hysteresis when dragging back up', () => {
  assert.equal(swipeDownFirst(100, 110, false), false);
  assert.equal(swipeDownFirst(100, 116, false), true);
  assert.equal(swipeDownFirst(100, 113, true), true);
  assert.equal(swipeDownFirst(100, 111, true), false);
  assert.equal(swipeUpCancelled(35, 80), false);
  assert.equal(swipeUpCancelled(40, 35), true);
});

test('middleDragAxis distinguishes horizontal swipe, upward Shift, and downward hide', () => {
  assert.equal(middleDragAxis(5, -5), null);
  assert.equal(middleDragAxis(-15, -4), null);
  assert.equal(middleDragAxis(-28, -4), 'horizontal');
  assert.equal(middleDragAxis(30, 6), 'horizontal');
  assert.equal(middleDragAxis(3, -18), 'up');
  assert.equal(middleDragAxis(-8, -18), 'up');
  assert.equal(middleDragAxis(4, 42), 'down');
  assert.equal(middleDragAxis(4, 20), null);
});

test('stepSnapIndex moves strictly one stop per gesture across two pages (home and right)', () => {
  assert.equal(stepSnapIndex(0, -20, 2), 0);
  assert.equal(stepSnapIndex(0, -40, 2), 1);
  assert.equal(stepSnapIndex(0, 40, 2), 0);
  assert.equal(stepSnapIndex(1, 40, 2), 0);
  assert.equal(stepSnapIndex(1, -60, 2), 1);
});

test('boundedDragOffset hard-clamps visual drag to adjacent stops without bounce', () => {
  const snaps = [0, 120] as const;
  assert.equal(boundedDragOffset(0, -40, snaps), 40);
  assert.equal(boundedDragOffset(0, 50, snaps), 0);
  assert.equal(boundedDragOffset(0, -200, snaps), 120);
  assert.equal(boundedDragOffset(1, -50, snaps), 120);
});

test('pickVerticalAltIndex steps upward through stacked swipe-up options', () => {
  assert.equal(pickVerticalAltIndex(100, 80, 3), 0);
  assert.equal(pickVerticalAltIndex(100, 48, 3), 1);
  assert.equal(pickVerticalAltIndex(100, 12, 3), 2);
  assert.equal(pickVerticalAltIndex(100, -50, 3), 2);
  assert.equal(pickVerticalAltIndex(100, 80, 2), 0);
  assert.equal(pickVerticalAltIndex(100, 48, 2), 1);
});

test('swipeUpCancelled cancels an open swipe-up only past lateral angle and scaled distance', () => {
  assert.equal(swipeUpCancelled(10, 0), false);
  assert.equal(swipeUpCancelled(-28, 0), true);
  assert.equal(swipeUpCancelled(30, 0), true);
  assert.equal(swipeUpCancelled(35, -80), false);
  assert.equal(swipeUpCancelled(40, -35), true);
  assert.equal(swipeUpShift(200, 175, false, 82), false);
  assert.equal(swipeUpShift(200, 168, false, 82), true);
  assert.equal(pickVerticalAltIndex(200, 120, 3, 82), 0);
  assert.equal(pickVerticalAltIndex(200, 100, 3, 82), 1);
  // Upward overshoot past the top of the stack cancels input.
  assert.equal(swipeUpCancelled(0, -70, 41, 1), false);
  assert.equal(swipeUpCancelled(0, -80, 41, 1), true);
  assert.equal(swipeUpCancelled(0, -130, 41, 3), false);
  assert.equal(swipeUpCancelled(0, -145, 41, 3), true);
});

test('spaceDirection detects all four directions outside dead zone, rejects diagonal start, and preserves hysteresis', () => {
  assert.equal(spaceDirection(5, 5, null), null);
  assert.equal(spaceDirection(-18, 2, null), 'Left');
  assert.equal(spaceDirection(18, -2, null), 'Right');
  assert.equal(spaceDirection(2, -18, null), 'Up');
  assert.equal(spaceDirection(-2, 18, null), 'Down');
  assert.equal(spaceDirection(20, 18, null), null);
  assert.equal(spaceDirection(18, 0, null, 28), null);
  assert.equal(spaceDirection(30, 4, null, 28), 'Right');
  assert.equal(spaceDirection(-15, -17, 'Left'), 'Left');
  assert.equal(spaceDirection(-15, -24, 'Left'), 'Up');
});
