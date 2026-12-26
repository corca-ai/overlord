// Copying from the terminal to the clipboard of the device this page is open on: what a
// program on the host copies (OSC 52, a tmux buffer), and what is selected on this page.
import { api, record, type Cell } from './protocol';
import { selectedText, selectionBetween, selectionMarks } from './selection';
import type { Grid, Mark, Selection, Wraps } from './selection';
export type { Mark };

/** How long after a key or a released button a program's copy still counts as the answer to it. */
const ASKED = 3000;
/** How long a copy waits to hear which rows are one line. */
const WRAPS = 800;
const NOTE = 1500;
const OFFER = 10_000;

/** `refused`: the browser wants a press of its own before it copies this text. */
export interface CopyNote {
  text: string;
  refused: boolean;
}
interface Screen {
  cellAt: (clientX: number, clientY: number, nearest: boolean) => Cell | null;
  grid: () => Grid | null;
  cellSize: () => { width: number; height: number };
}
interface Options {
  screen: () => Screen | null;
  mark: (marks: readonly Mark[]) => void;
  note: (note: CopyNote | null) => void;
  /** Null if the host cannot tell. */
  wraps?: () => Promise<Wraps | null>;
}
interface Awaited {
  text: string;
  resolve: (text: string) => void;
}

export function copyLabel(text: string): string {
  const lines = text.trimEnd().split('\n').length;
  if (lines > 1) return `${lines} lines`;
  const characters = Array.from(text).length;
  return characters === 1 ? '1 character' : `${characters} characters`;
}

/** Which rows of the pane's screen are one line with the next. Hosts of an older version do not say. */
export async function screenWraps(url: string, pane: string): Promise<Wraps | null> {
  const query = `pane=${encodeURIComponent(pane)}&lines=0&wraps=1`;
  const { wraps } = record(await api(url, `/api/screen?${query}`));
  return Array.isArray(wraps) ? new Map(wraps as [number, number][]) : null;
}

export class TerminalCopy {
  private readonly options: Options;
  private askedAt = -Infinity;
  private last = '';
  private writes = 0;
  private awaited: Awaited | null = null;
  private noteTimer: ReturnType<typeof setTimeout> | undefined;
  private note: CopyNote | null = null;
  private anchor: Cell | null = null;
  private selection: Selection | null = null;
  /** The text of a finished selection. */
  private selected: string | null = null;

  constructor(options: Options) {
    this.options = options;
  }

  private show(note: CopyNote | null): void {
    clearTimeout(this.noteTimer);
    this.note = note;
    this.options.note(note);
    if (note)
      this.noteTimer = setTimeout(
        () => {
          this.show(null);
        },
        note.refused ? OFFER : NOTE,
      );
  }

  private async write(text: string): Promise<void> {
    this.writes++;
    const refused = await navigator.clipboard.writeText(text).then(
      () => false,
      () => true,
    );
    this.show({ text, refused });
  }

  /** The pane was sent a key. */
  readonly typed = (): void => {
    this.clear();
    this.askedAt = performance.now();
    this.last = '';
  };

  /** The pane was sent the release of a button, which is when programs copy what was
   *  dragged over. Safari allows a clipboard write only inside such an event, and the
   *  text is not here yet: the write begins now, and its text follows. If none comes,
   *  the clipboard stays as it was. */
  readonly released = (): void => {
    this.typed();
    const awaited: Awaited = { text: '', resolve: () => undefined };
    const blob = new Promise<Blob>((resolve, reject) => {
      const timer = setTimeout(() => {
        reject(new Error('nothing was copied'));
      }, ASKED);
      awaited.resolve = (text) => {
        clearTimeout(timer);
        resolve(new Blob([text], { type: 'text/plain' }));
      };
    });
    blob.catch(() => undefined);
    this.awaited = awaited;
    void this.writeAwaited(awaited, blob);
  };

  private async writeAwaited(awaited: Awaited, blob: Promise<Blob>): Promise<void> {
    let refused = false;
    try {
      await navigator.clipboard.write([new ClipboardItem({ 'text/plain': blob })]);
    } catch {
      refused = true;
    }
    if (this.awaited === awaited) this.awaited = null;
    if (awaited.text) this.show({ text: awaited.text, refused });
  }

  /** A program on the host copied `text`. It goes to this device's clipboard only just
   *  after this page sent the pane something: a program that copies on its own must not
   *  replace what the person has there. */
  readonly receive = (text: string): void => {
    // One copy can arrive twice: as the sequence, and as the buffer tmux made of it.
    if (!text || text === this.last || performance.now() - this.askedAt > ASKED) return;
    this.last = text;
    const awaited = this.awaited;
    this.awaited = null;
    if (!awaited) {
      void this.write(text);
      return;
    }
    awaited.text = text;
    awaited.resolve(text);
  };

  /** The offer of a refused copy was pressed. */
  readonly accept = (): void => {
    if (this.note) void this.write(this.note.text);
  };

  readonly begin = (x: number, y: number): void => {
    this.clear();
    this.anchor = this.options.screen()?.cellAt(x, y, true) ?? null;
  };

  readonly extend = (x: number, y: number): void => {
    const screen = this.options.screen(),
      grid = screen?.grid(),
      cell = screen?.cellAt(x, y, true);
    if (!grid || !cell || !this.anchor) return;
    this.selection = selectionBetween(grid, this.anchor, cell);
    this.refresh();
  };

  readonly finish = (): void => {
    const text = this.read();
    this.anchor = null;
    if (!text) {
      this.clear();
      return;
    }
    this.selected = text;
    if (this.options.wraps && this.selection!.to.y > this.selection!.from.y)
      void this.writeLines(text, this.options.wraps);
    else void this.write(text);
  };

  /** Copies several rows once the host has said which are one line. The write begins now, while
   *  the browser still allows it. */
  private async writeLines(seen: string, wraps: () => Promise<Wraps | null>): Promise<void> {
    const write = ++this.writes;
    const late = new Promise<null>((resolve) => setTimeout(resolve, WRAPS, null));
    const text = Promise.race([wraps(), late]).then(
      (told) => {
        const grid = this.options.screen()?.grid();
        // The answer is about the screen of now.
        return told && grid && this.selection && this.read() === seen ? selectedText(grid, this.selection, told) : seen;
      },
      () => seen,
    );
    try {
      const blob = text.then((value) => {
        // What was copied since stays.
        if (this.writes !== write) throw new Error('superseded');
        return new Blob([value], { type: 'text/plain' });
      });
      await navigator.clipboard.write([new ClipboardItem({ 'text/plain': blob })]);
      this.show({ text: await text, refused: false });
    } catch {
      if (this.writes === write) await this.write(await text);
    }
  }

  readonly clear = (): void => {
    this.anchor = null;
    this.selected = null;
    if (!this.selection) return;
    this.selection = null;
    this.options.mark([]);
  };

  private read(): string {
    const grid = this.options.screen()?.grid();
    if (!grid || !this.selection || (this.selection.to.y + 1) * grid.cols > grid.cells.length) return '';
    return selectedText(grid, this.selection);
  }

  /** A new frame was drawn: the marks stay only while they cover the text that was selected. */
  readonly refresh = (): void => {
    if (!this.selection) return;
    const screen = this.options.screen(),
      grid = screen?.grid();
    if (!screen || !grid || (this.selected !== null && this.read() !== this.selected)) {
      this.clear();
      return;
    }
    this.options.mark(selectionMarks(this.selection, grid.cols, screen.cellSize()));
  };

  readonly dispose = (): void => {
    this.clear();
    this.awaited = null;
    this.show(null);
  };
}
