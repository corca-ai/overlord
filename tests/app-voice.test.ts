// Words that were dictated on a phone, on their way to the terminal.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/browser';
import { session, type FakeHost } from './page/host';
import { Page, pause, until } from './page/page';
import { buildArcGeometry, detectSwipeUpHand } from '../web/src/vkb-arc-menu';

const LANGUAGE = 'Switch language · hold or swipe up for Emoji / Math';
let page: Page;
let mac: FakeHost;
afterEach(() => page.close());

const node = { connect: () => undefined, disconnect: () => undefined, gain: { value: 1 } };
class Microphone {
  state = 'running';
  sampleRate = 16000;
  destination = node;
  createMediaStreamSource = (): typeof node => node;
  createScriptProcessor = (): object => ({ ...node, onaudioprocess: null });
  createGain = (): typeof node => node;
  close = (): Promise<void> => Promise.resolve();
}

/** Swipes up from Space to the microphone, the first of its menu. */
function openComposer(): void {
  const space = [...document.querySelectorAll('.vkb-dock button')].find((b) =>
    b.getAttribute('aria-label')?.startsWith('Space'),
  )!;
  const touch = (type: string, clientX: number, clientY: number): void => {
    const at = { pointerId: 1, pointerType: 'touch', clientX, clientY };
    space.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, ...at }));
  };
  const { hand } = detectSwipeUpHand(0, -40, 300, innerWidth)!;
  const voice = buildArcGeometry({ x: 300, y: 700 }, Math.PI / 2, hand, innerWidth).items[0]!;
  touch('pointerdown', 300, 700);
  touch('pointermove', 300, 660);
  touch('pointermove', voice.x, voice.y);
  touch('pointermove', voice.x, voice.y);
  touch('pointerup', voice.x, voice.y);
}

/** Speaks nothing yet; counts how often the microphone was turned on. */
async function listen(path: string): Promise<() => number> {
  let turnedOn = 0;
  const getUserMedia = (): Promise<object> => Promise.resolve({ getTracks: () => [], n: ++turnedOn });
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
  Object.assign(globalThis, { AudioContext: Microphone });
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, path, feeds: true });
  mac = page.hosts['mac']!;
  mac.answers['/api/capabilities'] = () => ({ voice: true });
  mac.answers['/api/transcribe/start'] = () => ({ stream_id: 's' });
  mac.answers['/api/transcribe/finish'] = () => ({ text: '' });
  await until('the keyboard', () => page.find('#screen.remote') && page.key('a'));
  openComposer();
  await until('the microphone', () => page.find('.voice-composer')?.textContent.includes('Live'));
  await page.click('Done');
  await until('typing', () => (page.find('.voice-textarea') as HTMLTextAreaElement | null)?.readOnly === false);
  return () => turnedOn;
}

test('the microphone stays off when the composer was left with its terminal', async () => {
  const turnedOn = await listen('/t/mac/1');
  history.pushState(null, '', '/');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await until('the list', () => !page.find('.voice-composer'));
  await page.click('mac|%2');
  await until('the terminal', () => page.find('#screen.remote') && page.key('a'));
  assert.equal(turnedOn(), 1);
  assert.equal(page.find('.voice-composer'), null);
});

test('a syllable being composed is sent with the words, or closed with them', async () => {
  await listen('/t/mac/1');
  await page.tap(LANGUAGE);
  await until('the Korean keys', () => page.key('ㅎ'));
  await page.tap(...Array.from('ㅎㅏㄴㄱㅡㄹ'));
  page.find('.voice-btn.send')!.click();
  await until('the words', () => mac.typed('%1').includes('<Enter>'));
  await page.tap(...Array.from('ㄴㅏ'));
  await page.tap('Enter');
  await until('what was typed next', () => mac.typed('%1').split('<Enter>').length === 3);
  assert.equal(mac.typed('%1'), '한글<Enter>나<Enter>');
});

test('dictated words are sent though the file browser lies over the terminal', async () => {
  const getUserMedia = (): Promise<object> => Promise.resolve({ getTracks: () => [] });
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
  Object.assign(globalThis, { AudioContext: Microphone });
  page = new Page({ hosts: { mac: [session('%1')] }, path: '/t/mac/1', feeds: true });
  mac = page.hosts['mac']!;
  mac.answers['/api/capabilities'] = () => ({ voice: true });
  mac.answers['/api/transcribe/start'] = () => ({ stream_id: 's' });
  mac.answers['/api/transcribe/finish'] = () => ({ text: 'dictated words' });
  await until('the keyboard', () => page.key('a'));
  openComposer();
  await until('the microphone', () => page.find('.voice-composer')?.textContent.includes('Live'));
  history.pushState(null, '', '/t/mac/1?drawer=files');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await until('the file browser', () => page.find('.side-panel'));
  await page.click('Done');
  await until(
    'the words',
    () => (page.find('.voice-textarea') as HTMLTextAreaElement | null)?.value === 'dictated words',
  );
  page.find('.voice-btn.send')!.click();
  await until('the words in the pane', () => mac.typed('%1').includes('dictated words'));
  assert.equal(page.find('.voice-composer'), null);
});

test('words dictated to one terminal wait there while another is in front', async () => {
  await listen('/t/mac/1');
  await page.tap('a', 'b');
  const words = (): string | undefined => (page.find('.voice-textarea') as HTMLTextAreaElement | null)?.value;
  await until('the words', () => words() === 'ab');
  history.pushState(null, '', '/t/mac/2');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await until('the composer to go', () => !page.find('.voice-composer'));
  await page.tap('c');
  await until('the key in the pane in front', () => mac.typed('%2') === 'c');
  history.pushState(null, '', '/t/mac/1');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await pause(50);
  await until('the first terminal', () => page.key('a'));
  openComposer();
  await until('the words again', () => words() === 'ab');
  assert.equal(mac.typed('%1'), '');
});

const words = (): string | undefined => (page.find('.voice-textarea') as HTMLTextAreaElement | null)?.value;
async function visit(path: string): Promise<void> {
  history.pushState(null, '', path);
  window.dispatchEvent(new PopStateEvent('popstate'));
  await pause(50);
  await until('the page', () => true);
}

test('a syllable being composed waits with the words before it', async () => {
  await listen('/t/mac/1');
  await page.tap(LANGUAGE);
  await until('the Korean keys', () => page.key('ㅎ'));
  await page.tap(...Array.from('ㅎㅏㄴㄱㅡㄹ'));
  await visit('/t/mac/2');
  await visit('/t/mac/1');
  await until('the keyboard', () => page.find('.vkb-dock button'));
  openComposer();
  await until('the words again', () => words() === '한글');
  assert.equal(mac.typed('%1') + mac.typed('%2'), '');
});

test('what was still being recognized when somebody left waits as well', async () => {
  await listen('/t/mac/1');
  let recognize = (): void => {};
  const recognized = new Promise<void>((resolve) => (recognize = resolve));
  mac.answers['/api/transcribe/finish'] = async () => {
    await recognized;
    return { text: 'late words' };
  };
  await page.click('Record voice');
  await until('the microphone', () => page.find('.voice-composer')?.textContent.includes('Live'));
  await page.click('Done');
  await visit('/t/mac/2');
  recognize();
  await visit('/t/mac/1');
  await until('the keyboard', () => page.key('a'));
  openComposer();
  await until('the words', () => words() === 'late words');
});

test('what is recognized late joins what is being dictated by then', async () => {
  await listen('/t/mac/1');
  let recognize = (): void => {};
  const recognized = new Promise<void>((resolve) => (recognize = resolve));
  let asked = 0;
  mac.answers['/api/transcribe/finish'] = async () => {
    if (asked++) return { text: 'second' };
    await recognized;
    return { text: 'late words' };
  };
  const listening = (): boolean | undefined => page.find('.voice-composer')?.textContent.includes('Live');
  await page.click('Record voice');
  await until('the microphone', listening);
  await page.click('Done');
  await visit('/t/mac/2');
  await visit('/t/mac/1');
  await until('the keyboard', () => page.key('a'));
  openComposer();
  await until('the microphone again', listening);
  recognize();
  await until('the late words', () => words() === 'late words');
  await page.click('Done');
  await until('all of it', () => words() === 'late words second');
});
