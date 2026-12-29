// The settings of this page, kept in step with those of every host. A change is sent as a whole, so it
// has to start from what the other devices last chose.
import {
  loadLocalSettings,
  pushSettingsToHosts,
  rebaseSettings,
  saveLocalSettings,
  syncSettingsAcrossHosts,
  type AppSettings,
} from './settings';

export class SettingsSync {
  current = $state<AppSettings>(loadLocalSettings());
  note = $state('');
  private pushes = 0;
  /** When this page made its own changes, which a slow host may still tell of after the next one. */
  private readonly own = new Set<number>();
  private base: AppSettings | undefined;
  private syncing = 0;
  private readonly urls: () => string[];
  private readonly stopped: () => boolean;

  constructor(urls: () => string[], stopped: () => boolean) {
    this.urls = urls;
    this.stopped = stopped;
  }

  readonly change = (next: AppSettings): void => {
    this.current = next;
    this.own.add(next.updatedAt);
    saveLocalSettings(next);
    const urls = this.urls();
    if (!urls.length) return;
    const push = ++this.pushes;
    this.note = 'Syncing…';
    void pushSettingsToHosts(urls, next).then((ok) => {
      if (push === this.pushes) this.note = `Synced to ${ok}/${urls.length} hosts`;
    });
  };

  /** Asks every host what other devices have chosen. */
  async sync(): Promise<void> {
    // Runs that overlap share it: what one has adopted is no change of this page to the other.
    if (!this.syncing++) this.base = $state.snapshot(this.current);
    try {
      this.adopt(await syncSettingsAcrossHosts(this.urls(), () => this.current, this.adopt));
    } finally {
      this.syncing--;
    }
  }

  private readonly adopt = (found: AppSettings): void => {
    const { base } = this;
    if (!base || this.stopped() || found.updatedAt <= base.updatedAt || this.own.has(found.updatedAt)) return;
    const mine = $state.snapshot(this.current);
    this.base = found;
    if (mine.updatedAt !== base.updatedAt) {
      this.change(rebaseSettings(base, mine, found));
      return;
    }
    this.current = found;
    saveLocalSettings(found);
  };
}
