// What is said to a terminal, and typed between, until it is sent.
import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';
import './page/plain';
import { pass, useClock } from './page/clock';
import { FakeHost } from './page/host';
import { microphone, plugIn } from './page/microphone';

const { Dictations } = await import('../web/src/dictation.svelte.ts');
type Dictation = NonNullable<ReturnType<InstanceType<typeof Dictations>['of']>>;

useClock();
let dictations: InstanceType<typeof Dictations>;
let host: FakeHost;
/** What the keyboard is composing, which it hands over when it is asked. */
let syllable = '';

beforeEach(() => {
  plugIn();
  syllable = '';
  host = new FakeHost('mac', '', []);
  host.answers['/api/transcribe/start'] = () => ({ stream_id: 's' });
  host.answers['/api/transcribe/chunk'] = () => ({ text: 'a part' });
  host.answers['/api/transcribe/finish'] = () => ({ text: 'all of it' });
  dictations = new Dictations({
    targets: () => Promise.resolve([{ name: 'mac', url: '' }]),
    hints: () => ({ language: '', context: '' }),
    flush: () => {
      const text = syllable;
      syllable = '';
      if (text) dictations.of('one')?.text(text);
    },
  });
});

async function begin(terminal = 'one'): Promise<Dictation> {
  dictations.open(terminal);
  await pass(20);
  return dictations.of(terminal)!;
}
/** The words of a recording are held back until the answer is called. */
function late(text: string): () => void {
  let answer = (): void => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  host.answers['/api/transcribe/finish'] = async () => {
    await held;
    return { text };
  };
  return answer;
}

test('what is said before a host is ready is recognized, also if that was all', async () => {
  let ready = (): void => {};
  const opened = new Promise<void>((resolve) => (ready = resolve));
  host.answers['/api/transcribe/start'] = async () => {
    await opened;
    return { stream_id: 's' };
  };
  const words = await begin();
  assert.match(words.label, /Listening, connecting/);
  microphone.say(2);
  void words.finish();
  await pass(20);
  microphone.say(1);
  ready();
  await pass(20);
  assert.equal(words.draft, 'all of it');
  const sent = [...host.sent('/api/transcribe/chunk'), ...host.sent('/api/transcribe/finish')];
  const heard = sent.map((body) => atob(String(body['pcm_s16le_base64'] ?? '')).length / 2);
  assert.equal(
    heard.reduce((a, b) => a + b, 0),
    32_000,
    'only what was said before Done',
  );
});

test('nothing can be typed that the next words would take away', async () => {
  const words = await begin();
  await pass(2000);
  assert.equal(words.label, 'Live (mac) 0:02');
  microphone.say(1);
  await pass(300);
  assert.equal(words.draft, 'a part');
  words.text('typed');
  words.key('BSpace');
  words.compose('ㅎ');
  assert.deepEqual([words.draft, words.composing], ['a part', '']);
  await words.finish();
  words.text('!');
  words.key('Left');
  words.text('?');
  assert.equal(words.draft, 'all of it?!');
  assert.equal(words.key('Escape'), false, 'it is given up');
});

test('a syllable still being composed is kept when the recording begins', async () => {
  const words = await begin();
  await words.finish();
  words.text(' plus ');
  syllable = '한';
  words.record();
  await pass(20);
  await words.finish();
  assert.match(words.draft, /^all of it plus 한 all of it$/);
});

test('what was typed while a recording ran does not turn up afterwards', async () => {
  const words = await begin();
  syllable = '한';
  await words.finish();
  assert.deepEqual([syllable, words.draft], ['', 'all of it']);
});

test('a microphone that goes away ends the recording and keeps what was said', async () => {
  const track = { onended: null as (() => void) | null, stop() {} };
  microphone.tracks = [track];
  const words = await begin();
  microphone.say(1);
  track.onended!();
  await pass(20);
  assert.deepEqual([words.draft, words.phase], ['all of it', 'idle']);
  assert.match(words.error, /microphone was turned off/);
});

test('left before the sound has begun, it lets the microphone go', async () => {
  let stopped = 0;
  microphone.tracks = [{ stop: () => stopped++ }];
  microphone.state = 'suspended';
  // Some browsers never answer this without a touch.
  microphone.resume = () => new Promise(() => {});
  await begin();
  dictations.end();
  await pass(20);
  assert.equal(stopped, 1);
});

test('a recording without a host says why, and goes on as a field to type into', async () => {
  delete host.answers['/api/transcribe/start'];
  const words = await begin();
  assert.equal(words.phase, 'idle');
  assert.match(words.error, /mac/);
  words.text('typed');
  assert.equal(dictations.end(), 'typed');
});

test('a syllable being composed is sent with the words, and the next words begin anew', async () => {
  const words = await begin();
  await words.finish();
  words.text(' and ');
  syllable = '글';
  assert.equal(dictations.end(), 'all of it and 글');
  assert.equal(dictations.of('one'), null);
  assert.equal((await begin()).draft, '');
});

test('words wait at their terminal, and the microphone stays off, while another is in front', async () => {
  const words = await begin();
  await words.finish();
  dictations.front('two');
  assert.equal(dictations.of('two'), null);
  dictations.front('one');
  assert.equal(dictations.of('one'), null, 'it does not begin by itself');
  assert.equal(microphone.uses, 1);
  assert.equal((await begin()).draft, 'all of it');
  assert.equal(microphone.uses, 2);
});

test('what was still being recognized when somebody left waits as well', async () => {
  const words = await begin();
  const answer = late('late words');
  void words.finish();
  dictations.front('two');
  answer();
  await pass(20);
  assert.equal((await begin()).draft, 'late words');
});

test('what is recognized late joins what is being dictated by then', async () => {
  const words = await begin();
  const answer = late('late words');
  void words.finish();
  await pass(20);
  dictations.front('two');
  await begin();
  answer();
  await pass(20);
  assert.equal(words.draft, 'late words');
  host.answers['/api/transcribe/finish'] = () => ({ text: 'second' });
  await words.finish();
  assert.equal(words.draft, 'late words second');
});

test('what was sent or given up is not brought back by words that come late', async () => {
  const words = await begin();
  const answer = late('late words');
  void words.finish();
  await pass(20);
  dictations.end();
  answer();
  await pass(20);
  assert.equal(words.draft, '');
  assert.equal((await begin()).draft, '');
});
