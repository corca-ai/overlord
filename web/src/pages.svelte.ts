// Where the page is: the list, a terminal and what is open beside it, or a file on its own, in step
// with the address and with Back and Forward. A dialog lies over any of them.
import { same, type Deck } from './deck.svelte.ts';
import type { Fleet, NewTerminal, Selection } from './fleet.svelte.ts';
import { isHostOnline, type Host } from './host-state';
import { record, type Peer, type Session } from './protocol';
import {
  filePagePath,
  layListUnder,
  parseDrawerQuery,
  parseFilePage,
  parseFileQuery,
  parseRoute,
  syncHistory,
  terminalPath,
  wentBack,
  type DrawerRoute,
  type FileRoute,
} from './route';
import { selectionDirection } from './tree-order';

type Direction = -1 | 0 | 1;
/** How long a browser may take to go back before the list is shown without it. */
const BACK_LIMIT = 1000;

interface Frame {
  fleet: Fleet;
  deck: Deck;
  navigation: () => readonly { h: Peer; s: Session }[];
  index: () => number;
  /** The list lies beside the terminals, at a desk. */
  wide: () => boolean;
  /** A terminal turns to the one chosen from the list. */
  turns: () => boolean;
  /** This terminal is left, for another one or for the list. */
  left: (from: Selection | null, switching: boolean) => void;
  /** The list is all there is again. */
  listed: () => void;
  /** The keyboard goes back to where it was. */
  dialogClosed: () => void;
}
interface Creation {
  host: Host;
  kind: NewTerminal['kind'];
  basis: Session | null;
}
interface FilePage {
  url: string;
  name: string;
  file: FileRoute;
}
const held = (name: string): unknown => record(history.state ?? {})[name];
const keyOf = (host: string, pane: string): string => `${host}|${pane}`;

export class Pages {
  selected = $state<Selection | null>(null);
  /** What is open beside the terminal in front. */
  file = $state<FileRoute | null>(null);
  drawer = $state<DrawerRoute | null>(null);
  alone = $state.raw<FilePage | null>(null);
  settings = $state(false);
  creation = $state<Creation | null>(null);
  /** The files left open beside the other terminals. */
  private readonly files = new Map<string, FileRoute>();
  /** On the way to the list, past the terminals that were open before. */
  private leaving = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly frame: Frame;

  constructor(frame: Frame) {
    this.frame = frame;
  }

  private select(next: Selection | null, direction: Direction = 0): void {
    const { selected } = this,
      { fleet, deck } = this.frame;
    if (selected?.host.url === next?.host.url && selected?.pane === next?.pane) return;
    this.frame.left(selected, next !== null);
    if (!next) fleet.releaseViewports();
    deck.enter(next, direction);
    this.selected = next;
    if (next) fleet.markSeen(next.host, next.pane);
    else if (!document.hidden) this.frame.listed();
  }

  /** The address names the terminal in front and what is open beside it. */
  private write({ host, pane }: Selection, replace = false, more: object = {}): void {
    const state = { detail: true, host: host.name, pane, ...more };
    syncHistory(terminalPath(host.name, pane, this.file, this.drawer), state, replace);
  }

  showFile(target: Selection, file: FileRoute | null, replace = false): void {
    if (!same(target, this.selected)) return;
    // A file opened from the file browser remembers the listing it came from, so that closing it returns there.
    const listing = held('drawer');
    const from = this.drawer ? location.search : typeof listing === 'string' ? listing : '';
    this.keep(target, file);
    this.file = file;
    this.drawer = file ? null : parseDrawerQuery(from);
    this.write(target, replace, file && from ? { drawer: from } : {});
  }

  showDrawer(target: Selection, drawer: DrawerRoute | null, replace = false): void {
    if (!same(target, this.selected)) return;
    if (drawer) {
      this.file = null;
      this.keep(target, null);
    }
    this.drawer = drawer;
    this.write(target, replace);
  }

  private keep({ host, pane }: Selection, file: FileRoute | null): void {
    if (file) this.files.set(keyOf(host.name, pane), file);
    else this.files.delete(keyOf(host.name, pane));
  }

  private resume({ host, pane }: Selection): void {
    this.drawer = null;
    this.file = this.files.get(keyOf(host.name, pane)) ?? null;
  }

  open(host: Host, pane: string): void {
    const target = { host, pane },
      from = this.selected;
    if (!same(from, target)) this.resume(target);
    const to = this.frame.navigation().findIndex((row) => row.h.name === host.name && row.s.pane === pane);
    const direction = selectionDirection(this.frame.index(), to);
    const turn = from && direction !== 0 && this.frame.turns();
    this.select(target, turn ? direction : 0);
    if (turn) this.frame.deck.turnTo(from, target, direction);
    this.write(target);
  }

  /** Goes where a notification leads, if this page can by itself. */
  readonly openPath = (path: string): boolean => {
    const route = parseRoute(path),
      host = route ? this.frame.fleet.byName(route.host) : undefined;
    if (!route || !host || this.alone) return false;
    this.closeDialog();
    this.open(host, route.pane);
    return true;
  };

  /** To the terminal beside this one. */
  turn(direction: -1 | 1): void {
    const { deck } = this.frame,
      next = deck.neighbor(direction);
    if (!next) return;
    this.resume(next);
    deck.commit(next);
    this.select(next, direction);
    this.write(next);
  }

  private showList(): void {
    this.leaving = false;
    clearTimeout(this.timer);
    this.select(null);
    syncHistory('/', { list: true }, true);
  }

  back(): void {
    this.file = this.drawer = null;
    if (held('detail') !== true) {
      this.showList();
      return;
    }
    this.leaving = true;
    history.back();
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      if (this.leaving && !this.frame.fleet.stopped) this.showList();
    }, BACK_LIMIT);
  }

  get dialogOpen(): boolean {
    return this.settings || this.creation !== null;
  }

  closeDialog(): void {
    this.settings = false;
    this.creation = null;
    this.frame.dialogClosed();
  }

  /** The browser went back or forward. From a dialog that leads out of it, not to another page behind it. */
  readonly traveled = (): void => {
    const back = wentBack(),
      dialog = this.dialogOpen;
    if (this.leaving) {
      this.showList();
      return;
    }
    if (dialog) this.closeDialog();
    if (dialog && back) history.forward();
    else this.follow();
  };

  /** `/f/<host>?file=…`: a file of a known host, on a page that belongs to no terminal. */
  private filePage(): FilePage | null {
    const name = parseFilePage(location.pathname),
      host = name === null ? undefined : this.frame.fleet.byName(name);
    const file = host ? parseFileQuery(location.search) : null;
    return host && file ? { url: host.url, name: host.name, file } : null;
  }

  /** Shows what the address names. `first`: the page was opened by it. */
  follow(first = false): void {
    this.alone = this.filePage();
    const route = parseRoute(location.pathname),
      host = route ? this.frame.fleet.byName(route.host) : undefined;
    if (!route || !host) {
      if (first) return;
      this.file = this.drawer = null;
      this.select(null);
      return;
    }
    const target = { host, pane: route.pane };
    if (first && !this.frame.wide() && held('detail') !== true)
      layListUnder({ detail: true, host: host.name, pane: route.pane });
    this.file = parseFileQuery(location.search);
    this.keep(target, this.file);
    this.drawer = this.file ? null : parseDrawerQuery(location.search);
    this.select(target);
  }

  turnPage(file: FileRoute, replace = false): void {
    if (!this.alone) return;
    syncHistory(filePagePath(this.alone.name, file), { file: true }, replace);
    if (!replace) this.alone = { ...this.alone, file };
  }

  closePage(): void {
    this.alone = null;
    syncHistory('/', { list: true });
    this.frame.fleet.askAll();
  }

  askToCreate(host: Host | undefined, kind: Creation['kind'], basis: Session | null): boolean {
    if (!host || !isHostOnline(host) || this.frame.fleet.moving) return false;
    this.creation = { host, kind, basis };
    return true;
  }

  async create(options: NewTerminal): Promise<void> {
    const asked = this.creation;
    if (!asked) return;
    const { host } = asked,
      before = this.selected;
    if (before?.host.name === host.name) this.select(null);
    const pane = await this.frame.fleet.create(host, options).catch((e: unknown) => {
      if (!this.selected && this.creation === asked) this.select(before);
      throw e;
    });
    // Whoever has gone elsewhere meanwhile is not called back.
    if (this.creation !== asked) return;
    this.creation = null;
    this.open(host, pane);
  }

  stop(): void {
    clearTimeout(this.timer);
  }
}
