// Quotas of the accounts of every host, asked for when each host has something new.
import type { Fleet } from './fleet.svelte.ts';
import { loadCachedQuotas, saveCachedQuotas, type Host } from './host-state';
import { api, headers } from './protocol';
import { nextQuotaPollAt, parseQuotas, quotaRows, type Quotas } from './quotas';

export class QuotaFeed {
  byHost = $state<Record<string, Quotas>>({});
  private readonly fleet: Fleet;
  private readonly visible: () => boolean;
  private readonly nextAt = new Map<string, number>();
  private readonly fails = new Map<string, number>();
  private busy = false;
  private published = '';
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(fleet: Fleet, visible: () => boolean) {
    this.fleet = fleet;
    this.visible = visible;
  }

  /** Shows what was known the last time, until the hosts answer. */
  restore(): void {
    for (const { name } of this.fleet.hosts) {
      const cached = loadCachedQuotas(name);
      if (cached) this.byHost[name] = cached;
    }
  }

  stop(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  private idle(): boolean {
    return this.fleet.stopped || document.hidden || !this.visible();
  }

  private schedule(): void {
    this.stop();
    const { hosts } = this.fleet;
    if (this.idle() || !hosts.length) return;
    const nextAt = Math.min(...hosts.map((h) => this.nextAt.get(h.name) ?? 0));
    this.timer = setTimeout(() => void this.poll(), Math.max(1000, nextAt - Date.now()));
  }

  async publish(): Promise<void> {
    const rows = quotaRows(Object.values(this.byHost), Date.now());
    const accounts = rows.flatMap((row) => (row.account ? [row.account] : []));
    if (!accounts.length) return;
    const body = JSON.stringify({ accounts });
    if (body === this.published) return;
    try {
      await api('', '/api/quota-cache', { method: 'POST', headers, body });
      this.published = body;
    } catch {
      /* Older/offline hosts keep the browser copy. */
    }
  }

  private async ask(h: Host): Promise<void> {
    this.nextAt.set(h.name, Date.now() + 600_000);
    try {
      const data = parseQuotas(await api(h.url, '/api/quotas'));
      if (this.fleet.stopped) return;
      this.byHost[h.name] = data;
      this.fails.delete(h.name);
      this.nextAt.set(h.name, nextQuotaPollAt(data, Date.now()));
      saveCachedQuotas(h.name, data);
    } catch {
      const fails = (this.fails.get(h.name) ?? 0) + 1;
      this.fails.set(h.name, fails);
      this.nextAt.set(h.name, Date.now() + Math.min(15_000 * 2 ** (fails - 1), 120_000));
    }
  }

  async poll(): Promise<void> {
    this.stop();
    if (this.idle() || this.busy) return;
    const due = this.fleet.hosts.filter((h) => Date.now() >= (this.nextAt.get(h.name) ?? 0));
    if (!due.length) {
      this.schedule();
      return;
    }
    this.busy = true;
    try {
      await Promise.allSettled(due.map((h) => this.ask(h)));
      await this.publish();
    } finally {
      this.busy = false;
      this.schedule();
    }
  }
}
