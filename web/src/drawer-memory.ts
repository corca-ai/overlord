// Where each terminal's file browser was left. The browser is taken off the page while a file
// is open, so what it should come back to is kept here, for as long as the page lives.
import { isOutside, type FileEntry } from './file-drawer';
import type { DrawerRoute } from './route';

export interface DrawerMemory {
  tab: DrawerRoute['tab'];
  dir: string;
  search: string;
  /** Name of the project's folder. */
  root: string;
  /** The listing last shown and what it lists, so coming back does not wait for the host. */
  entries: FileEntry[];
  listed: string;
  /** Last file opened (absolute path) and last diff read (path in the repository). */
  file: string;
  diff: string;
  /** How many files had changes. */
  changes: number;
  /** Opened without naming a place: if there is nothing at the one we picked, go elsewhere. */
  resuming: boolean;
  scrolls: Map<string, number>;
}

const memories = new Map<string, DrawerMemory>();

export function drawerMemory(url: string, pane: string): DrawerMemory {
  const key = `${url}|${pane}`;
  let memory = memories.get(key);
  if (!memory) {
    memory = {
      tab: 'changes',
      dir: '',
      search: '',
      root: '',
      entries: [],
      listed: '',
      file: '',
      diff: '',
      changes: 0,
      resuming: false,
      scrolls: new Map(),
    };
    memories.set(key, memory);
  }
  return memory;
}

/** The place to open the browser at when none is asked for: where it was left in the project. */
export function resumeRoute(url: string, pane: string): DrawerRoute {
  const memory = drawerMemory(url, pane);
  memory.resuming = true;
  return { tab: memory.tab, dir: memory.tab === 'files' && !isOutside(memory.dir) ? memory.dir : '', diff: '' };
}
