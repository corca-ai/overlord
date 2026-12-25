// The parts of a browser the app stands on, as globals of this process. happy-dom has the
// document; what it does not have (layout, a canvas, media queries) is as little as the app needs.
import { Window } from 'happy-dom';

export const screenSize = { width: 390, height: 800 };
export const device = { touch: true, motion: false };

const window = new Window({ url: 'http://localhost:7377/', width: 390, height: 800 });
/** From Node, not from happy-dom: the fake host answers with these. */
const NODE = new Set(['fetch', 'Response', 'Request', 'Headers', 'AbortController', 'AbortSignal', 'Blob', 'URL']);
const BUILT_IN = new Set(
  Object.getOwnPropertyNames(globalThis).filter((name) =>
    /^(?:[A-Z]\w*Error|Object|Function|Array|Number|String|Boolean|Symbol|Date|Promise|RegExp|JSON|Math|Map|Set|Weak\w+|Proxy|Reflect|Intl|BigInt\w*|\w+Array|ArrayBuffer|SharedArrayBuffer|DataView|Atomics|WebAssembly|global|globalThis|process|Buffer|console|performance|undefined|NaN|Infinity|eval|parse\w+|is\w+|\w+code\w*|escape|unescape|set\w+|clear\w+|queueMicrotask|structuredClone|Text\w+coder)$/.test(
      name,
    ),
  ),
);

function define(target: object, name: string, value: unknown): void {
  Object.defineProperty(target, name, { value, configurable: true, writable: true });
}

function names(object: object): string[] {
  const all = new Set<string>();
  for (let at: object | null = object; at && at !== Object.prototype; at = Object.getPrototypeOf(at) as object | null)
    Object.getOwnPropertyNames(at).forEach((name) => all.add(name));
  return [...all];
}

for (const name of names(window)) {
  if (NODE.has(name) || BUILT_IN.has(name) || name === 'constructor') continue;
  const value: unknown = Reflect.get(window, name);
  const bound = typeof value === 'function' && !/^[A-Z]/.test(name);
  define(globalThis, name, bound ? (value as () => unknown).bind(window) : value);
}
define(globalThis, 'window', globalThis);

const queries: Record<string, () => boolean> = {
  '(min-width: 900px)': () => screenSize.width >= 900,
  '(pointer: coarse)': () => device.touch,
  // Nothing on the page has to be waited for.
  '(prefers-reduced-motion: reduce)': () => !device.motion,
};
define(globalThis, 'matchMedia', (query: string) =>
  Object.assign(new EventTarget(), { media: query, matches: queries[query]?.() ?? false }),
);
define(globalThis, 'devicePixelRatio', 2);
define(globalThis, 'visualViewport', null);
define(globalThis, 'scrollTo', () => undefined);

type Sighting = { target: Element; isIntersecting: boolean };
const lookouts = new Map<Element, (entries: Sighting[]) => void>();
class Lookout {
  private readonly report: (entries: Sighting[]) => void;
  constructor(report: (entries: Sighting[]) => void) {
    this.report = report;
  }
  observe(target: Element): void {
    lookouts.set(target, this.report);
  }
  unobserve(target: Element): void {
    lookouts.delete(target);
  }
  disconnect(): void {
    for (const [target, report] of lookouts) if (report === this.report) lookouts.delete(target);
  }
}
define(globalThis, 'IntersectionObserver', Lookout);
/** Scrolls something into sight, or out of it, and tells whoever watches it. */
export function sight(target: Element, isIntersecting: boolean): void {
  lookouts.get(target)?.([{ target, isIntersecting }]);
}

const box = HTMLElement.prototype;
for (const [name, side] of [
  ['clientWidth', 'width'],
  ['clientHeight', 'height'],
] as const) {
  Object.defineProperty(box, name, { configurable: true, get: () => screenSize[side] });
  Object.defineProperty(globalThis, name.replace('client', 'inner'), {
    configurable: true,
    get: () => screenSize[side],
  });
}
define(box, 'setPointerCapture', () => undefined);
define(box, 'releasePointerCapture', () => undefined);
define(box, 'hasPointerCapture', () => false);
define(Element.prototype, 'animate', () => {
  const done = { onfinish: null as (() => void) | null, cancel: () => undefined, finished: Promise.resolve() };
  setTimeout(() => done.onfinish?.(), 0);
  return done;
});
define(document, 'fonts', Object.assign(new EventTarget(), { load: () => Promise.resolve([]) }));

export const clipboard: { text: string; image: Blob | null } = { text: '', image: null };
define(navigator, 'clipboard', {
  read: () => {
    const { text, image } = clipboard;
    const held = image ?? new Blob([text], { type: 'text/plain' });
    return Promise.resolve([{ types: [held.type], getType: () => Promise.resolve(held) }]);
  },
  write: async ([item]: { data: Record<string, Promise<Blob>> }[]) => {
    clipboard.image = await item!.data['image/png']!;
  },
  writeText: (text: string) => Promise.resolve(void (clipboard.text = text)),
});

define(
  globalThis,
  'ClipboardItem',
  class {
    readonly data: unknown;
    constructor(data: unknown) {
      this.data = data;
    }
  },
);

/** A canvas that remembers the text on it. */
class Paper {
  readonly canvas: HTMLCanvasElement;
  /** The part of the image last drawn on it. */
  drawn: number[] = [];
  private readonly glyphs = new Map<string, { x: number; y: number; text: string }>();
  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
  }
  drawImage(_: unknown, ...numbers: number[]): void {
    this.drawn = numbers.slice(0, 4);
  }
  fillText(text: string, x: number, y: number): void {
    this.glyphs.set(`${x},${y}`, { x, y, text });
  }
  fillRect(x: number, y: number, width: number, height: number): void {
    if (width < 4 || height < 4) return; // a caret or a line, beside the text
    for (const [key, at] of this.glyphs)
      if (at.x >= x && at.x < x + width && at.y > y && at.y <= y + height) this.glyphs.delete(key);
  }
  clearRect(x: number, y: number, width: number, height: number): void {
    this.fillRect(x, y, width, height);
  }
  measureText(text: string): { width: number; actualBoundingBoxAscent: number; actualBoundingBoxDescent: number } {
    return { width: text.length * 7, actualBoundingBoxAscent: 10, actualBoundingBoxDescent: 3 };
  }
  clear(): void {
    this.glyphs.clear();
  }
  read(): string {
    const lines = new Map<number, { x: number; text: string }[]>();
    for (const { x, y, text } of this.glyphs.values()) lines.set(y, [...(lines.get(y) ?? []), { x, text }]);
    return [...lines]
      .sort(([a], [b]) => a - b)
      .map(([, line]) =>
        line
          .sort((a, b) => a.x - b.x)
          .map((glyph) => glyph.text)
          .join('')
          .trimEnd(),
      )
      .join('\n');
  }
}

const papers = new WeakMap<HTMLCanvasElement, { paper: Paper; context: unknown }>();
define(HTMLCanvasElement.prototype, 'getContext', function (this: HTMLCanvasElement) {
  let held = papers.get(this);
  if (!held) {
    const paper = new Paper(this);
    // Whatever else is called on it leaves no text behind.
    const context = new Proxy(paper, {
      get: (at, name) => (name in at ? (Reflect.get(at, name).bind?.(at) ?? Reflect.get(at, name)) : () => undefined),
      set: () => true,
    });
    papers.set(this, (held = { paper, context }));
  }
  return held.context;
});
// A canvas given a size is empty again, even if the size is the one it had.
for (const side of ['width', 'height'] as const) {
  const own = Object.getOwnPropertyDescriptor(HTMLCanvasElement.prototype, side)!;
  Object.defineProperty(HTMLCanvasElement.prototype, side, {
    ...own,
    set(this: HTMLCanvasElement, value: number) {
      papers.get(this)?.paper.clear();
      own.set?.call(this, value);
    },
  });
}
define(HTMLCanvasElement.prototype, 'toDataURL', () => 'data:,');
/** A picture that says which part of an image it was drawn from, and how large it is. */
define(HTMLCanvasElement.prototype, 'toBlob', function (this: HTMLCanvasElement, done: (blob: Blob) => void) {
  const drawn = papers.get(this)?.paper.drawn ?? [];
  done(new Blob([`${drawn.join(' ')} as ${this.width}x${this.height}`], { type: 'image/png' }));
});

export const readCanvas = (canvas: HTMLCanvasElement | null): string =>
  (canvas && papers.get(canvas)?.paper.read()) ?? '';
