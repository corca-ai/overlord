import assert from 'node:assert/strict';
import { test } from 'node:test';
import { gestures } from '../web/src/gestures';
import type { Snapshot } from '../web/src/protocol';

test('touch taps still click mouse-enabled TUIs and swipes scroll', async () => {
  const node = new EventTarget(),
    actions: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (gesture) => {
      actions.push(gesture.action);
    },
    error: assert.fail,
  });
  const pointer = (type: string, x = 10, y = 10): void => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { pointerId: 1, pointerType: 'touch', button: 0, clientX: x, clientY: y });
    node.dispatchEvent(event);
  };
  try {
    pointer('pointerdown');
    pointer('pointerup');
    await new Promise((resolve) => setTimeout(resolve, 70));
    assert.deepEqual(actions, ['tap']);
    pointer('pointerdown');
    pointer('pointermove', 10, 50);
    pointer('pointerup', 10, 50);
    await new Promise((resolve) => setTimeout(resolve, 70));
    assert.deepEqual(actions, ['tap', 'wheel']);
    snapshot.mouse = false;
    pointer('pointerdown');
    pointer('pointerup');
    await new Promise((resolve) => setTimeout(resolve, 70));
    assert.deepEqual(actions, ['tap', 'wheel'], 'plain-terminal taps never send remote input');
  } finally {
    controller.destroy();
  }
});

test('queued input from the old terminal size is reset instead of sent', async () => {
  const node = new EventTarget(),
    actions: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      actions.push(g.action);
    },
    error: assert.fail,
  });
  const event = (type: string): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 1, pointerType: 'touch', button: 0, clientX: 10, clientY: 10 });
    node.dispatchEvent(e);
  };
  try {
    event('pointerdown');
    event('pointerup');
    snapshot.height = 25;
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, ['reset']);
    actions.length = 0;
    event('pointerdown');
    snapshot.height = 30;
    event('pointerup');
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, ['reset'], 'mid-contact resize must not relabel old coordinates with new dimensions');
  } finally {
    controller.destroy();
  }
});

test('edge swipes preserve browser Back while edge taps and vertical scrolling still work', async () => {
  const { terminalSwipe } = await import('../web/src/terminal-swipe');
  const node = Object.assign(new EventTarget(), { ownerDocument: { defaultView: { innerWidth: 393 } } });
  const actions: string[] = [],
    directions: number[] = [],
    previews: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  let remote: ReturnType<typeof gestures>;
  const swipe = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => remote.cancel(),
    navigate: (d) => directions.push(d),
    preview: (n) => previews.push(n),
  });
  remote = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 0, y: 0 }),
    send: async (g) => {
      actions.push(g.action);
    },
    error: assert.fail,
  });
  const pointer = (type: string, x: number, y = 100): Event => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 1, pointerType: 'touch', button: 0, clientX: x, clientY: y });
    node.dispatchEvent(e);
    return e;
  };
  try {
    for (const start of [5, 390]) {
      assert.equal(pointer('pointerdown', start).defaultPrevented, false);
      assert.equal(pointer('pointermove', start === 5 ? 15 : 380).defaultPrevented, false);
      assert.equal(pointer('pointermove', start === 5 ? 150 : 240).defaultPrevented, false);
      assert.equal(pointer('pointerup', start === 5 ? 160 : 230).defaultPrevented, false);
    }
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, []);
    assert.deepEqual(directions, []);
    assert.deepEqual(previews, []);
    pointer('pointerdown', 5);
    pointer('pointermove', 18);
    pointer('pointerup', 18);
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, [], 'a short cancelled edge swipe cannot click the terminal');
    pointer('pointerdown', 5);
    pointer('pointerup', 5);
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, ['tap']);
    pointer('pointerdown', 5);
    pointer('pointermove', 5, 150);
    pointer('pointerup', 5, 150);
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, ['tap', 'wheel']);
  } finally {
    swipe.destroy();
    remote.destroy();
  }
});

test('terminal input taps keep the browser default focus action while swipes remain remote gestures', async () => {
  const node = Object.assign(new EventTarget(), { tagName: 'TEXTAREA' }),
    actions: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 30, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      actions.push(g.action);
    },
    error: assert.fail,
  });
  const pointer = (type: string, y = 100): Event => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerType: 'touch', pointerId: 3, button: 0, clientX: 100, clientY: y });
    node.dispatchEvent(e);
    return e;
  };
  try {
    assert.equal(pointer('pointerdown').defaultPrevented, false, 'native textarea receives its own focus gesture');
    assert.equal(
      pointer('pointermove', 104).defaultPrevented,
      false,
      'tap jitter must not block native keyboard focus',
    );
    assert.equal(pointer('pointerup').defaultPrevented, false, 'tap click must not be suppressed');
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, ['tap']);
    pointer('pointerdown');
    assert.equal(pointer('pointermove', 140).defaultPrevented, true, 'scroll stays with terminal');
    pointer('pointerup', 140);
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(actions, ['tap', 'wheel']);
  } finally {
    controller.destroy();
  }
});

test('a shallow diagonal navigates without first scrolling the terminal', async () => {
  const { terminalSwipe } = await import('../web/src/terminal-swipe');
  const node = new EventTarget(),
    actions: string[] = [],
    directions: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: false, mode: '' };
  let remote: ReturnType<typeof gestures>;
  const swipe = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => remote.cancel(),
    navigate: (d) => directions.push(d),
  });
  remote = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      actions.push(g.action);
    },
    error: assert.fail,
  });
  const pointer = (type: string, x: number, y: number): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 7, pointerType: 'touch', button: 0, clientX: x, clientY: y });
    node.dispatchEvent(e);
  };
  try {
    pointer('pointerdown', 200, 100);
    pointer('pointermove', 185, 112);
    await new Promise((r) => setTimeout(r, 70));
    pointer('pointermove', 100, 130);
    pointer('pointerup', 80, 130);
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(directions, [1]);
    assert.deepEqual(actions, [], 'horizontal intent must not leak an earlier wheel event');
  } finally {
    swipe.destroy();
    remote.destroy();
  }
});

test('a gesture that starts vertically stays scrolling even when the finger curves horizontally', async () => {
  const { terminalSwipe } = await import('../web/src/terminal-swipe');
  const node = new EventTarget(),
    actions: string[] = [],
    directions: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: false, mode: '' };
  let remote: ReturnType<typeof gestures>;
  const swipe = terminalSwipe(node as unknown as HTMLElement, {
    cancel: () => remote.cancel(),
    navigate: (d) => directions.push(d),
  });
  remote = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      actions.push(g.action);
    },
    error: assert.fail,
  });
  const pointer = (type: string, x: number, y: number): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 8, pointerType: 'touch', button: 0, clientX: x, clientY: y });
    node.dispatchEvent(e);
  };
  try {
    pointer('pointerdown', 200, 100);
    pointer('pointermove', 195, 130);
    await new Promise((r) => setTimeout(r, 70));
    pointer('pointermove', 80, 150);
    pointer('pointerup', 80, 150);
    await new Promise((r) => setTimeout(r, 70));
    assert.deepEqual(directions, [], 'vertical intent must not later turn into a terminal switch');
    assert.ok(actions.length > 0 && actions.every((a) => a === 'wheel'));
  } finally {
    swipe.destroy();
    remote.destroy();
  }
});

test('moving touch capture from the native editor to its terminal surface does not cancel the swipe', async () => {
  const child = { tagName: 'TEXTAREA' };
  let owns = false;
  const node = Object.assign(new EventTarget(), {
    tagName: 'TEXTAREA',
    hasPointerCapture: () => owns,
    setPointerCapture: (id: number) => {
      owns = true;
      const lost = new Event('lostpointercapture');
      Object.defineProperty(lost, 'target', { value: child });
      Object.assign(lost, { pointerId: id });
      node.dispatchEvent(lost);
    },
  });
  const deltas: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: false, mode: '' };
  const action = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      if (g.action === 'wheel') deltas.push(g.delta);
    },
    error: assert.fail,
  });
  const pointer = (type: string, y: number): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 19, pointerType: 'touch', button: 0, clientX: 100, clientY: y });
    node.dispatchEvent(e);
  };
  try {
    pointer('pointerdown', 100);
    for (let y = 115; y <= 250; y += 15) pointer('pointermove', y);
    pointer('pointerup', 250);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(
      deltas.reduce((a, b) => a + b, 0),
      -12,
      '150px drag must keep scrolling after the first line and preserve fractional steps',
    );
  } finally {
    action.destroy();
  }
});

test('fast drags retain their full scroll distance while each transmitted wheel report stays bounded', async () => {
  const node = new EventTarget(),
    deltas: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: false, mode: '' };
  const action = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      if (g.action === 'wheel') deltas.push(g.delta);
      await new Promise((r) => setTimeout(r, 30));
    },
    error: assert.fail,
  });
  const pointer = (type: string, y: number): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 20, pointerType: 'touch', button: 0, clientX: 100, clientY: y });
    node.dispatchEvent(e);
  };
  try {
    pointer('pointerdown', 100);
    pointer('pointermove', 340);
    pointer('pointermove', 580);
    pointer('pointerup', 580);
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(
      deltas.reduce((a, b) => a + b, 0),
      -40,
      'a 480px swipe must not be clamped to only ten rows',
    );
    assert.ok(
      deltas.every((n) => Math.abs(n) <= 10),
      'server request bounds remain unchanged',
    );
  } finally {
    action.destroy();
  }
});

test('scroll distance uses displayed row height and includes the last movement at finger lift', async () => {
  const node = new EventTarget(),
    deltas: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: false, mode: '' };
  const action = gestures(node as unknown as HTMLElement, {
    rowHeight: () => 6,
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      if (g.action === 'wheel') deltas.push(g.delta);
    },
    error: assert.fail,
  });
  const pointer = (type: string, y: number): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 21, pointerType: 'touch', button: 0, clientX: 100, clientY: y });
    node.dispatchEvent(e);
  };
  try {
    pointer('pointerdown', 100);
    pointer('pointermove', 196);
    pointer('pointerup', 220);
    await new Promise((r) => setTimeout(r, 250));
    assert.equal(
      deltas.reduce((a, b) => a + b, 0),
      -20,
    );
  } finally {
    action.destroy();
  }
});

test('losing capture on the terminal itself still cancels the active contact', async () => {
  const node = new EventTarget(),
    deltas: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: false, mode: '' };
  const action = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      if (g.action === 'wheel') deltas.push(g.delta);
    },
    error: assert.fail,
  });
  const pointer = (type: string, y: number): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 22, pointerType: 'touch', button: 0, clientX: 100, clientY: y });
    node.dispatchEvent(e);
  };
  try {
    pointer('pointerdown', 100);
    pointer('pointermove', 112);
    pointer('lostpointercapture', 112);
    pointer('pointermove', 300);
    pointer('pointerup', 300);
    await new Promise((r) => setTimeout(r, 100));
    assert.deepEqual(deltas, [-1]);
  } finally {
    action.destroy();
  }
});

test('a failed send releases a held button; a failed scroll or reset sends nothing more', async () => {
  const node = new EventTarget(),
    actions: string[] = [],
    errors: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  let failing = '';
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (g) => {
      actions.push(g.action);
      if (g.action === failing) throw new Error('timeout');
    },
    error: (message) => {
      errors.push(message);
    },
  });
  const event = (type: string, pointerType: string, y = 10): void => {
    const e = new Event(type, { cancelable: true });
    Object.assign(e, { pointerId: 1, pointerType, button: 0, clientX: 10, clientY: y });
    node.dispatchEvent(e);
  };
  const pause = (): Promise<void> => new Promise((r) => setTimeout(r, 260));
  try {
    // The pane saw the button go down; the drag's later requests are lost.
    failing = 'move';
    event('pointerdown', 'mouse');
    event('pointermove', 'mouse', 40);
    event('pointerup', 'mouse', 40);
    await pause();
    assert.deepEqual(actions, ['down', 'move', 'reset'], 'the queued release is replaced by a reset, not dropped');
    assert.deepEqual(errors, ['timeout']);
    actions.length = 0;
    errors.length = 0;
    failing = 'reset';
    event('pointerdown', 'mouse');
    snapshot.height = 30;
    event('pointerup', 'mouse');
    await pause();
    snapshot.height = 40;
    assert.deepEqual(actions, ['reset'], 'a reset that fails is not retried');
    assert.deepEqual(errors, ['timeout']);
    // History scrolling holds no button: a reset would throw the user out of it.
    actions.length = 0;
    errors.length = 0;
    failing = 'wheel';
    snapshot.mouse = false;
    event('pointerdown', 'touch');
    event('pointermove', 'touch', 60);
    event('pointerup', 'touch', 60);
    await pause();
    assert.deepEqual(actions, ['wheel']);
    assert.deepEqual(errors, ['timeout']);
  } finally {
    controller.destroy();
  }
});

test('a tap on a link runs the link action instead of reaching the pane; a drag from it still scrolls', async () => {
  const node = new EventTarget(),
    actions: string[] = [],
    taps: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  let linked = true;
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 4, y: 2 }),
    send: async (gesture) => {
      actions.push(gesture.action);
    },
    error: assert.fail,
    link: (cell, touch) =>
      linked
        ? {
            hold: false,
            act: () => {
              taps.push(`${cell.x},${cell.y},${touch ? 'touch' : 'mouse'}`);
            },
          }
        : null,
  });
  const pointer = (type: string, pointerType: string, y = 10, target: object = {}): Event => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { pointerId: 1, pointerType, button: 0, clientX: 100, clientY: y });
    Object.defineProperty(event, 'target', { value: target });
    node.dispatchEvent(event);
    return event;
  };
  const wait = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 70));
  const editor = { tagName: 'TEXTAREA' };
  try {
    // A mouse press on a mouse-enabled pane would normally send down/up at once.
    const down = pointer('pointerdown', 'mouse', 10, editor);
    pointer('pointerup', 'mouse', 10, editor);
    await wait();
    assert.deepEqual(taps, ['4,2,mouse']);
    assert.deepEqual(actions, []);
    assert.ok(down.defaultPrevented, 'the press must not move focus into the editor');
    pointer('pointerdown', 'touch', 10, editor);
    pointer('pointerup', 'touch', 10, editor);
    await wait();
    assert.deepEqual(taps, ['4,2,mouse', '4,2,touch']);
    assert.deepEqual(actions, []);
    // The touch's own touchend would focus the editor and raise the keyboard.
    const end = new Event('touchend', { cancelable: true });
    node.dispatchEvent(end);
    assert.ok(end.defaultPrevented);
    // A long press on a link does not become a held button either.
    pointer('pointerdown', 'touch', 10, editor);
    await new Promise((resolve) => setTimeout(resolve, 420));
    pointer('pointerup', 'touch', 10, editor);
    await wait();
    assert.deepEqual(actions, []);
    assert.equal(taps.length, 3);
    // Moving turns the contact into a scroll: no link action.
    pointer('pointerdown', 'touch', 10, editor);
    pointer('pointermove', 'touch', 60, editor);
    pointer('pointerup', 'touch', 60, editor);
    await wait();
    assert.deepEqual(actions, ['wheel']);
    assert.equal(taps.length, 3);
    // Away from links, presses reach the pane as before and keep their native focus.
    linked = false;
    await new Promise((resolve) => setTimeout(resolve, 500));
    const plain = pointer('pointerdown', 'mouse', 10, editor);
    pointer('pointerup', 'mouse', 10, editor);
    await wait();
    await wait();
    await wait();
    assert.deepEqual(actions, ['wheel', 'down', 'up']);
    assert.ok(!plain.defaultPrevented);
    const later = new Event('touchend', { cancelable: true });
    node.dispatchEvent(later);
    assert.ok(!later.defaultPrevented);
  } finally {
    controller.destroy();
  }
});

test('a link that asks for a long press opens only by one; a tap on it stays an ordinary tap', async () => {
  const node = new EventTarget(),
    actions: string[] = [],
    opened: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 4, y: 2 }),
    send: async (gesture) => {
      actions.push(gesture.action);
    },
    error: assert.fail,
    link: (_cell, touch) => ({
      hold: touch,
      act: (x, modifier) => {
        opened.push(`${x},${modifier}`);
      },
    }),
  });
  const editor = { tagName: 'TEXTAREA' };
  const pointer = (type: string, pointerType: string, y = 10): Event => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, {
      pointerId: 1,
      pointerType,
      button: 0,
      clientX: 100,
      clientY: y,
      metaKey: false,
      ctrlKey: false,
    });
    Object.defineProperty(event, 'target', { value: editor });
    node.dispatchEvent(event);
    return event;
  };
  const wait = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));
  const touchEnd = (): Event => {
    const end = new Event('touchend', { cancelable: true });
    node.dispatchEvent(end);
    return end;
  };
  try {
    // A tap: the keyboard comes up as on any other text, and the pane gets its tap.
    const down = pointer('pointerdown', 'touch'),
      up = pointer('pointerup', 'touch');
    await wait(120);
    assert.deepEqual(opened, []);
    assert.deepEqual(actions, ['tap']);
    assert.ok(
      !down.defaultPrevented && !up.defaultPrevented && !touchEnd().defaultPrevented,
      'a tap must keep its native focus',
    );
    // Held in place: the link opens while the finger is still down, once.
    pointer('pointerdown', 'touch');
    await wait(380);
    assert.deepEqual(opened, [], 'not before the long press is long');
    await wait(220);
    assert.deepEqual(opened, ['100,false']);
    const release = pointer('pointerup', 'touch');
    await wait(120);
    assert.deepEqual(opened, ['100,false']);
    assert.deepEqual(actions, ['tap'], 'the pane sees neither a held button nor a tap');
    assert.ok(
      release.defaultPrevented && touchEnd().defaultPrevented,
      'the release must not focus the editor under the preview',
    );
    // A finger that moves is scrolling, however long it stays down.
    pointer('pointerdown', 'touch');
    pointer('pointermove', 'touch', 70);
    await wait(600);
    pointer('pointerup', 'touch', 70);
    await wait(120);
    assert.deepEqual(opened, ['100,false']);
    assert.deepEqual(actions, ['tap', 'wheel']);
    // A mouse has hover to tell links apart: its click opens at once.
    await wait(500);
    const click = pointer('pointerdown', 'mouse');
    pointer('pointerup', 'mouse');
    await wait(120);
    assert.deepEqual(opened, ['100,false', '100,false']);
    assert.ok(click.defaultPrevented);
    assert.deepEqual(actions, ['tap', 'wheel']);
  } finally {
    controller.destroy();
  }
});

test('a touch that WebKit ends without a position is judged by where the finger was last seen', async () => {
  const node = new EventTarget(),
    actions: string[] = [],
    opened: number[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  let linked = false;
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 4, y: 2 }),
    rowHeight: () => 8,
    send: async (gesture) => {
      actions.push(`${gesture.action}${gesture.delta ? ` ${gesture.delta}` : ''}`);
    },
    error: assert.fail,
    link: () =>
      linked
        ? {
            hold: false,
            act: (x) => {
              opened.push(x);
            },
          }
        : null,
  });
  const pointer = (type: string, x: number, y: number): void => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { pointerId: 1, pointerType: 'touch', button: 0, clientX: x, clientY: y });
    Object.defineProperty(event, 'target', { value: { tagName: 'TEXTAREA' } });
    node.dispatchEvent(event);
  };
  const wait = (): Promise<void> => new Promise((resolve) => setTimeout(resolve, 120));
  try {
    // Mobile Safari: pointerup at (0,0) after a touch that never moved from (200,600).
    pointer('pointerdown', 200, 600);
    pointer('pointerup', 0, 0);
    await wait();
    assert.deepEqual(actions, ['tap'], 'a tap far from the corner is still a tap');
    linked = true;
    pointer('pointerdown', 200, 600);
    pointer('pointerup', 0, 0);
    await wait();
    assert.deepEqual(opened, [200], 'and a tap on a link opens it, where the finger was');
    linked = false;
    await new Promise((resolve) => setTimeout(resolve, 500));
    // A swipe of 80px (10 rows) must scroll 10 rows, not jump by the distance to the corner.
    actions.length = 0;
    pointer('pointerdown', 200, 600);
    pointer('pointermove', 200, 520);
    pointer('pointerup', 0, 0);
    await wait();
    assert.deepEqual(actions, ['wheel 10']);
    // A real release at the corner of the screen is still what it says.
    actions.length = 0;
    pointer('pointerdown', 3, 3);
    pointer('pointerup', 0, 0);
    await wait();
    assert.deepEqual(actions, ['tap']);
  } finally {
    controller.destroy();
  }
});

test('a mouse drag selects text here with Shift held, or when the pane has no use for the mouse', async () => {
  const node = new EventTarget(),
    log: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (gesture) => {
      log.push(gesture.action);
    },
    error: assert.fail,
    link: () => ({ hold: false, act: () => log.push('link') }),
    released: () => log.push('released'),
    select: {
      begin: (x, y) => log.push(`begin ${x},${y}`),
      extend: (x, y) => log.push(`extend ${x},${y}`),
      finish: () => log.push('finish'),
      clear: () => log.push('clear'),
    },
  });
  const pointer = (type: string, x: number, y: number, more: object = {}): boolean => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { pointerId: 1, pointerType: 'mouse', button: 0, clientX: x, clientY: y, ...more });
    node.dispatchEvent(event);
    return event.defaultPrevented;
  };
  const drag = async (more: object = {}): Promise<string[]> => {
    log.length = 0;
    assert(pointer('pointerdown', 10, 10, more), 'the browser must not select its own text');
    pointer('pointermove', 12, 11, more);
    pointer('pointermove', 60, 50, more);
    pointer('pointerup', 60, 50, more);
    await new Promise((resolve) => setTimeout(resolve, 70));
    return [...log];
  };
  const selection = ['clear', 'begin 10,10', 'extend 60,50', 'finish'];
  try {
    assert.deepEqual(await drag({ shiftKey: true }), selection, 'even from a link');
    snapshot.mouse = false;
    assert.deepEqual(await drag(), selection, 'a plain shell');
    snapshot.mouse = true;
    snapshot.mode = 'copy-mode';
    assert.deepEqual(await drag(), selection, 'scrolled back');
    snapshot.mode = '';
    assert.deepEqual(await drag(), ['clear', 'released', 'down'], 'the pane gets a drag that began on a link');
    await new Promise((resolve) => setTimeout(resolve, 150));
    assert.deepEqual(log.slice(2), ['down', 'move', 'up']);
    snapshot.mode = 'copy-mode';

    log.length = 0;
    pointer('pointerdown', 10, 10);
    pointer('pointerup', 10, 10);
    assert.deepEqual(log, ['clear', 'link'], 'a click still opens a link');
    snapshot.mode = '';
    log.length = 0;
    pointer('pointerdown', 10, 10, { shiftKey: true });
    pointer('pointerup', 10, 10, { shiftKey: true });
    await new Promise((resolve) => setTimeout(resolve, 70));
    assert.deepEqual(log, ['clear'], 'a click with Shift reaches neither the link nor the pane');

    log.length = 0;
    pointer('pointerdown', 10, 10, { shiftKey: true });
    pointer('pointermove', 60, 50, { shiftKey: true });
    pointer('pointercancel', 60, 50);
    assert.deepEqual(log, ['clear', 'begin 10,10', 'extend 60,50', 'clear']);
  } finally {
    controller.destroy();
  }
});

test('a release sent to the pane is reported inside its own event; touch never selects', async () => {
  const node = new EventTarget(),
    log: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async () => undefined,
    error: assert.fail,
    released: () => log.push('released'),
    select: { begin: assert.fail, extend: assert.fail, finish: assert.fail, clear: () => undefined },
  });
  const pointer = (type: string, pointerType: string, x: number): void => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { pointerId: 1, pointerType, button: 0, clientX: x, clientY: 10, shiftKey: false });
    node.dispatchEvent(event);
  };
  try {
    pointer('pointerdown', 'mouse', 10);
    pointer('pointermove', 'mouse', 60);
    assert.deepEqual(log, []);
    pointer('pointerup', 'mouse', 60);
    assert.deepEqual(log, ['released']);
    pointer('pointerdown', 'touch', 10);
    pointer('pointerup', 'touch', 10);
    assert.deepEqual(log, ['released', 'released'], 'a tap presses and releases');
    snapshot.mouse = false;
    pointer('pointerdown', 'touch', 10);
    pointer('pointermove', 'touch', 60);
    pointer('pointerup', 'touch', 60);
    assert.equal(log.length, 2);
  } finally {
    controller.destroy();
  }
});

test('a mouse button let go outside the terminal is let go inside it too', async () => {
  const node = new EventTarget(),
    actions: string[] = [];
  const snapshot: Snapshot = { pane: '%1', width: 95, height: 40, text: '', mouse: true, mode: '' };
  const controller = gestures(node as unknown as HTMLElement, {
    enabled: () => true,
    snapshot: () => snapshot,
    cellAt: () => ({ x: 1, y: 1 }),
    send: async (gesture) => {
      actions.push(gesture.action);
    },
    error: assert.fail,
  });
  const mouse = (type: string, buttons: number): void => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { pointerId: 1, pointerType: 'mouse', button: 0, buttons, clientX: 10, clientY: 10 });
    node.dispatchEvent(event);
  };
  try {
    mouse('pointerdown', 1);
    mouse('pointermove', 0);
    mouse('pointermove', 0);
    await new Promise((resolve) => setTimeout(resolve, 150));
    assert.deepEqual(actions, ['down', 'up']);
  } finally {
    controller.destroy();
  }
});
