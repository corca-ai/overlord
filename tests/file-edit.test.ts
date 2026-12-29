// The open file: which view of it is shown, and that nothing typed into it is lost.
import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';
import { hide, localStore } from './page/plain';
import { pass, useClock } from './page/clock';
import type { SaveResult, Shown, View } from '../web/src/files';

const { FileEdit } = await import('../web/src/file-edit.svelte.ts');
const { draftOf, dropDraft } = await import('../web/src/drafts');

useClock();
const PATHS = ['/repo/a.txt', '/repo/b.txt'];
const leaves = (): boolean => window.dispatchEvent(new Event('beforeunload', { cancelable: true }));

function open(path: string, text: string, more: Partial<Shown> = {}): Shown {
  const file = { title: path, detail: '', path, view: 'text' as View, status: 'ready' as const, note: '', src: path };
  return { ...file, blob: null, text, etag: '"1"', line: 0, tab: false, bottom: false, ...more };
}

/** The panel around the file, and the disk behind it. */
class Panel {
  shown = open('/repo/a.txt', 'alpha');
  touch = false;
  preview: boolean | undefined;
  drawn = false;
  saves: unknown[][] = [];
  went: string[] = [];
  answer: () => Promise<SaveResult> = () => Promise.resolve({ ok: true, etag: '"2"' });
  read: () => Promise<{ text: string; etag: string }> = () => Promise.resolve({ text: 'theirs', etag: '"9"' });
  readonly file: InstanceType<typeof FileEdit>;

  constructor(more: Partial<Pick<Panel, 'shown' | 'touch' | 'preview' | 'drawn'>> = {}) {
    Object.assign(this, more);
    this.file = new FileEdit({
      shown: () => this.shown,
      host: () => '',
      touch: this.touch,
      preview: () => this.preview,
      drawn: () => this.drawn,
      save: () => (this.shown.locked === 'no saving' ? undefined : this.save),
      reload: () => () => this.read(),
      reopen: (path) => this.went.push(`again ${path}`),
      close: () => this.went.push('closed'),
    });
    this.file.follow();
  }
  private readonly save = (...sent: unknown[]): Promise<SaveResult> => {
    this.saves.push(sent);
    return this.answer();
  };
  /** Another file, or the same with another text. */
  show(shown: Shown): void {
    this.shown = shown;
    this.file.follow();
  }
}
/** An answer that is held back until it is let go. */
function held<T>(value: T): { wait: () => Promise<T>; release: () => Promise<void> } {
  let go = (): void => {};
  const until = new Promise<void>((resolve) => (go = resolve));
  return {
    wait: async () => {
      await until;
      return value;
    },
    release: async () => {
      go();
      await pass(0);
    },
  };
}

beforeEach(() => {
  for (const path of PATHS) dropDraft('', path);
});

test('which view a file has, and whether it is edited in it', () => {
  type Row = [view: View, touch: boolean, preview: boolean | undefined, looks: string, other: string];
  const rows: Row[] = [
    ['code', false, undefined, 'editing', ''],
    ['code', true, undefined, 'editing', 'Read'],
    ['code', true, true, 'reading', 'Edit'],
    ['code', false, true, 'editing', ''],
    ['markdown', false, true, 'rendered', 'Edit'],
    ['markdown', true, false, 'editing', 'Preview'],
    ['html', false, undefined, 'rendered', 'Edit'],
    ['html', false, false, 'editing', 'Preview'],
    ['image', true, undefined, 'rendered', ''],
  ];
  for (const [view, touch, preview, looks, other] of rows) {
    const { file } = new Panel({ shown: open('/repo/a.txt', 'x', { view }), touch, preview });
    const seen = file.editing ? 'editing' : file.readingCode ? 'reading' : file.showCode ? 'code' : 'rendered';
    assert.deepEqual([seen, file.otherView], [looks, other], `${view}, touch ${touch}, preview ${preview}`);
  }
  const big = new Panel({ shown: open('/repo/a.html', 'x'.repeat(2 ** 21 + 1), { view: 'html', path: '/a.html' }) });
  assert.deepEqual([big.file.editable, big.file.otherView], [false, ''], 'too much to show its source');
});

test('a file that may not be saved is shown and not edited', () => {
  for (const locked of ['mixed line endings', 'no saving']) {
    const { file } = new Panel({ shown: open('/repo/a.txt', 'alpha', { locked }), touch: true });
    file.edited('typed');
    assert.deepEqual([file.showCode, file.editing, file.draft, file.dirty], [true, false, 'alpha', false]);
  }
});

test('an extension that turns up draws the file, unless a view was chosen or something typed', () => {
  const fresh = new Panel();
  fresh.drawn = true;
  fresh.file.preferDrawn();
  assert.equal(fresh.file.previewing, true);
  const typed = new Panel();
  typed.file.edited('x');
  typed.drawn = true;
  typed.file.preferDrawn();
  assert.equal(typed.file.previewing, false);
  const chosen = new Panel({ drawn: true });
  chosen.file.toggleView();
  chosen.file.toggleView();
  chosen.file.preferDrawn();
  assert.equal(chosen.file.previewing, false);
});

test('what was typed into a file is there again after another file took its place', async () => {
  const panel = new Panel(),
    { file } = panel;
  assert.equal(leaves(), true, 'nothing to lose yet');
  file.edited('my alpha');
  assert.equal(leaves(), false, 'the browser asks before the page is left');
  panel.show(open('/repo/b.txt', 'beta'));
  assert.deepEqual([file.draft, file.dirty], ['beta', false]);
  panel.show(open('/repo/a.txt', 'alpha', { etag: '"5"' }));
  assert.deepEqual([file.draft, file.dirty, file.note], ['my alpha', true, 'Unsaved changes restored']);
  await file.save();
  assert.deepEqual(panel.saves, [['/repo/a.txt', 'my alpha', '"1"', false]], 'against what it was typed into');
  assert.deepEqual([file.dirty, file.note, leaves()], [false, 'Saved', true]);
  await pass(1500);
  assert.equal(file.note, '');
});

test('what was discarded stays gone', () => {
  const panel = new Panel(),
    { file } = panel;
  file.edited('my alpha');
  file.leave(() => panel.went.push('elsewhere'));
  assert.deepEqual([file.confirm, panel.went], ['close', []]);
  file.confirm = '';
  file.requestClose();
  assert.deepEqual([file.confirm, panel.went], ['close', []]);
  file.requestClose();
  assert.deepEqual([panel.went, leaves()], [['closed'], true]);
  assert.equal(draftOf('', '/repo/a.txt'), undefined);
});

test('what was typed survives the end of the page', () => {
  new Panel().file.edited('my alpha');
  hide(true);
  hide(false);
  const kept = Object.keys(localStore).find((name) => name.includes('/repo/a.txt'))!;
  const copy = localStore.getItem(kept)!;
  // Another page begins with what the device kept, and nothing else.
  dropDraft('', '/repo/a.txt');
  assert.equal(localStore.getItem(kept), null, 'what was dropped is gone from the device too');
  localStore.setItem(kept, copy);
  assert.equal(new Panel().file.draft, 'my alpha');
  dropDraft('', '/repo/a.txt');
  localStore.setItem(kept, copy.replace(/"at":\d+/, '"at":1'));
  assert.equal(new Panel().file.draft, 'alpha', 'too old');
});

test('reading the file again asks before it costs what was typed', async () => {
  const { file } = new Panel();
  file.edited('my alpha');
  await file.reload();
  assert.deepEqual([file.confirm, file.draft], ['reload', 'my alpha']);
  file.confirmed();
  await pass(0);
  assert.deepEqual([file.draft, file.dirty, file.confirm], ['theirs', false, '']);
});

test('a picture is opened anew instead of read', async () => {
  const panel = new Panel({ shown: open('/repo/a.png', '', { view: 'image' }) });
  await panel.file.reload();
  assert.deepEqual(panel.went, ['again /repo/a.png']);
});

test('a file somebody else changed is overwritten only when told to', async () => {
  const panel = new Panel(),
    { file } = panel;
  panel.answer = () => Promise.resolve({ ok: false, conflict: true, etag: '"7"' });
  file.edited('mine');
  await file.save();
  assert.deepEqual([file.conflict, file.dirty], [true, true]);
  panel.answer = () => Promise.resolve({ ok: true, etag: '"8"' });
  await file.save(true);
  assert.deepEqual([file.conflict, file.dirty, panel.saves.at(-1)![3]], [false, false, true]);
});

test('a save that failed says why and keeps the text', async () => {
  const panel = new Panel();
  panel.answer = () => Promise.reject(new Error('disk full'));
  panel.file.edited('mine');
  await panel.file.save();
  assert.deepEqual([panel.file.note, panel.file.dirty, panel.file.saving], ['disk full', true, false]);
});

test('what is undone while a save is on its way counts as a change', async () => {
  const panel = new Panel(),
    { file } = panel;
  const saved = held<SaveResult>({ ok: true, etag: '"2"' });
  panel.answer = saved.wait;
  file.edited('my alpha');
  void file.save();
  file.edited('alpha');
  await saved.release();
  assert.deepEqual([file.draft, file.dirty], ['alpha', true]);
  assert.equal(draftOf('', '/repo/a.txt')?.etag, '"2"');
});

test('what was typed while the file was read again, and undone, does not hide what the disk has now', async () => {
  const panel = new Panel(),
    { file } = panel;
  let editor = 'alpha';
  file.editor = { getValue: () => editor, setValue: (text) => (editor = text) };
  const read = held({ text: 'theirs', etag: '"9"' });
  panel.read = read.wait;
  void file.reload();
  file.edited((editor = 'xalpha'));
  // What the panel shows is read from the disk by now.
  panel.show(open('/repo/a.txt', 'theirs', { etag: '"9"', src: '/repo/a.txt' }));
  await read.release();
  assert.deepEqual([file.draft, file.note], ['xalpha', 'Edited meanwhile, not reloaded']);
  file.edited((editor = 'alpha'));
  file.follow();
  assert.deepEqual([file.draft, editor, file.dirty], ['theirs', 'theirs', false]);
});

test('a refresh that hangs does not hold up saving the next file, nor speak there', async () => {
  const panel = new Panel(),
    { file } = panel;
  const read = held({ text: 'theirs', etag: '"9"' });
  panel.read = read.wait;
  void file.reload();
  panel.show(open('/repo/b.txt', 'beta'));
  file.edited('my beta');
  assert.equal(file.saving, false);
  const saved = held<SaveResult>({ ok: true, etag: '"2"' });
  panel.answer = saved.wait;
  void file.save();
  await read.release();
  assert.deepEqual([file.saving, file.draft, file.note], [true, 'my beta', '']);
  await saved.release();
  assert.deepEqual([file.saving, file.dirty, file.note], [false, false, 'Saved']);
});
