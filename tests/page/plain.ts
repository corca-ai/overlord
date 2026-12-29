// For modules that decide and do not draw: the few things of a browser such code asks about, without
// a document. Import it before them. Whatever needs elements belongs in a component, or in `browser.ts`.
import './svelte-loader';

export const device = { touch: false, width: 1400 };
const tab = new EventTarget();
const paper = new EventTarget();
export const looked = { hidden: false, focused: true };
const kept = new Map<string, string>();

const storage = {
  getItem: (name: string) => kept.get(name) ?? null,
  setItem: (name: string, value: string) => void kept.set(name, value),
  removeItem: (name: string) => void kept.delete(name),
  clear: () => {
    kept.clear();
  },
};
/** `Object.keys(localStorage)` lists what is kept. */
export const localStore = new Proxy(storage, {
  ownKeys: () => [...kept.keys()],
  getOwnPropertyDescriptor: (_, name) =>
    kept.has(String(name)) ? { value: kept.get(String(name)), enumerable: true, configurable: true } : undefined,
});

/** The entries of one tab. Like a browser, it tells of a step in them a moment later. */
class Entries {
  private list: { url: string; state: unknown }[] = [{ url: '/', state: null }];
  private at = 0;
  /** Steps are not made before a test does it. */
  steps: (() => void)[] | null = null;

  start(url: string): void {
    this.list = [{ url, state: null }];
    this.at = 0;
    this.steps = null;
  }
  get url(): string {
    return this.list[this.at]!.url;
  }
  get length(): number {
    return this.list.length;
  }
  get state(): unknown {
    return this.list[this.at]!.state;
  }
  pushState(state: unknown, _: string, url: string): void {
    this.list = [...this.list.slice(0, ++this.at), { url, state }];
  }
  replaceState(state: unknown, _: string, url: string): void {
    this.list[this.at] = { url, state };
  }
  private go(by: number): void {
    if (!this.list[this.at + by]) return;
    const step = (): void => {
      this.at += by;
      tab.dispatchEvent(new Event('popstate'));
    };
    if (this.steps) this.steps.push(step);
    else step();
  }
  back(): void {
    this.go(-1);
  }
  forward(): void {
    this.go(1);
  }
}
export const entries = new Entries();

const address = {
  get pathname() {
    return new URL(entries.url, 'http://localhost').pathname;
  },
  get search() {
    return new URL(entries.url, 'http://localhost').search;
  },
  hostname: 'localhost',
};
const listening = (target: EventTarget) => ({
  addEventListener: target.addEventListener.bind(target),
  removeEventListener: target.removeEventListener.bind(target),
  dispatchEvent: target.dispatchEvent.bind(target),
});
const page = {
  ...listening(paper),
  get hidden() {
    return looked.hidden;
  },
  hasFocus: () => looked.focused,
  activeElement: null,
};
const media: Record<string, () => boolean> = {
  '(pointer: coarse)': () => device.touch,
  '(min-width: 900px)': () => device.width >= 900,
};

const globals: Record<string, unknown> = {
  ...listening(tab),
  document: page,
  HTMLElement: class {},
  history: entries,
  location: address,
  localStorage: localStore,
  requestAnimationFrame: (draw: (at: number) => void) => setTimeout(() => draw(performance.now()), 16),
  cancelAnimationFrame: (frame: ReturnType<typeof setTimeout>) => {
    clearTimeout(frame);
  },
  matchMedia: (query: string) => ({ matches: media[query]?.() ?? false }),
};
for (const [name, value] of Object.entries(globals))
  Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
Object.defineProperty(globalThis, 'innerWidth', { get: () => device.width, configurable: true });
Object.defineProperty(globalThis, 'window', { value: globalThis, configurable: true });

/** The page is looked at, or not. */
export function hide(hidden: boolean): void {
  looked.hidden = hidden;
  paper.dispatchEvent(new Event('visibilitychange'));
}
