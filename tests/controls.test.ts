import assert from 'node:assert/strict';
import { test } from 'node:test';
import { directionPad, type Direction } from '../web/src/direction-pad';
import { toolbarButton } from '../web/src/toolbar-button';

const pause = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

function padFixture(press?: (d: Direction, s: boolean) => Promise<boolean>) {
  const win = Object.assign(new EventTarget(), { visualViewport: new EventTarget() });
  const doc: EventTarget & { defaultView: typeof win; activeElement: unknown; hidden: boolean } = Object.assign(
    new EventTarget(),
    { defaultView: win, activeElement: null, hidden: false },
  );
  const input = Object.assign(new EventTarget(), {
    focus() {
      doc.activeElement = input;
    },
  });
  doc.activeElement = input;
  let capture: number | null = null;
  let enabled = true;
  let shift = false;
  const node = Object.assign(new EventTarget(), {
    ownerDocument: doc,
    disabled: false,
    setPointerCapture: (id: number) => {
      capture = id;
    },
    hasPointerCapture: (id: number) => capture === id,
    releasePointerCapture: () => {
      capture = null;
    },
  });
  const keys: { key: Direction; shift: boolean }[] = [];
  const changes: (Direction | null)[] = [];
  const action = directionPad(node as unknown as HTMLButtonElement, {
    enabled: () => enabled,
    input: () => input as unknown as HTMLTextAreaElement,
    shift: () => shift,
    press:
      press ??
      (async (key, s) => {
        keys.push({ key, shift: s });
        return true;
      }),
    change: (d) => {
      changes.push(d);
    },
  });
  const pointer = (type: string, x = 100, y = 100, id = 1): Event => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: id, pointerType: 'touch', button: 0, clientX: x, clientY: y, shiftKey: false });
    node.dispatchEvent(e);
    return e;
  };
  return {
    action,
    node,
    doc,
    input,
    win,
    keys,
    changes,
    pointer,
    disable: () => {
      enabled = false;
    },
    shift: (value: boolean) => {
      shift = value;
    },
  };
}

function toolbarFixture(shift: () => boolean = () => false) {
  const doc: { activeElement: unknown } = { activeElement: null };
  const input = {
    focus() {
      doc.activeElement = input;
    },
  };
  doc.activeElement = input;
  const node = Object.assign(new EventTarget(), { ownerDocument: doc, disabled: false });
  let count = 0;
  const shifts: boolean[] = [];
  const action = toolbarButton(node as unknown as HTMLButtonElement, {
    input: () => input as unknown as HTMLTextAreaElement,
    shift,
    activate: ({ shift: s }) => {
      count++;
      shifts.push(s);
    },
  });
  const event = (type: string, props: Record<string, unknown> = {}): Event => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, props);
    node.dispatchEvent(e);
    return e;
  };
  const touch = (type: string, x = 10, n = 1): Event =>
    event(type, {
      touches:
        type === 'touchend'
          ? []
          : Array.from({ length: n }, (_, identifier) => ({ identifier, clientX: x, clientY: 10 })),
      changedTouches: [{ identifier: 0, clientX: x, clientY: 10 }],
    });
  return { doc, input, node, action, event, touch, count: () => count, shifts };
}

test('single pad chooses all four directions, preserves focus, and emits nothing for a center tap', async () => {
  const f = padFixture();
  try {
    assert.ok(f.pointer('pointerdown').defaultPrevented);
    f.pointer('pointermove', 103, 104);
    assert.equal(f.keys.length, 0);
    for (const [x, y, key] of [
      [100, 80, 'Up'],
      [100, 120, 'Down'],
      [80, 100, 'Left'],
      [120, 100, 'Right'],
    ] as const) {
      f.pointer('pointermove', x, y);
      await pause(0);
      assert.equal(f.keys.at(-1)?.key, key);
    }
    f.pointer('pointerup', 120, 100);
    assert.equal(f.doc.activeElement, f.input);
    assert.equal(f.changes.at(-1), null);
    const count = f.keys.length;
    f.pointer('pointerdown');
    f.pointer('pointerup');
    await pause(100);
    assert.equal(f.keys.length, count);
  } finally {
    f.action.destroy();
  }
});

test('holding a direction repeats; center and release stop further input', async () => {
  const f = padFixture();
  try {
    f.pointer('pointerdown');
    f.pointer('pointermove', 100, 80);
    await pause(460);
    assert.ok(f.keys.length >= 2, 'holding must repeat');
    f.pointer('pointermove', 100, 100);
    const count = f.keys.length;
    await pause(150);
    assert.equal(f.keys.length, count, 'neutral stops repeat');
    f.pointer('pointermove', 120, 100);
    await pause(0);
    assert.equal(f.keys.at(-1)?.key, 'Right');
    f.pointer('pointerup', 120, 100);
    const end = f.keys.length;
    await pause(400);
    assert.equal(f.keys.length, end, 'release stops repeat');
  } finally {
    f.action.destroy();
  }
});

test('slow delivery never builds repeat backlog; only the latest pending direction is sent', async () => {
  const keys: Direction[] = [];
  let release: ((ok: boolean) => void) | undefined;
  const f = padFixture(async (key) => {
    keys.push(key);
    if (keys.length === 1)
      return await new Promise<boolean>((r) => {
        release = r;
      });
    return true;
  });
  try {
    f.pointer('pointerdown');
    f.pointer('pointermove', 100, 80);
    await pause(380);
    assert.deepEqual(keys, ['Up']);
    f.pointer('pointermove', 120, 100);
    f.pointer('pointermove', 100, 120);
    assert.deepEqual(keys, ['Up']);
    release!(true);
    await pause(5);
    assert.deepEqual(keys, ['Up', 'Down'], 'do not replay an obsolete intermediate direction');
    f.pointer('pointerup', 100, 120);
    await pause(120);
    assert.equal(keys.length, 2);
  } finally {
    f.action.destroy();
  }
});

test('release during an in-flight request stops repeat when the acknowledgement arrives', async () => {
  let release: ((ok: boolean) => void) | undefined;
  let count = 0;
  const f = padFixture(async () => {
    count++;
    return await new Promise<boolean>((r) => {
      release = r;
    });
  });
  try {
    f.pointer('pointerdown');
    f.pointer('pointermove', 120, 100);
    f.pointer('pointerup', 120, 100);
    release!(true);
    await pause(400);
    assert.equal(count, 1);
  } finally {
    f.action.destroy();
  }
});

test('Shift is preserved and cancellation, hidden page, disabled state and resize stop the pad', async () => {
  for (const reason of ['cancel', 'hidden', 'disabled', 'resize', 'blur', 'destroy'] as const) {
    const f = padFixture();
    try {
      f.shift(true);
      f.pointer('pointerdown');
      f.pointer('pointermove', 100, 80);
      await pause(0);
      assert.equal(f.keys[0]?.shift, true);
      if (reason === 'cancel') f.pointer('pointercancel');
      if (reason === 'hidden') {
        f.doc.hidden = true;
        f.doc.dispatchEvent(new Event('visibilitychange'));
      }
      if (reason === 'disabled') f.disable();
      if (reason === 'resize') f.win.visualViewport.dispatchEvent(new Event('resize'));
      if (reason === 'blur') {
        const e = new Event('focusout');
        Object.defineProperty(e, 'target', { value: f.input });
        f.doc.dispatchEvent(e);
      }
      if (reason === 'destroy') f.action.destroy();
      await pause(350);
      assert.equal(f.keys.length, 1, `${reason} must stop repeats`);
    } finally {
      f.action.destroy();
    }
  }
});

test('toolbar preserves terminal focus through pointer/mouse defaults and iOS touch + compatibility click', () => {
  const f = toolbarFixture();
  try {
    assert.ok(f.event('pointerdown').defaultPrevented);
    assert.ok(f.event('mousedown').defaultPrevented);
    assert.equal(f.touch('touchstart').defaultPrevented, false, 'horizontal native scrolling remains available');
    f.doc.activeElement = null;
    assert.ok(f.touch('touchend').defaultPrevented);
    assert.equal(f.doc.activeElement, f.input);
    assert.equal(f.count(), 1);
    f.event('click');
    assert.equal(f.count(), 1, 'compatibility click must not send the shortcut twice');
  } finally {
    f.action.destroy();
  }
});

test('scrolls, cancellations and multiple fingers do not activate toolbar shortcuts', () => {
  const f = toolbarFixture();
  try {
    f.touch('touchstart');
    assert.equal(f.touch('touchmove', 40).defaultPrevented, false);
    f.touch('touchend', 40);
    assert.equal(f.count(), 0);
    f.touch('touchstart');
    f.event('touchcancel');
    f.touch('touchend');
    assert.equal(f.count(), 0);
    f.touch('touchstart', 10, 2);
    f.touch('touchend');
    assert.equal(f.count(), 0);
  } finally {
    f.action.destroy();
  }
});

test('mouse/keyboard activation works while closed, disabled buttons stay inert, disposal removes listeners', () => {
  const f = toolbarFixture();
  f.doc.activeElement = null;
  assert.equal(f.event('mousedown').defaultPrevented, false);
  f.event('click');
  assert.equal(f.count(), 1);
  assert.equal(f.doc.activeElement, null, 'shortcuts must not open a closed keyboard');
  f.node.disabled = true;
  f.event('click');
  assert.equal(f.count(), 1);
  f.node.disabled = false;
  f.action.destroy();
  f.event('click');
  assert.equal(f.count(), 1);
});

test('toolbar passes Shift modifiers from pointer clicks and touch gestures', () => {
  const mouse = toolbarFixture();
  try {
    mouse.event('click', { shiftKey: true });
    assert.deepEqual(mouse.shifts, [true]);
  } finally {
    mouse.action.destroy();
  }
  const touch = toolbarFixture();
  try {
    touch.touch('touchstart');
    touch.event('touchend', {
      shiftKey: true,
      touches: [],
      changedTouches: [{ identifier: 0, clientX: 10, clientY: 10 }],
    });
    assert.deepEqual(touch.shifts, [true]);
  } finally {
    touch.action.destroy();
  }
});

test('touch preserves keyboard Shift state sampled before WebKit clears it during activation', () => {
  let held = true;
  const f = toolbarFixture(() => held);
  try {
    f.touch('touchstart');
    held = false;
    f.touch('touchend');
    assert.deepEqual(f.shifts, [true]);
  } finally {
    f.action.destroy();
  }
});
