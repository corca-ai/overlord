// The whole app, mounted in this process: real components and the real terminal engine
// on a virtual document, against hosts that are played by the test.
import './svelte-loader';
import { device, readCanvas, screenSize } from './browser';
import { FakeHost, Stream, type FakeSession } from './host';

// Only now: the loader decides which build of Svelte this is.
const { flushSync, mount, unmount } = await import('svelte');
const { default: App } = await import('../../web/src/App.svelte');

export interface PageOptions {
  /** Sessions by host; the first host serves the page. */
  hosts: Record<string, FakeSession[]>;
  path?: string;
  desktop?: boolean;
  /** Touched, and wide enough for the list beside the terminal. */
  tablet?: boolean;
  /** The hosts send their sessions as they change. */
  feeds?: boolean;
  /** Terminals turn as they are switched. Off, as if the reader had asked for less motion. */
  motion?: boolean;
}

const { setTimeout: later } = globalThis;
/** Time of its own, also while a test has stopped the page's. */
export const pause = (ms: number): Promise<void> => new Promise((resolve) => later(resolve, ms));

/** Waits for what the page does by itself; says what was missing if it does not come. */
export async function until<T>(what: string, check: () => T, limit = 3000): Promise<NonNullable<T>> {
  const end = performance.now() + limit;
  for (;;) {
    flushSync();
    const found = check();
    if (found) return found;
    if (performance.now() > end) throw new Error(`never happened: ${what}\n${document.body.textContent ?? ''}`);
    await pause(5);
  }
}

export class Page {
  readonly hosts: Record<string, FakeHost> = {};
  private readonly app: Record<string, unknown>;

  constructor(options: PageOptions) {
    device.touch = !options.desktop;
    device.motion = options.motion ?? false;
    Object.assign(
      screenSize,
      options.desktop || options.tablet ? { width: 1400, height: 900 } : { width: 390, height: 800 },
    );
    localStorage.clear();
    history.replaceState(null, '', options.path ?? '/');
    Object.entries(options.hosts).forEach(([name, sessions], index) => {
      this.hosts[name] = new FakeHost(name, index ? `https://${name}.example` : '', sessions);
      this.hosts[name].feeds = options.feeds ?? false;
    });
    const [first, ...others] = Object.values(this.hosts);
    first!.peers = [first!, ...others].map(({ name, url }) => ({ name, url }));
    document.body.innerHTML = '<div id="app"></div>';
    this.app = mount(App, { target: document.getElementById('app')! });
  }

  async close(): Promise<void> {
    this.hide(false);
    await unmount(this.app);
    FakeHost.all.clear();
    Stream.open.clear();
  }

  find(selector: string): HTMLElement | null {
    return document.querySelector<HTMLElement>(selector);
  }

  /** The control a person would call by this name. */
  named(name: string): HTMLElement | null {
    const all = [...document.querySelectorAll<HTMLElement>('button, input, textarea, select, [aria-label]')];
    return all.find((e) => (e.getAttribute('aria-label') ?? e.textContent ?? '').trim() === name) ?? null;
  }

  /** The panes of the list, top to bottom. */
  rows(): string[] {
    return [...document.querySelectorAll<HTMLElement>('[data-tree-id]')].map((row) => row.dataset['treeId'] ?? '');
  }

  row(id: string): HTMLElement | null {
    return this.find(`[data-tree-id="${id}"]`);
  }

  /** The terminal in front; the ones behind it are parked. */
  terminal(): HTMLElement | null {
    return this.find('#detail:not(.parked)');
  }

  /** What the canvas of the terminal in front shows. */
  screen(): string {
    return readCanvas(this.terminal()?.querySelector('canvas') ?? null);
  }

  async click(what: string): Promise<void> {
    const node = await until(`a control ${what}`, () => this.named(what) ?? this.row(what));
    node.click();
    flushSync();
  }

  /** Taps keys of Overlord's own keyboard by their labels. */
  async tap(...keys: string[]): Promise<void> {
    for (const label of keys) await this.hold(label, 0);
  }

  /** Taps a key, holds it for `ms`, moves the finger by each of `moves` from there, and lets go. */
  async hold(label: string, ms: number, ...moves: [number, number][]): Promise<void> {
    const key = await until(`the key ${label}`, () => this.key(label));
    const touch = { bubbles: true, cancelable: true, pointerId: 1, pointerType: 'touch' };
    key.dispatchEvent(new PointerEvent('pointerdown', touch));
    if (ms) await pause(ms);
    for (const [clientX, clientY] of moves)
      key.dispatchEvent(new PointerEvent('pointermove', { ...touch, clientX, clientY }));
    key.dispatchEvent(new PointerEvent('pointerup', touch));
    flushSync();
  }

  /** A key of that keyboard, by its label. */
  key(label: string): HTMLElement | undefined {
    const front = (key: HTMLElement): string =>
      key.querySelector('.vkb-cube-front > span:last-child')?.textContent ?? '';
    return [...document.querySelectorAll<HTMLElement>('.vkb-dock button')].find(
      (key) => key.getAttribute('aria-label') === label || (front(key) || key.textContent?.trim()) === label,
    );
  }

  /** Drags one finger over the terminal in front and lets go. */
  swipe(from: number, to: number): void {
    this.drag(from, to)();
  }

  private touch(surface: Element, type: string, clientX: number): void {
    const touch = { pointerId: 7, pointerType: 'touch', clientX, clientY: 300 };
    surface.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, ...touch }));
    flushSync();
  }

  /** The same, with the finger still down; the answer lets go. */
  drag(from: number, to: number): () => void {
    const surface = this.terminal()!.querySelector('.terminal-surface')!;
    this.touch(surface, 'pointerdown', from);
    this.touch(surface, 'pointermove', (from + to) / 2);
    this.touch(surface, 'pointermove', to);
    return () => this.touch(surface, 'pointerup', to);
  }

  /** The window becomes another size, as when a phone is turned. */
  resize(width: number, height: number): void {
    Object.assign(screenSize, { width, height });
    window.dispatchEvent(new Event('resize'));
  }

  /** How the list is shown: `full`, or `rail`, a strip beside a terminal. */
  list(): string {
    return this.find('#listpane')?.dataset['side'] ?? '';
  }

  hide(hidden: boolean): void {
    Object.defineProperty(document, 'hidden', { value: hidden, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
    flushSync();
  }

  press(
    key: string,
    target: EventTarget = document.activeElement ?? document.body,
    more: KeyboardEventInit = {},
  ): void {
    target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...more }));
    flushSync();
  }
}
