// The panel over or beside a terminal, as far as it shows a file or text: opening, loading,
// saving, and keeping the address of the page in step.
import { tick } from 'svelte';
import type { EditorHandle } from './cm-editor';
import { fetchFileText, findGitDiffPath, httpFileError, postFileSave } from './detail-logic';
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

const NO_TEXT: Omit<FileText, 'format'> = { text: '', locked: '' };
const sizeNote = (bytes: number, locked = ''): string => fileSize(bytes) + (locked ? ` · ${locked}` : '');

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

  close(notify = true): void {
    const shown = this.shown;
    if (!shown) return;
    this.loading?.abort();
    this.loading = null;
    this.editor = null;
    this.editing = false;
    this.syncedPath = '';
    if (shown.src) URL.revokeObjectURL(shown.src);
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
    if (result.ok && this.shown?.path === path)
      this.shown = { ...this.shown, text: content, etag: result.etag, detail: fileSize(size ?? 0) };
    return result;
  };

  readonly reload = async (path: string): Promise<{ text: string; etag: string }> => {
    const { text, format, locked, etag, bytes } = await fetchFileText(this.over.url(), this.over.pane(), path);
    if (this.shown?.path === path)
      this.shown = { ...this.shown, text, format, locked, etag, detail: sizeNote(bytes, locked) };
    return { text, etag };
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

  /** `written`: the path as the terminal has it, which the answer was remembered under. */
  show(info: FileInfo, written: string, line = 0, startPreview?: boolean): void {
    const view = viewOf(info),
      { path } = info;
    this.preview = startPreview ?? (view === 'html' ? true : undefined);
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
    this.over.onfile({ path, line, preview: this.preview ?? false });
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

  /** Resolves `false` when the host has no such file to show. */
  readonly openProjectFile = async (path: string, startPreview?: boolean, line = 0): Promise<boolean> => {
    const seq = ++this.seq;
    try {
      const info = await this.files.ask(path);
      if (seq === this.seq && this.over.front() && info) this.show(info, path, line, startPreview);
      return info !== null;
    } catch (e) {
      if (seq === this.seq && this.over.mounted()) this.over.error(errorMessage(e));
      return true;
    }
  };

  /** A file the agent touched: what it changed, if that can be told, or else the file. */
  readonly openRecentFile = async (path: string): Promise<void> => {
    const session = this.over.session();
    if (!session?.branch) {
      void this.openProjectFile(path);
      return;
    }
    const seq = ++this.seq;
    const found = await findGitDiffPath(this.over.url(), this.over.pane(), path, session.task?.started_at);
    if (seq !== this.seq || !this.over.front()) return;
    if (!found) {
      void this.openProjectFile(path);
      return;
    }
    this.close(false);
    const since = found.since ? { since: found.since } : {};
    this.over.ondrawer({ tab: 'changes', dir: '', diff: found.path, ...since });
  };

  /** The page's address names this file, or none. `wanted` tells whether it still does. */
  follow(target: FileRoute | null, wanted: () => boolean): void {
    if (!target) {
      if (this.shown?.path) this.close(false);
      return;
    }
    const { path } = target;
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
          this.show(info, path, target.line, target.preview);
          return;
        }
        this.syncedPath = '';
        this.over.onfile(null);
      } catch {
        if (this.syncedPath === path) this.syncedPath = '';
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
