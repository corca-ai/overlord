import assert from 'node:assert/strict';
import { mock, test } from 'node:test';
import { terminalInput, controlText, type TerminalCommand } from '../web/src/terminal-input';
class Input extends EventTarget {
  value = '';
  selectionStart = 0;
  selectionEnd = 0;
  setSelectionRange(start: number, end: number): void {
    this.selectionStart = start;
    this.selectionEnd = end;
  }
}
const pause = (): Promise<void> => new Promise((r) => setTimeout(r, 10));
function fixture(
  send?: (command: TerminalCommand) => Promise<boolean>,
  control: () => boolean = () => false,
  releaseControl: () => void = () => {},
) {
  const node = new Input(),
    commands: TerminalCommand[] = [],
    previews: string[] = [],
    echoes: string[] = [],
    images: Blob[] = [];
  let enabled = true;
  const controller = terminalInput(node as unknown as HTMLTextAreaElement, {
    enabled: () => enabled,
    control,
    releaseControl,
    send:
      send ??
      (async (c) => {
        commands.push(c);
        return true;
      }),
    focus: () => {},
    image: (image) => images.push(image),
    composition: (t, sent) => {
      previews.push(t);
      if (sent) echoes.push(sent);
    },
  });
  function event(type: string, props: Record<string, unknown> = {}): Event {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, props);
    node.dispatchEvent(e);
    return e;
  }
  function input(value: string, isComposing = false): void {
    node.value = '\u200b' + value;
    event('input', { isComposing });
  }
  return {
    node,
    controller,
    event,
    input,
    commands,
    previews,
    echoes,
    images,
    offline: () => {
      enabled = false;
    },
  };
}
test('Korean composition sends only completed syllables, independent of final input event order', async () => {
  for (const finalFirst of [false, true]) {
    const f = fixture();
    try {
      for (const [prior, parts] of [
        ['', ['ㅎ', '하', '한']],
        ['한', ['한ㄱ', '한그', '한글']],
      ] as const) {
        f.event('compositionstart');
        for (const value of parts) f.input(value, true);
        assert.equal(f.commands.length, prior ? 1 : 0, 'intermediate jamo never reach PTY');
        const enter = f.event('keydown', { key: 'Enter', isComposing: true });
        assert.equal(enter.defaultPrevented, false);
        if (finalFirst) f.input(parts[2], true);
        f.event('compositionend', { data: parts[2] });
        if (!finalFirst) f.input(parts[2]);
        await pause();
        f.input(parts[2]);
        await pause(); // delayed duplicate final input
      }
      f.event('keydown', { key: 'Enter', isComposing: false });
      await pause();
      assert.deepEqual(f.commands, [
        { text: '한', submit: false, raw: true },
        { text: '글', submit: false, raw: true },
        { key: 'Enter' },
      ]);
    } finally {
      f.controller.destroy();
    }
  }
});
test('native replacement/deletion and sentinel backspace edit the terminal without replaying words', async () => {
  const f = fixture();
  try {
    f.input('한');
    await pause();
    f.input('하');
    await pause();
    f.input('');
    await pause();
    const deletion = f.event('beforeinput', { inputType: 'deleteContentBackward', isComposing: false });
    assert.ok(deletion.defaultPrevented);
    await pause();
    assert.deepEqual(f.commands, [
      { text: '한', submit: false, raw: true },
      { key: 'BSpace' },
      { text: '하', submit: false, raw: true },
      { key: 'BSpace' },
      { key: 'BSpace' },
    ]);
  } finally {
    f.controller.destroy();
  }
});
test('composition cancellation emits nothing; Enter, arrows, control shortcuts and multiline paste preserve order', async () => {
  const f = fixture();
  try {
    f.event('compositionstart');
    f.input('ㅎ', true);
    f.input('', true);
    f.event('compositionend');
    await pause();
    assert.deepEqual(f.commands, []);
    f.input('a');
    f.event('keydown', { key: 'ArrowLeft' });
    f.event('keydown', { key: 'c', ctrlKey: true });
    f.event('paste', { clipboardData: { getData: () => '한글\nsecond line' } });
    f.event('beforeinput', { inputType: 'insertLineBreak', isComposing: false });
    await pause();
    assert.deepEqual(f.commands, [
      { text: 'a', submit: false, raw: true },
      { key: 'Left' },
      { key: 'C-c' },
      { text: '한글\nsecond line', submit: false },
      { key: 'Enter' },
    ]);
  } finally {
    f.controller.destroy();
  }
});
test('slow requests are serialized, text coalesces, and a failed request discards later queued keys', async () => {
  let release: ((success: boolean) => void) | undefined;
  const commands: TerminalCommand[] = [];
  const f = fixture(async (c) => {
    commands.push(c);
    return await new Promise<boolean>((r) => {
      release = r;
    });
  });
  try {
    f.input('a');
    f.input('ab');
    f.input('abc');
    f.event('keydown', { key: 'Enter' });
    assert.deepEqual(commands, [{ text: 'a', submit: false, raw: true }]);
    release!(true);
    await pause();
    assert.deepEqual(commands[1], { text: 'bc', submit: false, raw: true });
    release!(false);
    await pause();
    assert.equal(commands.length, 2, 'Enter must not submit partial text after failure');
    f.event('keydown', { key: 'Enter' });
    await pause();
    assert.equal(commands.length, 2);
    // The editor is still focused, so no focus event will come: a tap re-arms it,
    // starting from an empty context instead of replaying what was discarded.
    f.event('click');
    assert.equal(f.node.value, '\u200b');
    f.input('d');
    assert.deepEqual(commands.at(-1), { text: 'd', submit: false, raw: true });
    release!(true);
    await pause();
    f.event('keydown', { key: 'Enter' });
    await pause();
    assert.deepEqual(commands.at(-1), { key: 'Enter' });
    release!(true);
  } finally {
    f.controller.destroy();
  }
});
test('what was just typed still goes to a terminal that is left, but nothing goes to one that is lost', async () => {
  for (const close of ['destroy', 'cancel', 'offline'] as const) {
    const releases: ((success: boolean) => void)[] = [];
    const f = fixture(async (command) => {
      f.commands.push(command);
      return await new Promise<boolean>((r) => {
        releases.push(r);
      });
    });
    f.input('y');
    f.input('yes');
    f.event('keydown', { key: 'Enter' });
    if (close === 'offline') f.offline();
    else f.controller[close]();
    for (let i = 0; i < 3; i++) {
      releases.shift()?.(true);
      await pause();
    }
    const left = f.commands.map((c) => ('key' in c ? c.key : c.text));
    assert.deepEqual(left, close === 'offline' ? ['y'] : ['y', 'es', 'Enter'], close);
    f.controller.destroy();
  }
});

test('what cannot be sent within a moment of leaving is dropped, and new input is not', async () => {
  for (const fate of ['late', 'refused'] as const) {
    mock.timers.enable({ apis: ['Date'], now: 1000 });
    let release: ((success: boolean) => void) | undefined;
    const f = fixture(async (command) => {
      f.commands.push(command);
      return await new Promise<boolean>((r) => {
        release = r;
      });
    });
    f.input('y');
    f.event('keydown', { key: 'Enter' });
    f.controller.cancel();
    const next = f.controller.key('Up');
    if (fate === 'late') mock.timers.tick(2001);
    release!(fate === 'late');
    await pause();
    assert.deepEqual(f.commands.slice(1), [{ key: 'Up' }], fate);
    release!(true);
    assert.equal(await next, true);
    f.controller.destroy();
    mock.timers.reset();
  }
});

test('Ctrl applies once to mobile or hardware input; IME and paste stay literal', async () => {
  let ctrl = true;
  const f = fixture(
    undefined,
    () => ctrl,
    () => {
      ctrl = false;
    },
  );
  try {
    f.input('c');
    await pause();
    assert.equal(ctrl, false);
    f.input('cd');
    await pause();
    assert.deepEqual(f.commands, [
      { text: '\x03', submit: false, raw: true },
      { text: 'd', submit: false, raw: true },
    ]);
    ctrl = false;
    f.input('cdhello');
    await pause();
    assert.deepEqual(f.commands.at(-1), { text: 'hello', submit: false, raw: true });
    ctrl = true;
    f.event('paste', { clipboardData: { getData: () => 'literal paste' } });
    await pause();
    assert.deepEqual(f.commands.at(-1), { text: 'literal paste', submit: false });
    assert.equal(ctrl, false, 'paste consumes Ctrl without altering the pasted text');
    ctrl = true;
    f.event('keydown', { key: 'c' });
    await pause();
    assert.deepEqual(f.commands.at(-1), { key: 'C-c' });
    assert.equal(ctrl, false);
    // Physical key codes make Ctrl+A work even when macOS/iOS is in Korean IME mode.
    f.event('keydown', { key: 'ㅁ', code: 'KeyA', ctrlKey: true });
    await pause();
    assert.deepEqual(f.commands.at(-1), { key: 'C-a' });
    f.event('keydown', { key: 'Process', code: 'KeyA', keyCode: 229, ctrlKey: true });
    await pause();
    assert.deepEqual(f.commands.at(-1), { key: 'C-a' });
    ctrl = true;
    f.event('keydown', { key: 'ㅁ', code: 'KeyA' });
    await pause();
    assert.deepEqual(f.commands.at(-1), { key: 'C-a' });
    assert.equal(ctrl, false);
    ctrl = true;
    f.event('keydown', { key: 'Enter' });
    await pause();
    assert.equal(ctrl, false, 'special keys also consume Ctrl');
    assert.equal(controlText('한글ß🎉'), '한글ß🎉');
    assert.equal(controlText('Cz@[\\]^_? 한글'), '\x03\x1a\x00\x1b\x1c\x1d\x1e\x1f\x7f\x00한글');
  } finally {
    f.controller.destroy();
  }
});

test('Ctrl consumes one committed grapheme rather than an entire batched input or intermediate IME event', async () => {
  let ctrl = true;
  const f = fixture(
    undefined,
    () => ctrl,
    () => {
      ctrl = false;
    },
  );
  try {
    f.event('compositionstart');
    f.input('ㅎ', true);
    assert.equal(ctrl, true);
    f.input('한', true);
    f.event('compositionend');
    await pause();
    assert.equal(ctrl, false);
    assert.deepEqual(f.commands, [{ text: '한', submit: false, raw: true }]);
    ctrl = true;
    f.input('한cd');
    await pause();
    assert.equal(ctrl, false);
    assert.deepEqual(f.commands.at(-1), { text: '\x03d', submit: false, raw: true });
    ctrl = true;
    f.event('keydown', { key: 'Backspace' });
    await pause();
    assert.equal(ctrl, false);
  } finally {
    f.controller.destroy();
  }
});

test('Korean backspace retains native IME context: 가나 → 가 → 가다, including repeated edits', async () => {
  const f = fixture();
  const terminalText = (): string => {
    const value: string[] = [];
    for (const c of f.commands) {
      if ('text' in c) value.push(...Array.from(c.text));
      else if (c.key === 'BSpace') value.pop();
    }
    return value.join('');
  };
  try {
    f.input('가나');
    await pause();
    for (const syllable of ['다', '라']) {
      const bs = f.event('keydown', { key: 'Backspace', keyCode: 8, isComposing: false });
      assert.equal(bs.defaultPrevented, false, 'let the native editor delete its own committed syllable');
      assert.ok(f.node.value.endsWith(terminalText()), 'keydown must not erase the IME surrounding text');
      f.event('beforeinput', { inputType: 'deleteContentBackward', isComposing: false });
      f.input('가');
      await pause();
      assert.equal(terminalText(), '가');
      f.event('compositionstart');
      f.input('가' + (syllable === '다' ? 'ㄷ' : 'ㄹ'), true);
      f.input('가' + syllable, true);
      f.event('compositionend', { data: syllable });
      f.input('가' + syllable);
      await pause();
      assert.equal(terminalText(), '가' + syllable, 'remaining syllable must survive composing the replacement');
    }
  } finally {
    f.controller.destroy();
  }
});

test('Shift changes from software/hardware keyboards survive until release, without becoming terminal input', async () => {
  const f = fixture();
  try {
    f.event('keydown', { key: 'Shift', shiftKey: true });
    assert.equal(f.controller.shifted(), true);
    assert.deepEqual(f.commands, []);
    f.event('keydown', { key: 'Tab', shiftKey: true });
    await pause();
    assert.deepEqual(f.commands, [{ key: 'BTab' }]);
    f.event('keyup', { key: 'Shift', shiftKey: false });
    assert.equal(f.controller.shifted(), false);
    f.event('keydown', { key: 'Tab', shiftKey: false });
    await pause();
    assert.deepEqual(f.commands.at(-1), { key: 'Tab' });
    f.event('keydown', { key: 'Shift', shiftKey: true });
    f.event('blur');
    assert.equal(f.controller.shifted(), false);
    f.event('keydown', { key: 'Shift', shiftKey: true });
    f.controller.cancel();
    assert.equal(f.controller.shifted(), false);
  } finally {
    f.controller.destroy();
  }
});

test('Shift+arrows preserve the modifier instead of sending ordinary arrows', async () => {
  const f = fixture();
  try {
    for (const key of ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight']) f.event('keydown', { key, shiftKey: true });
    await pause();
    assert.deepEqual(f.commands, [{ key: 'S-Up' }, { key: 'S-Down' }, { key: 'S-Left' }, { key: 'S-Right' }]);
  } finally {
    f.controller.destroy();
  }
});

test('held controls receive key acknowledgement only after queued input is sent; cancellation releases waiting controls', async () => {
  const pending: ((ok: boolean) => void)[] = [];
  const f = fixture(
    async () =>
      await new Promise<boolean>((done) => {
        pending.push(done);
      }),
  );
  try {
    f.input('a');
    const arrow = f.controller.key('Up');
    let complete = false;
    void arrow.then(() => {
      complete = true;
    });
    await pause();
    assert.equal(complete, false);
    pending.shift()!(true);
    await pause();
    assert.equal(complete, false, 'key waits behind previous text');
    pending.shift()!(true);
    assert.equal(await arrow, true);
    f.input('b');
    const canceled = f.controller.key('Down');
    f.controller.cancel();
    assert.equal(await canceled, false);
    pending.shift()!(true);
    await pause();
  } finally {
    f.controller.destroy();
  }
});

test('Chromium ends a syllable and starts the next in one task: each finished syllable is sent at once and reported for echo', async () => {
  const f = fixture();
  try {
    // 한 → 글 → space with no task boundary between compositionend and compositionstart.
    f.event('compositionstart');
    f.input('ㅎ', true);
    f.input('하', true);
    f.input('한', true);
    f.event('compositionend', { data: '한' });
    f.event('compositionstart');
    assert.deepEqual(
      f.commands,
      [{ text: '한', submit: false, raw: true }],
      'the finished syllable does not wait for the rest of the word',
    );
    assert.deepEqual(f.echoes, ['한']);
    f.input('한ㄱ', true);
    f.input('한그', true);
    f.input('한글', true);
    assert.equal(f.previews.at(-1), '글', 'only the syllable still being composed is previewed');
    assert.equal(f.commands.length, 1, 'jamo of the new syllable stay local');
    f.event('compositionend', { data: '글' });
    f.input('한글 ');
    await pause();
    assert.deepEqual(f.commands.map((c) => ('text' in c ? c.text : c.key)).join(''), '한글 ');
    assert.deepEqual(f.echoes.join(''), '한글 ');
    assert.equal(f.previews.at(-1), '');
    // Ordinary typing may never echo (a password prompt): it is not reported.
    f.input('한글 abc');
    await pause();
    assert.deepEqual(f.echoes.join(''), '한글 ');
    assert.deepEqual(f.commands.at(-1), { text: 'abc', submit: false, raw: true });
    // A composition that is deleted before it ends sends and reports nothing.
    const sent = f.commands.length;
    f.event('compositionstart');
    f.input('한글 abcㅎ', true);
    f.input('한글 abc', true);
    f.event('compositionend');
    await pause();
    assert.equal(f.commands.length, sent);
    assert.deepEqual(f.echoes.join(''), '한글 ');
  } finally {
    f.controller.destroy();
  }
});

test('transient send failures buffer input in order, reuse the same id, and flush on recovery', async () => {
  const node = new Input();
  const attempts: { command: TerminalCommand; id: string }[] = [];
  const queueCounts: number[] = [];
  let online = false;
  const controller = terminalInput(node as unknown as HTMLTextAreaElement, {
    enabled: () => true,
    send: async (command, id) => {
      attempts.push({ command, id });
      return online ? true : 'retry';
    },
    focus: () => {},
    composition: () => {},
    onQueue: (count) => {
      queueCounts.push(count);
    },
  });
  try {
    node.value = '\u200bhi';
    node.dispatchEvent(new Event('input'));
    await pause();
    assert.equal(attempts.length, 1);
    assert.equal(queueCounts.at(-1), 1, 'buffered count is reported while retrying');
    // User keeps typing while offline: additional commands queue behind the failed one.
    node.value = '\u200bhi!';
    node.dispatchEvent(new Event('input'));
    const enter = controller.key('Enter');
    await pause();
    assert.equal(queueCounts.at(-1), 3);
    const firstId = attempts[0]!.id;
    // Network recovers and flush() delivers the buffered commands in order with the same id for the retried item.
    online = true;
    controller.flush();
    assert.equal(await enter, true);
    assert.equal(attempts[1]!.id, firstId, 'retried command reuses its idempotency key');
    assert.deepEqual(
      attempts.slice(1).map((a) => a.command),
      [{ text: 'hi', submit: false, raw: true }, { text: '!', submit: false, raw: true }, { key: 'Enter' }],
    );
    assert.equal(queueCounts.at(-1), 0, 'buffered count clears once flushed');
  } finally {
    controller.destroy();
  }
});

test('cancel() during an in-flight send does not strand new input, and explicit key() re-arms after failure', async () => {
  let release: ((ok: boolean) => void) | undefined;
  const commands: TerminalCommand[] = [];
  const f = fixture(async (c) => {
    commands.push(c);
    return await new Promise<boolean>((r) => {
      release = r;
    });
  });
  try {
    const first = f.controller.key('Up');
    f.controller.cancel();
    const second = f.controller.key('Down');
    release!(true);
    assert.equal(await first, false);
    await pause();
    assert.deepEqual(
      commands.at(-1),
      { key: 'Down' },
      'input queued after cancel() is drained once the prior send finishes',
    );
    release!(false);
    assert.equal(await second, false);
    // Explicit virtual/toolbar key() call re-arms after a non-transient failure.
    const third = f.controller.key('Enter');
    await pause();
    assert.deepEqual(commands.at(-1), { key: 'Enter' });
    release!(true);
    assert.equal(await third, true);
  } finally {
    f.controller.destroy();
  }
});
test('a pasted image is handed on and types nothing', async () => {
  const f = fixture();
  try {
    const image = new File(['x'], 'image.png', { type: 'image/png' });
    const e = f.event('paste', { clipboardData: { getData: () => '', files: [image] } });
    await pause();
    assert.ok(e.defaultPrevented);
    assert.deepEqual([f.images, f.commands], [[image], []]);
  } finally {
    f.controller.destroy();
  }
});
test('text inserted while a syllable is being composed leaves the syllable whole', async () => {
  const f = fixture();
  try {
    f.event('compositionstart');
    f.input('하', true);
    f.controller.insert('/tmp/a.png ');
    f.input('한', true);
    f.event('compositionend', { data: '한' });
    await pause();
    assert.deepEqual(f.commands, [
      { text: '/tmp/a.png ', submit: false },
      { text: '한', submit: false, raw: true },
    ]);
  } finally {
    f.controller.destroy();
  }
});

test('it is told when typing stops and goes on, and a paste too long for the host stops nothing', async () => {
  const node = new Input(),
    told: unknown[] = [],
    sent: TerminalCommand[] = [];
  let accept = false;
  const controller = terminalInput(node as unknown as HTMLTextAreaElement, {
    enabled: () => true,
    send: async (c) => {
      sent.push(c);
      return accept;
    },
    focus: () => {},
    composition: () => {},
    tooLong: () => told.push('too long'),
    onStop: (stopped) => told.push(stopped),
  });
  controller.insert('한'.repeat(400_000));
  assert.deepEqual([told, sent], [['too long'], []]);
  controller.insert('한'.repeat(300_000));
  await pause();
  assert.deepEqual([told, sent.length], [['too long', true], 1]);
  accept = true;
  node.dispatchEvent(new Event('click'));
  assert.deepEqual(told, ['too long', true, false]);
  controller.destroy();
});

test('much that is deleted at once goes as one, and what is typed next arrives', async () => {
  const f = fixture();
  f.input('x'.repeat(400));
  await pause();
  f.commands.length = 0;
  f.input('');
  f.input('new');
  f.event('keydown', { key: 'Enter' });
  await pause();
  const text = f.commands.map((c) => ('text' in c ? c.text : `<${c.key}>`)).join('');
  assert.equal(text, `${'\x7f'.repeat(400)}new<Enter>`);
});

test('a control key pressed over a syllable being composed comes after it', async () => {
  const f = fixture();
  f.event('compositionstart');
  f.input('한', true);
  f.event('keydown', { key: 'ㅓ', code: 'KeyJ', ctrlKey: true, isComposing: true });
  f.event('compositionend');
  await pause();
  assert.deepEqual(f.commands, [{ text: '한', submit: false, raw: true }, { key: 'C-j' }]);
});

test('an IME that writes its syllable after the control key does not send it twice', async () => {
  const f = fixture();
  f.event('compositionstart');
  f.input('한', true);
  f.event('keydown', { key: 'ㅊ', code: 'KeyC', ctrlKey: true, isComposing: true });
  f.input('한', true);
  f.event('compositionend');
  f.input('한');
  await pause();
  assert.deepEqual(f.commands, [{ text: '한', submit: false, raw: true }, { key: 'C-c' }]);
});
