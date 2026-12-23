import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { after, before, test } from 'node:test';
import { FieldTyping } from '../web/src/field-typing';

class FakeKey extends Event {
  readonly key: string;
  readonly ctrlKey: boolean;
  constructor(type: string, init: { key: string; ctrlKey: boolean; bubbles: boolean; cancelable: boolean }) {
    super(type, init);
    this.key = init.key;
    this.ctrlKey = init.ctrlKey;
  }
}
const original = Object.getOwnPropertyDescriptor(globalThis, 'KeyboardEvent');
before(() => {
  Object.defineProperty(globalThis, 'KeyboardEvent', { configurable: true, value: FakeKey });
});
after(() => {
  if (original) Object.defineProperty(globalThis, 'KeyboardEvent', original);
  else Reflect.deleteProperty(globalThis, 'KeyboardEvent');
});

class FakeField extends EventTarget {
  readonly tagName: string;
  readonly form: { requestSubmit: () => void } | null = null;
  value: string;
  selectionStart: number;
  selectionEnd: number;
  readonly log: string[] = [];
  readonly ownerDocument: { activeElement: unknown } = { activeElement: this };
  constructor(value = '', tagName = 'INPUT') {
    super();
    this.value = value;
    this.tagName = tagName;
    this.selectionStart = this.selectionEnd = value.length;
    this.addEventListener('input', () => this.log.push(`input ${this.value}`));
    this.addEventListener('change', () => this.log.push(`change ${this.value}`));
  }
  setSelectionRange(start: number, end: number): void {
    this.selectionStart = start;
    this.selectionEnd = end;
  }
  blur(): void {
    this.log.push('blur');
  }
}
const open = (value?: string, tagName?: string): [FakeField, FieldTyping] => {
  const node = new FakeField(value, tagName);
  return [node, new FieldTyping(node as unknown as HTMLInputElement)];
};

test('text goes in at the caret, over what is selected, and the field reports each edit', () => {
  const [node, field] = open('main.rs');
  node.setSelectionRange(0, 4);
  field.text('lib');
  assert.equal(node.value, 'lib.rs');
  assert.equal(node.selectionStart, 3);
  field.text('2');
  assert.deepEqual(node.log, ['input lib.rs', 'input lib2.rs']);
});

test('a Hangul syllable shows in the field while it is composed, and is replaced when done', () => {
  const [node, field] = open('ab');
  node.setSelectionRange(1, 1);
  for (const step of ['ㅎ', '하', '한']) field.compose(step);
  assert.equal(node.value, 'a한b');
  // The keyboard commits a syllable and starts the next in one step.
  field.text('한');
  field.compose('ㄱ');
  field.compose('그');
  assert.equal(node.value, 'a한그b');
  // A flush clears the composed text and then sends it.
  field.compose('');
  field.text('글');
  assert.equal(node.value, 'a한글b');
  assert.equal(node.selectionStart, 3);
});

test('keys edit whole characters, words and lines', () => {
  const [node, field] = open('src/main.rs 한글👍🏽');
  field.key('BSpace');
  assert.equal(node.value, 'src/main.rs 한글');
  field.key('Left');
  field.key('BSpace');
  assert.equal(node.value, 'src/main.rs 글');
  field.key('End');
  field.text('\x1b\x7f');
  assert.equal(node.value, 'src/main.rs ', 'Alt with Backspace deletes a word');
  field.key('C-w');
  assert.equal(node.value, '');
  field.text('one two');
  field.key('C-a');
  assert.equal(node.selectionStart, 0);
  field.key('DC');
  assert.equal(node.value, 'ne two');
  field.key('C-e');
  field.key('C-u');
  assert.equal(node.value, '');
  field.text('\x1bf');
  assert.equal(node.value, '', 'other Alt keys type nothing');
});

test('a key the field handles itself does nothing more', () => {
  const [node, field] = open('query');
  const keys: string[] = [];
  node.addEventListener('keydown', (e) => {
    keys.push((e as unknown as FakeKey).key);
    e.preventDefault();
  });
  for (const key of ['Down', 'Up', 'Enter', 'Escape', 'BSpace']) field.key(key);
  assert.deepEqual(keys, ['ArrowDown', 'ArrowUp', 'Enter', 'Escape', 'Backspace']);
  assert.equal(node.value, 'query');
  assert.deepEqual(node.log, []);
});

test('Enter ends a one-line field and breaks a line in a longer one', () => {
  const [node, field] = open('a');
  field.text('b');
  field.key('Enter');
  field.leave();
  assert.deepEqual(node.log, ['input ab', 'change ab', 'blur'], 'the change is reported once');
  const [area, typing] = open('a', 'TEXTAREA');
  typing.key('Enter');
  typing.text('b\nc');
  assert.equal(area.value, 'a\nb\nc');
  typing.leave();
  assert.equal(area.log.at(-1), 'change a\nb\nc');
  const [line, single] = open('');
  single.text('two\nlines');
  assert.equal(line.value, 'two lines');
});

test('what is still being composed when the field is left goes in without moving its caret', () => {
  const [node, field] = open('ab');
  node.setSelectionRange(1, 1);
  field.compose('하');
  node.ownerDocument.activeElement = null;
  node.setSelectionRange = () => assert.fail('Safari would focus the field again');
  field.compose('');
  field.text('하');
  field.leave();
  assert.equal(node.value, 'a하b');
  assert.equal(node.log.at(-1), 'change a하b');
});

test('a field left as it was reports no change', () => {
  const [node, field] = open('same');
  field.key('Home');
  field.compose('');
  field.leave();
  assert.deepEqual(node.log, []);
});

test('only fields that take the keyboard themselves opt out of it', () => {
  const root = new URL('../web/src/', import.meta.url);
  const optOut = readdirSync(root)
    .filter((name) => name.endsWith('.svelte'))
    .filter((name) => /<(?:input|textarea)\b[^<]*inputmode=/i.test(readFileSync(new URL(name, root), 'utf8')));
  assert.deepEqual(optOut.sort(), ['Detail.svelte', 'DetailOverlays.svelte', 'VoiceComposer.svelte']);
});
