import assert from 'node:assert/strict';
import { afterEach, beforeEach, mock, test } from 'node:test';
import type { GhosttyCell } from 'ghostty-web';
import { TerminalCopy, copyLabel } from '../web/src/terminal-copy';
import type { CopyNote, Mark } from '../web/src/terminal-copy';

let clipboard = '',
  refuse = false,
  writes = 0,
  now = 0,
  notes: (CopyNote | null)[] = [],
  marks: readonly Mark[] = [],
  screen = '';
const originals = new Map(
  ['navigator', 'ClipboardItem'].map((key) => [key, Object.getOwnPropertyDescriptor(globalThis, key)]),
);
const settle = async (): Promise<void> => {
  for (let i = 0; i < 30; i++) await Promise.resolve();
};
async function wait(ms: number): Promise<void> {
  now += ms;
  mock.timers.tick(ms);
  await settle();
}
function create(wraps?: () => Promise<Map<number, number> | null>): TerminalCopy {
  const cells = (): GhosttyCell[] =>
    Array.from(screen, (c) => ({ codepoint: c.codePointAt(0), width: 1 }) as unknown as GhosttyCell);
  return new TerminalCopy({
    screen: () => ({
      cellAt: (x, y) => ({ x, y }),
      grid: () => ({ cells: cells(), graphemes: new Map(), cols: 10 }),
      cellSize: () => ({ width: 1, height: 1 }),
    }),
    ...(wraps && { wraps }),
    mark: (next) => {
      marks = next;
    },
    note: (note) => {
      notes.push(note);
    },
  });
}

beforeEach(() => {
  clipboard = 'before';
  refuse = false;
  writes = 0;
  now = 100_000;
  notes = [];
  marks = [];
  screen = 'hello worl' + 'd'.padEnd(10);
  mock.timers.enable({ apis: ['setTimeout'] });
  mock.method(performance, 'now', () => now);
  class Item {
    readonly data: Record<string, Promise<Blob>>;
    constructor(data: Record<string, Promise<Blob>>) {
      this.data = data;
    }
  }
  const put = (text: string): void => {
    if (refuse) throw new Error('NotAllowedError');
    clipboard = text;
    writes++;
  };
  const value = {
    clipboard: {
      writeText: async (text: string) => put(text),
      write: async ([item]: Item[]) => {
        if (refuse) throw new Error('NotAllowedError');
        put(await (await item!.data['text/plain']!).text());
      },
    },
  };
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value });
  Object.defineProperty(globalThis, 'ClipboardItem', { configurable: true, value: Item });
});
afterEach(() => {
  mock.timers.reset();
  mock.restoreAll();
  for (const [key, original] of originals)
    if (original) Object.defineProperty(globalThis, key, original);
    else Reflect.deleteProperty(globalThis, key);
});
const until = async (done: () => boolean): Promise<void> => {
  for (let i = 0; i < 200 && !done(); i++) await new Promise((resolve) => setImmediate(resolve));
  assert(done());
};

test('what a program copies after a drag reaches the clipboard, once', async () => {
  const copier = create();
  copier.released();
  await wait(200);
  assert.equal(clipboard, 'before');
  copier.receive('from the host');
  copier.receive('from the host');
  await until(() => notes.length > 0);
  assert.equal(clipboard, 'from the host');
  assert.equal(writes, 1);
  assert.deepEqual(notes, [{ text: 'from the host', refused: false }]);
});

test('a drag that copies nothing leaves the clipboard and says nothing', async () => {
  const copier = create();
  copier.released();
  await wait(3001);
  copier.receive('too late');
  await settle();
  assert.equal(clipboard, 'before');
  assert.deepEqual(notes, []);
});

test('a copy nobody asked for is ignored; one after a key is taken', async () => {
  const copier = create();
  copier.receive('uninvited');
  await settle();
  assert.equal(clipboard, 'before');
  copier.typed();
  copier.receive('/copy');
  await settle();
  assert.equal(clipboard, '/copy');
  await wait(3001);
  copier.receive('later');
  await settle();
  assert.equal(clipboard, '/copy');
});

test('a copy the browser refuses is offered, and a press accepts it', async () => {
  const copier = create();
  refuse = true;
  copier.released();
  await settle();
  copier.receive('text');
  await settle();
  assert.deepEqual(notes.at(-1), { text: 'text', refused: true });
  refuse = false;
  copier.accept();
  await settle();
  assert.equal(clipboard, 'text');
  assert.deepEqual(notes.at(-1), { text: 'text', refused: false });
  await wait(1500);
  assert.equal(notes.at(-1), null);
});

test('a selection is copied when it ends and stays marked while its text does', async () => {
  const copier = create();
  copier.begin(6, 0);
  copier.extend(0, 1);
  assert.equal(marks.length, 2);
  assert.equal(clipboard, 'before', 'not before the button is released');
  copier.finish();
  await settle();
  assert.equal(clipboard, 'world');
  screen = 'HELLO worl' + 'd'.padEnd(10);
  copier.refresh();
  assert.equal(marks.length, 2, 'a change elsewhere');
  screen = 'HELLO WORL' + 'D'.padEnd(10);
  copier.refresh();
  assert.equal(marks.length, 0);
});

test('rows are joined as the host says, and by their look if it does not say in time', async () => {
  screen = 'git commit' + '-m "it is'.padEnd(10) + 'late"'.padEnd(10);
  const copyAll = (copier: TerminalCopy): void => {
    copier.begin(0, 0);
    copier.extend(9, 2);
    copier.finish();
  };
  copyAll(
    create(
      async () =>
        new Map([
          [0, 0],
          [1, 1],
        ]),
    ),
  );
  await until(() => writes === 1);
  assert.equal(clipboard, 'git commit-m "it is late"');
  // The host does not know of a line that a program broke by itself.
  copyAll(create(async () => new Map([[1, 1]])));
  await until(() => writes === 2);
  assert.equal(clipboard, 'git commit-m "it is late"');
  for (const wraps of [async () => null, async () => Promise.reject(new Error('offline'))]) {
    const before = writes;
    copyAll(create(wraps));
    await until(() => writes > before);
    assert.equal(clipboard, 'git commit-m "it is\nlate"');
  }
  clipboard = '';
  const slow = create(() => new Promise(() => {}));
  copyAll(slow);
  await wait(801);
  await until(() => clipboard !== '');
  assert.equal(clipboard, 'git commit-m "it is\nlate"');
});

test('a copy that is late does not replace a newer one', async () => {
  let answer: (wraps: Map<number, number>) => void = () => {};
  const copier = create(() => new Promise((resolve) => (answer = resolve)));
  copier.begin(6, 0);
  copier.extend(0, 1);
  copier.finish();
  copier.begin(0, 0);
  copier.extend(4, 0);
  copier.finish();
  await settle();
  answer(new Map());
  for (let i = 0; i < 20; i++) await new Promise((resolve) => setImmediate(resolve));
  assert.equal(clipboard, 'hello');
});

test('typing drops the selection; an empty one copies nothing', async () => {
  const copier = create();
  copier.begin(0, 0);
  copier.extend(4, 0);
  copier.finish();
  await settle();
  copier.typed();
  assert.equal(marks.length, 0);
  copier.begin(5, 1);
  copier.extend(9, 1);
  copier.finish();
  await settle();
  assert.equal(clipboard, 'hello');
  assert.equal(marks.length, 0);
});

test('labels count what was copied', () => {
  assert.equal(copyLabel('a'), '1 character');
  assert.equal(copyLabel('한글\n'), '3 characters');
  assert.equal(copyLabel('a\nb\n'), '2 lines');
});
