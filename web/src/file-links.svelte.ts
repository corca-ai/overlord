// Links on the terminal's screen: the one under the mouse, and the menu of one that was
// pressed. Paths of images and documents open a preview, if the file exists on the host. The
// host is asked about one path, only when the pointer rests on it or it is pressed; the
// answer is remembered briefly.
import { untrack } from 'svelte';
import { computeLinkMenuPosition } from './detail-logic';
import { fileQuery, parseFileInfo, type FileInfo } from './files';
import { sameLink, type Link, type LinkMenu } from './links';
import { api, errorMessage } from './protocol';
import type { SnapshotView } from './terminal';

const FOUND_FOR = 30_000,
  MISSING_FOR = 10_000,
  RESTS = 120,
  NOTE_FOR = 1800,
  REPAINT_PACE = 200,
  REMEMBERED = 64;
type Timer = ReturnType<typeof setTimeout> | undefined;

/** Which files the host has, as far as it was asked lately. */
export class KnownFiles {
  private readonly url: () => string;
  private readonly pane: () => string;
  private readonly files = new Map<string, { info: FileInfo | null; at: number }>();
  private readonly asking = new Map<string, Promise<FileInfo | null>>();

  constructor(url: () => string, pane: () => string) {
    this.url = url;
    this.pane = pane;
  }

  /** The file at a path, `null` for none, `undefined` if the host has not been asked lately. */
  known(path: string): FileInfo | null | undefined {
    const known = this.files.get(path);
    return known && Date.now() - known.at < (known.info ? FOUND_FOR : MISSING_FOR) ? known.info : undefined;
  }

  private learn(path: string, info: FileInfo | null): FileInfo | null {
    if (this.files.size >= REMEMBERED)
      for (const old of this.files.keys()) if (this.known(old) === undefined) this.files.delete(old);
    this.files.set(path, { info, at: Date.now() });
    return info;
  }

  missing(path: string): void {
    this.learn(path, null);
  }

  ask(path: string): Promise<FileInfo | null> {
    let request = this.asking.get(path);
    if (!request) {
      request = this.request(path).finally(() => {
        this.asking.delete(path);
      });
      this.asking.set(path, request);
    }
    return request;
  }

  private async request(path: string): Promise<FileInfo | null> {
    try {
      return this.learn(path, parseFileInfo(await api(this.url(), fileQuery(this.pane(), path, true))));
    } catch (e) {
      // A host that cannot answer (unreachable, or an older daemon) is not asked
      // again at once either: for now the path is not a link.
      this.missing(path);
      throw e;
    }
  }
}

interface Surface {
  view: () => SnapshotView | null;
  /** The screen is live and its cells are those of the pane. */
  remote: () => boolean;
  /** The serial of the last painted frame. */
  painted: () => number;
  /** The terminal's top left corner, and the frame the menu has to stay in. */
  root: () => HTMLElement | undefined;
  frame: () => HTMLElement | undefined;
  open: (info: FileInfo, link: Link) => void;
}

export class ScreenLinks {
  hovered = $state.raw<Link | null>(null);
  menu = $state.raw<LinkMenu | null>(null);
  private mouse: { x: number; y: number } | null = null;
  private frame = 0;
  private lastCell = '';
  private lastPainted = -1;
  private lastUpdate = 0;
  private repaint: Timer;
  private askTimer: Timer;
  private askingAbout = '';
  private menuTimer: Timer;
  private readonly files: KnownFiles;
  private readonly on: Surface;

  constructor(files: KnownFiles, surface: Surface) {
    this.files = files;
    this.on = surface;
  }

  private probe(path: string): void {
    if (this.files.known(path) !== undefined || this.askingAbout === path) return;
    this.forget();
    this.askingAbout = path;
    const ask = async (): Promise<void> => {
      await this.files.ask(path).catch(() => null);
      this.askingAbout = '';
      this.lastPainted = -1;
      this.update();
    };
    // Not for every path the pointer crosses: only one it rests on.
    this.askTimer = setTimeout(() => void ask(), RESTS);
  }

  private forget(): void {
    clearTimeout(this.askTimer);
    this.askingAbout = '';
  }

  private readonly update = (): void => {
    const view = this.on.view(),
      cell = this.on.remote() && this.mouse && view ? view.cellAt(this.mouse.x, this.mouse.y) : null;
    const key = cell ? `${cell.x},${cell.y}` : '';
    if (key === this.lastCell && this.on.painted() === this.lastPainted) return;
    this.lastCell = key;
    this.lastPainted = this.on.painted();
    this.lastUpdate = performance.now();
    const next = this.confirmed(cell && view ? view.linkAt(cell) : null);
    if (!sameLink(this.hovered, next)) this.hovered = next;
  };

  /** A path is a link only once the host has said the file is there. */
  private confirmed(link: Link | null): Link | null {
    if (link?.kind === 'file' && !this.files.known(link.url)) {
      this.probe(link.url);
      return null;
    }
    if (!link || link.kind === 'web') this.forget();
    return link;
  }

  private schedule(): void {
    this.frame ||= requestAnimationFrame(() => {
      this.frame = 0;
      this.update();
    });
  }

  /** After a repaint, which may come many times a second while all links are looked for anew. */
  private scheduleRepainted(): void {
    const wait = this.lastUpdate + REPAINT_PACE - performance.now();
    if (wait <= 0) this.schedule();
    else
      this.repaint ??= setTimeout(() => {
        this.repaint = undefined;
        this.update();
      }, wait);
  }

  private readonly unschedule = (): void => {
    clearTimeout(this.repaint);
    this.repaint = undefined;
    cancelAnimationFrame(this.frame);
    this.frame = 0;
  };

  readonly hover = (e: PointerEvent | null): void => {
    this.mouse = e?.pointerType === 'mouse' ? { x: e.clientX, y: e.clientY } : null;
    if (this.mouse) {
      this.schedule();
      return;
    }
    this.unschedule();
    this.update();
  };

  /** Follows the mouse over an element. */
  watch(node: HTMLElement): () => void {
    const leave = (): void => {
      this.hover(null);
    };
    node.addEventListener('pointermove', this.hover);
    node.addEventListener('pointerleave', leave);
    return () => {
      this.unschedule();
      node.removeEventListener('pointermove', this.hover);
      node.removeEventListener('pointerleave', leave);
    };
  }

  readonly close = (): void => {
    clearTimeout(this.menuTimer);
    this.menu = null;
  };

  stop(): void {
    this.close();
    this.forget();
  }

  openMenu(link: Link, x: number, note = ''): void {
    const boxes = this.on.view()?.linkBoxes(link),
      origin = this.on.root()?.getBoundingClientRect(),
      frame = this.on.frame()?.getBoundingClientRect();
    if (!boxes || !origin || !frame) return;
    const place = computeLinkMenuPosition(boxes, origin.top, frame, x);
    if (!place) return;
    clearTimeout(this.menuTimer);
    this.menu = { link, ...place, note };
  }

  /** A press on a path: the preview, at once if the file is known to be there. */
  async openFile(link: Link, x: number): Promise<void> {
    const known = this.files.known(link.url);
    if (known) {
      this.on.open(known, link);
      return;
    }
    this.openMenu(link, x, 'Checking…');
    const asked = this.menu;
    let info: FileInfo | null = null,
      note = 'File not found';
    try {
      info = await this.files.ask(link.url);
    } catch (e) {
      note = errorMessage(e);
    }
    if (this.menu !== asked || !asked) return; // dismissed, or another link pressed, meanwhile
    if (info) {
      this.close();
      this.on.open(info, link);
      return;
    }
    this.menu = { ...asked, note };
    clearTimeout(this.menuTimer);
    this.menuTimer = setTimeout(() => {
      if (this.menu?.link === asked.link) this.close();
    }, NOTE_FOR);
    this.update();
  }

  /** Each frame can move, change or remove what the pointer and the menu refer to. */
  repainted(remote: boolean): void {
    const shown = untrack(() => this.menu);
    if (!this.mouse && !shown) return;
    this.scheduleRepainted();
    if (!shown) return;
    const links = remote ? this.on.view()?.links() : undefined;
    if (!links?.some((link) => sameLink(link, shown.link))) this.close();
  }
}
