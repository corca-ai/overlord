// Words that were dictated on a phone, on their way to the terminal.
import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/browser';
import { session, type FakeHost } from './page/host';
import { Page, until } from './page/page';
import { buildArcGeometry, detectSwipeUpHand } from '../web/src/vkb-arc-menu';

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

test('dictated words are sent though the file browser lies over the terminal', async () => {
  const getUserMedia = (): Promise<object> => Promise.resolve({ getTracks: () => [] });
  Object.defineProperty(navigator, 'mediaDevices', { value: { getUserMedia }, configurable: true });
  Object.assign(globalThis, { AudioContext: Microphone });
  page = new Page({ hosts: { mac: [session('%1')] }, path: '/t/mac/1?drawer=files', feeds: true });
  mac = page.hosts['mac']!;
  mac.answers['/api/capabilities'] = () => ({ voice: true });
  mac.answers['/api/transcribe/start'] = () => ({ stream_id: 's' });
  mac.answers['/api/transcribe/finish'] = () => ({ text: 'dictated words' });
  await until('the file browser and the keyboard', () => page.find('.side-panel') && page.key('a'));
  openComposer();
  await until('the microphone', () => page.find('.voice-composer')?.textContent.includes('Live'));
  await page.click('Done');
  await until(
    'the words',
    () => (page.find('.voice-textarea') as HTMLTextAreaElement | null)?.value === 'dictated words',
  );
  page.find('.voice-btn.send')!.click();
  await until('the words in the pane', () => mac.typed('%1').includes('dictated words'));
  assert.equal(page.find('.voice-composer'), null);
});
