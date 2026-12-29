// The panel over or beside a terminal, as far as it shows a file or text: opening, loading,
// saving, and keeping the address of the page in step.
import { tick } from 'svelte';
import type { EditorHandle } from './cm-editor';
import { fetchFileText, findGitDiffPath, httpFileError, postFileSave } from './detail-logic';
import { isCoarsePointer } from './dom-guards';
import { drawerMemory } from './drawer-memory';
import { decodeFile, encodeFile, type FileText } from './file-text';
import type { KnownFiles } from './file-links.svelte.ts';
import {
  baseName,
  fileQuery,
  fileSize,
  opensInTab,
  shownType,
  viewOf,
  viewUrl,
  type FileInfo,
  type SaveResult,
  type Shown,
} from './files';
import { api, errorMessage, parseSnapshot, type Session } from './protocol';
import type { DrawerRoute, FileRoute } from './route';

const LOAD_LIMIT = 30_000;
interface Terminal {
  url: () => string;
  pane: () => string;
  session: () => Session | null;
  /** The terminal is on the page, and the one in front. */
  front: () => boolean;
  mounted: () => boolean;
  /** The panel covers the terminal, which is inert until the panel is gone. */
  covered: () => boolean;
  textarea: () => HTMLTextAreaElement | undefined;
  /** Something is about to take the terminal's place: what is being typed goes out first. */
  leaving: () => void;
  onfile: (file: FileRoute | null, replace?: boolean) => void;
  ondrawer: (drawer: DrawerRoute) => void;
  error: (message: string) => void;
}

/** Makes the change that brings a file on screen, maybe a moment later. */
type Appear = (change: () => void) => void;
const atOnce: Appear = (change) => {
  change();
};

const NO_TEXT: Omit<FileText, 'format'> = { text: '', locked: '' };
const sizeNote = (bytes: number, locked = ''): string => fileSize(bytes) + (locked ? ` · ${locked}` : '');

/** Under a finger a file is opened to be read, without the keyboard. Rendered, a document has no lines to go to. */
function readFirst(info: FileInfo, line: number): true | undefined {
  const view = viewOf(info);
  const read = isCoarsePointer() && info.kind === 'text' && !(view === 'markdown' && line);
  return view === 'html' || read || undefined;
}

export class FilePanel {
  shown = $state.raw<Shown | null>(null);
  editing = $state(false);
  /** Whether the file opens as a preview rather than in the editor, if that was decided. */
  preview = $state<boolean | undefined>(undefined);
  editor: EditorHandle | null = null;
  private loading: AbortController | null = null;
  /** The terminal had the keyboard when the panel opened, and gets it back. */
  private refocus = false;
  private syncedPath = '';
  private seq = 0;
  private readonly files: KnownFiles;
  private readonly over: Terminal;

  constructor(files: KnownFiles, over: Terminal) {
    this.files = files;
    this.over = over;
  }

  /** The file is only read. On its way, it is taken to be if it was asked for that way: the keyboard must not come and go. */
  get read(): boolean {
    return this.shown !== null && !this.editing && (this.shown.status !== 'loading' || this.preview === true);
  }

  /** What is being asked for is not wanted any more. */
  forget(): void {
    this.seq++;
  }

  close(notify = true): void {
    this.forget();
    const shown = this.shown;
    if (!shown) return;
    this.loading?.abort();
    this.loading = null;
    this.editor = null;
    this.editing = false;
    this.syncedPath = '';
    for (const url of [shown.src, shown.fresh]) if (url) URL.revokeObjectURL(url);
    this.shown = null;
    if (notify && shown.path) this.over.onfile(null);
    this.focusBack();
  }

  private focusBack(): void {
    const back = (): void => {
      if (this.refocus && this.over.front()) this.over.textarea()?.focus({ preventScroll: true });
    };
    if (!this.over.covered()) {
      back();
      return;
    }
    // Covered, the terminal is inert until the panel is gone. Let go of the editor before it is removed.
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    void tick().then(back);
  }

  readonly save = async (path: string, content: string, expectedEtag?: string, force = false): Promise<SaveResult> => {
    const file = this.shown;
    if (file?.path !== path || file.locked) throw new Error('This file cannot be saved');
    const { result, size } = await postFileSave(this.over.url(), {
      pane: this.over.pane(),
      path,
      content: encodeFile(content, file.format),
      expectedEtag,
      force,
    });
    // One that is being opened anew brings its own text.
    if (result.ok && this.shown?.path === path && this.shown.status === 'ready')
      this.shown = { ...this.shown, text: content, etag: result.etag, detail: fileSize(size ?? 0) };
    return result;
  };

  readonly reload = async (path: string): Promise<{ text: string; etag: string }> => {
    const page = this.shown?.path === path && this.shown.view === 'html';
    // The address of a page is good only until its host restarts.
    const [{ bytes, ...read }, info] = await Promise.all([
      fetchFileText(this.over.url(), this.over.pane(), path),
      page ? this.files.ask(path) : null,
    ]);
    const shown = this.shown;
    if (shown?.path === path && shown.status === 'ready') {
      if (shown.fresh) URL.revokeObjectURL(shown.fresh);
      const blob = new Blob([bytes], { type: shown.blob?.type ?? '' });
      const tabUrl = info ? viewUrl(this.over.url(), this.over.pane(), path, info.viewToken) : (shown.tabUrl ?? '');
      const detail = sizeNote(bytes.byteLength, read.locked);
      this.shown = { ...shown, ...read, blob, fresh: URL.createObjectURL(blob), tabUrl, detail };
    }
    return { text: read.text, etag: read.etag };
  };

  /** Opens the panel in place of whatever it showed. Keys belong to it while it is open, not to the agent behind it. */
  private open(shown: Shown): Shown {
    this.close(false);
    this.over.leaving();
    const textarea = this.over.textarea();
    this.refocus = document.activeElement === textarea;
    if (this.refocus) textarea?.blur();
    return (this.shown = shown);
  }

  private async load(info: FileInfo, written: string, opened: Shown): Promise<void> {
    const request = new AbortController();
    this.loading = request;
    const timeout = setTimeout(() => {
      request.abort();
    }, LOAD_LIMIT);
    try {
      const address = this.over.url() + fileQuery(this.over.pane(), info.path);
      const response = await fetch(address, { signal: request.signal });
      if (response.status === 404) this.files.missing(written);
      if (!response.ok) throw new Error(httpFileError(response.status));
      const bytes = await response.arrayBuffer(),
        blob = new Blob([bytes], { type: shownType(info) });
      const read = info.kind === 'text' ? decodeFile(bytes) : NO_TEXT;
      const detail = sizeNote(bytes.byteLength, read.locked);
      const etag = response.headers.get('ETag') ?? '';
      if (this.shown === opened)
        this.shown = { ...opened, status: 'ready', src: URL.createObjectURL(blob), blob, ...read, detail, etag };
    } catch (e) {
      this.fail(opened, request.signal.aborted ? 'Timed out' : errorMessage(e));
    } finally {
      clearTimeout(timeout);
      if (this.loading === request) this.loading = null;
    }
  }

  private fail(opened: Shown, note: string): void {
    if (this.shown === opened) this.shown = { ...opened, status: 'failed', note };
  }

  /** `written`: the path as the terminal has it, which the answer was remembered under.
   *  `replace`: the page's address names the file already, maybe by another path. */
  show(
    info: FileInfo,
    written: string,
    line = 0,
    how: { preview?: boolean | undefined; replace?: boolean } = {},
  ): void {
    const view = viewOf(info),
      { path } = info;
    this.preview = how.preview ?? readFirst(info, line);
    const opened = this.open({
      title: baseName(path),
      detail: fileSize(info.size),
      path,
      mime: info.mime,
      view,
      status: 'loading',
      note: '',
      src: '',
      tabUrl: view === 'html' ? viewUrl(this.over.url(), this.over.pane(), path, info.viewToken) : '',
      blob: null,
      text: '',
      line,
      tab: opensInTab(info),
      bottom: false,
    });
    this.syncedPath = path;
    this.over.onfile({ path, line, preview: this.preview ?? false }, how.replace);
    if (info.previewable) void this.load(info, written, opened);
    else this.fail(opened, `Too large to preview (${fileSize(info.size)})`);
  }

  /** The terminal's recent text as text, to select and copy: the canvas has none.
   *  Wrapped lines come joined, as they were written. */
  readonly showScreenText = async (): Promise<void> => {
    const empty = { title: 'Terminal text', detail: '', path: '', note: '', src: '', blob: null, text: '' };
    const opened = this.open({ ...empty, view: 'text', status: 'loading', line: 0, tab: false, bottom: true });
    try {
      const answer = await api(this.over.url(), `/api/screen?pane=${encodeURIComponent(this.over.pane())}&lines=2000`);
      const text = parseSnapshot(answer).text.replace(/\s+$/, '');
      const detail = `${text ? text.split('\n').length : 0} lines`;
      if (this.shown === opened) this.shown = { ...opened, status: 'ready', text, detail };
    } catch (e) {
      this.fail(opened, errorMessage(e));
    }
  };

  /** Nothing else was asked for since, and the terminal is still in front. */
  private awaits(seq: number): boolean {
    return seq === this.seq && this.over.front();
  }

  /** Resolves `false` when the host has no such file to show. */
  readonly openProjectFile = async (
    path: string,
    startPreview?: boolean,
    line = 0,
    appear = atOnce,
  ): Promise<boolean> => {
    const seq = ++this.seq;
    try {
      const info = await this.files.ask(path);
      if (info && this.awaits(seq))
        appear(() => {
          if (this.awaits(seq)) this.show(info, path, line, { preview: startPreview });
        });
      return info !== null;
    } catch (e) {
      if (seq === this.seq && this.over.mounted()) this.over.error(errorMessage(e));
      return true;
    }
  };

  /** A file the agent touched: what it changed, if that can be told, or else the file. */
  readonly openRecentFile = async (path: string, appear = atOnce): Promise<void> => {
    const session = this.over.session();
    if (!session?.branch) {
      void this.openProjectFile(path, undefined, 0, appear);
      return;
    }
    const seq = ++this.seq;
    const found = await findGitDiffPath(this.over.url(), this.over.pane(), path, session.task?.started_at);
    if (!this.awaits(seq)) return;
    if (!found) {
      void this.openProjectFile(path, undefined, 0, appear);
      return;
    }
    const since = found.since ? { since: found.since } : {};
    appear(() => {
      if (!this.awaits(seq)) return;
      this.close(false);
      this.over.ondrawer({ tab: 'changes', dir: '', diff: found.path, ...since });
    });
  };

  /** From the open file to a folder of the project, or to the changes, in the file browser. */
  readonly browse = (dir: string, tab: DrawerRoute['tab'] = 'files'): void => {
    const memory = drawerMemory(this.over.url(), this.over.pane());
    memory.search = '';
    memory.resuming = false;
    memory.file = this.shown?.path ?? memory.file;
    this.close(false);
    this.over.ondrawer({ tab, dir, diff: '' });
  };

  /** To another line of the file that is open. */
  private goTo(line: number): void {
    const shown = this.shown;
    if (!line || shown?.status !== 'ready' || shown.line === line) return;
    this.shown = { ...shown, line };
    this.editor?.goTo(line);
  }

  /** The page's address names this file, or none. `wanted` tells whether it still does. */
  follow(target: FileRoute | null, wanted: () => boolean): void {
    if (!target) {
      if (this.shown?.path) this.close(false);
      return;
    }
    const { path } = target;
    if (this.shown?.path === path) this.goTo(target.line);
    if (this.shown?.path === path || this.syncedPath === path) return;
    this.syncedPath = path;
    const open = async (): Promise<void> => {
      try {
        const info = await this.files.ask(path);
        if (!wanted()) {
          if (this.syncedPath === path) this.syncedPath = '';
          return;
        }
        if (info) {
          this.show(info, path, target.line, { preview: target.preview, replace: true });
          return;
        }
        this.syncedPath = '';
        this.over.onfile(null);
      } catch (e) {
        if (this.syncedPath === path) this.syncedPath = '';
        if (wanted()) this.over.error(errorMessage(e));
      }
    };
    void open();
  }

  /** The reader switched between the preview and the editor. */
  readonly previewChanged = (preview: boolean): void => {
    this.preview = preview;
    const shown = this.shown;
    if (shown?.path) this.over.onfile({ path: shown.path, line: shown.line, preview }, true);
  };
}
