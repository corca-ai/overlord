// What the file browser of a terminal shows: the changes in Git, one of them as a diff, or a folder.
// Where that is stands in the address of the page, as a `DrawerRoute`.
import { drawerMemory, type DrawerMemory } from './drawer-memory';
import {
  isOutside,
  parentDir,
  parseFileEntries,
  parseGitFiles,
  placeOf,
  str,
  type FileEntry,
  type GitFile,
} from './file-drawer';
import { baseName } from './files';
import { api, errorMessage, record } from './protocol';
import type { DrawerRoute } from './route';

type Tab = DrawerRoute['tab'];
interface Place {
  url: string;
  pane: string;
  cwd: () => string;
  route: () => DrawerRoute;
  /** Shows another place. */
  go: (next: DrawerRoute, replace?: boolean) => void;
  open: (path: string) => void;
}
const SEARCH_REST = 180;

/** The changes of the repository the terminal is in. */
class Changes {
  loading = $state(false);
  error = $state('');
  isRepo = $state(true);
  branch = $state('');
  files = $state<GitFile[]>([]);
  more = $state(false);
  loaded = false;
  private asked = 0;

  /** Whether they are known now: false if it failed, or was asked anew meanwhile. */
  async load(url: string, pane: string): Promise<boolean> {
    const own = ++this.asked;
    this.loading = true;
    this.error = '';
    try {
      const res = record(await api(url, `/api/git-status?pane=${encodeURIComponent(pane)}`));
      if (own !== this.asked) return false;
      this.isRepo = res['is_repo'] === true;
      this.branch = str(res['branch']);
      this.files = parseGitFiles(res['files']);
      this.more = res['more'] === true;
      return (this.loaded = true);
    } catch (e) {
      if (own === this.asked) this.error = errorMessage(e);
      return false;
    } finally {
      if (own === this.asked) this.loading = false;
    }
  }
  forget(): void {
    this.asked++;
  }
}

/** What one file has changed. */
class Diff {
  file = $state<GitFile | null>(null);
  text = $state('');
  truncated = $state(false);
  committed = $state(false);
  loading = $state(false);
  private since: number | undefined;
  private asked = 0;

  shows(path: string, since?: number): boolean {
    return this.file?.path === path && this.since === since;
  }

  async load(url: string, pane: string, file: GitFile, since?: number): Promise<void> {
    const own = ++this.asked;
    Object.assign(this, { file, since, loading: true, text: '', truncated: false, committed: false });
    try {
      const q = `pane=${encodeURIComponent(pane)}&path=${encodeURIComponent(file.path)}&root=1${since ? `&since=${since}` : ''}`;
      const res = record(await api(url, `/api/git-diff?${q}`));
      if (own === this.asked) this.take(file, res);
    } catch (e) {
      if (own === this.asked) this.text = `Failed to load diff: ${errorMessage(e)}`;
    } finally {
      if (own === this.asked) this.loading = false;
    }
  }

  private take(file: GitFile, res: Record<string, unknown>): void {
    this.text = str(res['diff']);
    this.truncated = res['truncated'] === true;
    this.committed = res['committed'] === true;
    const abs = typeof res['abs'] === 'string' ? res['abs'] : '';
    if (abs && (!this.file?.abs || !this.file.previewable))
      this.file = { ...file, abs, previewable: res['previewable'] === true };
  }

  leave(): void {
    // One still on its way must not open it again.
    this.asked++;
    this.file = null;
    this.since = undefined;
  }
}

export class Browsing {
  readonly changes = new Changes();
  readonly diff = new Diff();
  readonly memory: DrawerMemory;
  /** How many there were when they were last asked for. */
  count = $state(0);
  lastDiff = $state('');
  search = $state('');
  entries = $state.raw<FileEntry[]>([]);
  root = $state('');
  loading = $state(false);
  error = $state('');
  /** More files match than are listed, or not every folder was looked at. */
  more = $state(false);
  /** What `entries` lists. Until it is what was asked for, there is nothing to show. */
  private listed = $state('');
  private asked = $state('');
  private seq = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly place: Place;

  constructor(place: Place) {
    this.place = place;
    this.memory = drawerMemory(place.url, place.pane);
    const { changes, diff, search, entries, root, listed } = this.memory;
    Object.assign(this, { count: changes, lastDiff: diff, search, entries, root, listed });
  }

  get tab(): Tab {
    return this.place.route().tab;
  }
  get dir(): string {
    return this.tab === 'files' ? this.place.route().dir : '';
  }
  get openDiff(): GitFile | null {
    return this.tab === 'changes' ? this.diff.file : null;
  }
  /** Names the list in sight, for its place to be found again. */
  get key(): string {
    return this.tab === 'changes' ? 'changes' : this.asked;
  }
  get ready(): boolean {
    return this.tab === 'changes' ? !this.changes.loading : this.listed === this.asked;
  }

  /** The address names another place. */
  follow(): void {
    const { tab, dir, diff, since } = this.place.route();
    clearTimeout(this.timer);
    // A diff can be opened from outside the browser, and is then not where it was left.
    if (!diff) this.memory.tab = tab;
    if (tab === 'changes') {
      this.showChanges(diff, since);
      return;
    }
    this.diff.leave();
    if (dir !== this.memory.dir) this.setSearch('');
    this.memory.dir = dir;
    void this.list(dir, this.search);
  }

  private showChanges(diff: string, since?: number): void {
    if (!this.changes.loaded) void this.loadChanges();
    if (!diff) {
      this.diff.leave();
      return;
    }
    this.memory.diff = this.lastDiff = diff;
    if (this.diff.shows(diff, since)) return;
    const unlisted = { path: diff, abs: '', status: 'M', previewable: false };
    this.loadDiff(this.changes.files.find((f) => f.path === diff) ?? unlisted, since);
  }

  private loadDiff(file: GitFile, since?: number): void {
    void this.diff.load(this.place.url, this.place.pane, file, since);
  }

  private async loadChanges(): Promise<void> {
    if (!(await this.changes.load(this.place.url, this.place.pane))) return;
    const { files, isRepo } = this.changes,
      { memory } = this,
      route = this.place.route();
    memory.changes = this.count = files.length;
    const match = route.diff ? files.find((f) => f.path === route.diff) : undefined;
    if (match && this.diff.file?.path === route.diff) this.diff.file = match;
    const nothing = memory.resuming && files.length === 0 && !route.diff;
    memory.resuming = false;
    if ((!isRepo || nothing) && route.tab === 'changes') this.go('files', memory.dir, true);
  }

  private async list(dir: string, q: string): Promise<void> {
    const own = ++this.seq,
      { url, pane } = this.place;
    this.loading = true;
    this.error = '';
    const key = (this.asked = q.trim() ? `?${q.trim()}` : `/${dir}`);
    try {
      const params = `pane=${encodeURIComponent(pane)}&dir=${encodeURIComponent(dir)}&q=${encodeURIComponent(q)}`;
      const res = record(await api(url, `/api/files?${params}`));
      if (own === this.seq) this.take(key, res);
    } catch (e) {
      if (own !== this.seq) return;
      // The folder it was left at is gone, or the terminal has moved to another project.
      if (this.memory.resuming && dir) this.goTo('', true);
      else this.error = errorMessage(e);
    } finally {
      if (own === this.seq) this.loading = false;
    }
  }

  private take(key: string, res: Record<string, unknown>): void {
    const { memory } = this;
    memory.resuming = false;
    memory.entries = this.entries = parseFileEntries(res['entries']);
    memory.listed = this.listed = key;
    this.more = res['truncated'] === true;
    memory.root = this.root = baseName(str(res['root']));
  }

  private setSearch(value: string): void {
    clearTimeout(this.timer);
    this.memory.search = this.search = value;
  }

  searchFor(value: string): void {
    this.setSearch(value);
    this.timer = setTimeout(() => {
      void this.list(this.place.route().dir, this.search);
    }, SEARCH_REST);
  }

  private go(tab: Tab, dir: string, replace = false): void {
    this.place.go({ tab, dir, diff: '' }, replace);
  }

  goTo(dir: string, replace = false): void {
    this.memory.resuming = false;
    const searched = this.search !== '';
    this.setSearch('');
    if (dir !== this.place.route().dir) this.go('files', dir, replace);
    else if (searched) void this.list(dir, '');
  }

  /** From a diff to a folder, whatever was searched for there before. */
  browse(dir: string): void {
    this.setSearch('');
    this.go('files', dir);
  }

  openFile(path: string): void {
    this.memory.file = path;
    this.place.open(path);
  }

  switchTab(next: Tab): void {
    clearTimeout(this.timer);
    const { memory } = this,
      { file } = this.diff,
      { dir } = this.place.route();
    memory.resuming = false;
    // From a folder outside, the tab is the way back to the project.
    if (next === 'files' && isOutside(dir)) this.goTo('');
    // From a diff to its list, or to the folder the file lies in.
    else if (file)
      this.go(next, next === 'files' ? parentDir(placeOf(this.place.cwd(), file.abs || file.path).dir) : '');
    else if (next !== this.tab) this.go(next, next === 'files' && !isOutside(memory.dir) ? memory.dir : '');
  }

  refresh(): void {
    const { tab, dir, since } = this.place.route();
    if (tab === 'files') void this.list(dir, this.search);
    else if (this.diff.file) this.loadDiff(this.diff.file, since);
    else void this.loadChanges();
  }

  destroy(): void {
    this.seq++;
    this.changes.forget();
    this.diff.leave();
    clearTimeout(this.timer);
  }
}
