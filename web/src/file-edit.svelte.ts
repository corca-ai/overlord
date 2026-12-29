// The open file as it is read and edited: which view of it is shown, what was typed into it and not
// saved yet, and what becomes of that when the file changes, is read again or is left.
import type { EditorHandle } from './cm-editor';
import { draftOf, dropDraft, keepDraft } from './drafts';
import type { SaveResult, Shown } from './files';
import { errorMessage } from './protocol';

const HTML_SOURCE_LIMIT = 2 * 1024 * 1024;

interface Read {
  text: string;
  etag: string;
}
interface Desk {
  shown: () => Shown;
  host: () => string;
  touch: boolean;
  /** Whether the file is to be read first, if that was decided. */
  preview: () => boolean | undefined;
  /** An extension draws this file. */
  drawn: () => boolean;
  /** Without them the file is only shown. */
  save: () => ((path: string, content: string, etag?: string, force?: boolean) => Promise<SaveResult>) | undefined;
  reload: () => ((path: string) => Promise<Read>) | undefined;
  /** Opens it anew: a picture has no text to be read again. */
  reopen: (path: string) => unknown;
  close: () => void;
}

export class FileEdit {
  /** The rendered view of a document; under a finger, also code that is only read. */
  previewing = $state(false);
  draft = $state('');
  private saved = $state('');
  private etag = $state('');
  saving = $state(false);
  note = $state('');
  /** Somebody else has changed the file meanwhile. */
  conflict = $state(false);
  /** What would cost the changes, and waits for an answer. */
  confirm = $state<'' | 'close' | 'reload'>('');
  /** Another one for each time the file is read. */
  revision = $state(Date.now());
  editor: Pick<EditorHandle, 'getValue' | 'setValue'> | null = null;
  private opened = '';
  private chosen = false;
  private closed = false;
  /** Which save or refresh is waited for: that of a file left before must not hold up this one. */
  private job = 0;
  private noteTimer: ReturnType<typeof setTimeout> | undefined;
  private readonly desk: Desk;

  constructor(desk: Desk) {
    this.desk = desk;
  }

  private get shown(): Shown {
    return this.desk.shown();
  }
  get ready(): boolean {
    return this.shown.status === 'ready';
  }
  /** HTML is shown as its source too, unless it is too much. */
  private get source(): boolean {
    const { view, blob, text } = this.shown;
    return view === 'html' && this.ready && (blob?.size ?? text.length) <= HTML_SOURCE_LIMIT;
  }
  private get codeViewable(): boolean {
    const { view, path } = this.shown;
    return this.ready && path !== '' && (['markdown', 'code', 'text'].includes(view) || this.source);
  }
  get editable(): boolean {
    return this.codeViewable && Boolean(this.desk.save()) && !this.shown.locked;
  }
  private get canRender(): boolean {
    return this.ready && (this.shown.view === 'markdown' || this.source || this.desk.drawn());
  }
  get showCode(): boolean {
    return this.codeViewable && !(this.previewing && this.canRender);
  }
  /** Code has no other look to be read in. Under a finger it is shown as in the editor, but without the keyboard. */
  get readingCode(): boolean {
    return this.desk.touch && this.editable && this.showCode && this.previewing;
  }
  get editing(): boolean {
    return this.editable && this.showCode && !this.readingCode;
  }
  /** What the other view of the file is called, if it has one. */
  get otherView(): 'Edit' | 'Preview' | 'Read' | '' {
    if (!this.canRender && !(this.desk.touch && this.editable)) return '';
    return this.previewing ? 'Edit' : this.canRender ? 'Preview' : 'Read';
  }
  get dirty(): boolean {
    return this.editable && this.draft !== this.saved;
  }

  toggleView(): void {
    this.chosen = true;
    this.previewing = !this.previewing;
    if (this.previewing) this.revision = Date.now();
  }

  /** An extension has turned up that draws the file. */
  preferDrawn(): void {
    if (this.desk.preview() === undefined && this.desk.drawn() && !this.chosen && !this.dirty) this.previewing = true;
  }

  /** The panel shows what it shows now. True if that is another file, or the same opened anew. */
  follow(): boolean {
    const { src, text, path } = this.shown;
    const opened = src !== this.opened;
    if (opened) this.startOver();
    // While a save is on its way, its answer decides what counts as saved.
    if (this.ready && this.saved !== text && !this.dirty && (opened || !this.saving || !path)) {
      this.draft = this.saved = text;
      this.etag = this.shown.etag ?? '';
      // Read again while something was typed that has been undone since: the editor still has the old text.
      if (!opened && this.editor && this.editor.getValue() !== text) this.editor.setValue(text);
    }
    if (opened) this.restore();
    return opened;
  }

  private startOver(): void {
    this.job++;
    this.saving = this.chosen = this.conflict = false;
    this.opened = this.shown.src;
    this.previewing = this.desk.preview() ?? this.shown.view === 'html';
    this.draft = this.saved = this.note = this.confirm = '';
    this.etag = this.shown.etag ?? '';
    this.revision = Date.now();
  }

  /** What was typed into this file before the panel showed something else. */
  private restore(): void {
    const { path, text } = this.shown,
      host = this.desk.host();
    const kept = this.editable ? draftOf(host, path) : undefined;
    if (!kept) return;
    if (kept.text === text) {
      dropDraft(host, path);
      return;
    }
    this.draft = kept.text;
    this.saved = text;
    this.etag = kept.etag;
    keepDraft(host, path, kept);
    this.say('Unsaved changes restored', 2500);
  }

  readonly edited = (next: string): void => {
    if (!this.editable) return;
    this.draft = next;
    this.keep();
  };

  private keep(): void {
    const { path } = this.shown,
      host = this.desk.host();
    if (this.dirty) keepDraft(host, path, { text: this.draft, etag: this.etag });
    else dropDraft(host, path);
  }

  /** Says something beside the path for a while. */
  say(note: string, ms = 1400): void {
    this.note = note;
    clearTimeout(this.noteTimer);
    this.noteTimer = setTimeout(() => {
      this.note = '';
    }, ms);
  }

  /** Goes elsewhere, unless that would cost the changes: then it asks first. */
  leave(go: () => void): void {
    if (this.dirty) this.confirm = 'close';
    else go();
  }

  requestClose(): void {
    if (this.dirty && this.confirm !== 'close') this.confirm = 'close';
    else this.discard();
  }

  private discard(): void {
    this.confirm = '';
    if (this.editable) dropDraft(this.desk.host(), this.shown.path);
    this.desk.close();
  }

  /** The changes may go. */
  confirmed(): void {
    if (this.confirm === 'reload') void this.reload();
    else this.discard();
  }

  /** The panel is gone, or shows something else for good. */
  destroy(): void {
    this.closed = true;
    clearTimeout(this.noteTimer);
  }

  private begin(): () => void {
    const own = ++this.job;
    this.saving = true;
    return () => {
      if (own === this.job) this.saving = false;
    };
  }

  /** An answer may come when the file has been left, or the whole panel. */
  private showing(path: string): boolean {
    return !this.closed && this.shown.path === path;
  }

  private failed(path: string, e: unknown): void {
    if (this.showing(path)) this.note = errorMessage(e);
  }

  async save(force = false): Promise<void> {
    const { path } = this.shown,
      save = this.desk.save(),
      content = this.draft;
    if (!save || !path || this.saving || (!this.dirty && !force)) return;
    this.note = '';
    const end = this.begin();
    try {
      this.answered(path, content, await save(path, content, this.etag || undefined, force));
    } catch (e) {
      this.failed(path, e);
    } finally {
      end();
    }
  }

  private answered(path: string, content: string, result: SaveResult): void {
    if (result.ok) dropDraft(this.desk.host(), path, content);
    if (!this.showing(path)) return;
    if (!result.ok) {
      this.conflict = true;
      this.note = 'Changed on disk';
      return;
    }
    this.conflict = false;
    this.confirm = '';
    this.saved = content;
    this.etag = result.etag;
    // Typed while the save was on its way.
    if (this.dirty) this.keep();
    this.say('Saved');
  }

  async reload(): Promise<void> {
    const { path, view } = this.shown,
      read = this.desk.reload();
    if (!path || this.saving) return;
    if (view === 'image' || view === 'pdf') await this.desk.reopen(path);
    else if (this.dirty && !this.conflict && this.confirm !== 'reload') this.confirm = 'reload';
    else if (read) await this.readAgain(path, read);
  }

  private async readAgain(path: string, read: (path: string) => Promise<Read>): Promise<void> {
    const before = this.draft;
    this.note = 'Reloading…';
    const end = this.begin();
    try {
      const fresh = await read(path);
      if (this.showing(path) && this.draft !== before) {
        this.confirm = '';
        this.say('Edited meanwhile, not reloaded', 2500);
        return;
      }
      dropDraft(this.desk.host(), path);
      if (this.showing(path)) this.take(fresh);
    } catch (e) {
      this.failed(path, e);
    } finally {
      end();
    }
  }

  private take({ text, etag }: Read): void {
    this.draft = this.saved = text;
    this.etag = etag;
    this.conflict = false;
    this.confirm = '';
    this.editor?.setValue(text);
    this.revision = Date.now();
    this.say('Reloaded');
  }
}
