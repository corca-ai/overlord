// What the agent of a pane said and did, as far as it was asked for: its end at first, then what
// was added since, and what came before for a reader who goes back.
import { api, number, optionalText, record, text } from './protocol';

interface Entry {
  /** Where it stands in the log; one record can tell several things. */
  pos: number;
  key: string;
  at: number;
  kind: string;
  text: string;
  /** What a failure names a tool by. */
  id: string;
}
interface Page {
  log: string;
  start: number;
  end: number;
  entries: Entry[];
  failed: string[];
}

/** More than this is let go at the top while the end is followed. */
const KEPT = 300;

const list = (v: unknown): unknown[] => (Array.isArray(v) ? (v as unknown[]) : []);

function parsePage(v: unknown): Page {
  const r = record(v);
  let last = -1,
    nth = 0;
  const entries = list(r['entries']).map((item) => {
    const e = record(item),
      pos = number(e['pos']);
    nth = pos === last ? nth + 1 : 0;
    last = pos;
    return {
      pos,
      key: `${pos}.${nth}`,
      at: number(e['at'] ?? 0),
      kind: text(e['kind']),
      text: text(e['text']),
      id: optionalText(e['id']),
    };
  });
  return {
    log: text(r['log']),
    start: number(r['start']),
    end: number(r['end']),
    entries,
    failed: list(r['failed']).map(text),
  };
}

function trimmed(page: Page): Page {
  const from = page.entries.at(-KEPT)?.pos;
  if (from === undefined || page.entries.length <= KEPT) return page;
  return {
    ...page,
    start: from,
    entries: page.entries.filter((e) => e.pos >= from),
  };
}

export class AgentLog {
  private page = $state.raw<Page | null>(null);
  /** The host has none, or does not know how to read it. */
  missing = $state(false);
  /** Whether the reader is at the end; what is added waits for one who went back. */
  private following = true;
  private busy = false;
  private again = false;
  private readonly url: () => string;
  private readonly pane: () => string;
  private readonly failed = $derived(new Set(this.page?.failed));

  constructor(url: () => string, pane: () => string) {
    this.url = url;
    this.pane = pane;
  }

  get entries(): readonly Entry[] {
    return this.page?.entries ?? [];
  }
  get more(): boolean {
    return (this.page?.start ?? 0) > 0;
  }
  hasFailed(entry: Entry): boolean {
    return entry.id !== '' && this.failed.has(entry.id);
  }

  private async ask(place: string): Promise<Page> {
    const log = this.page ? `&log=${this.page.log}${place}` : '';
    return parsePage(await api(this.url(), `/api/log?pane=${encodeURIComponent(this.pane())}${log}`));
  }

  private add(next: Page): void {
    const { page } = this;
    // Another log, or too much was missed to ask for it all: it begins anew.
    const joins = page !== null && next.log === page.log && next.start === page.end;
    if (joins && next.end === page.end) return;
    this.page = joins
      ? trimmed({
          ...next,
          start: page.start,
          entries: [...page.entries, ...next.entries],
          failed: [...page.failed, ...next.failed],
        })
      : next;
  }

  /** Something may have been added. Asked while an answer is awaited, it asks once more after it. */
  async refresh(): Promise<void> {
    if (!this.following) return;
    this.again = true;
    if (this.busy) return;
    this.busy = true;
    try {
      while (this.again) {
        this.again = false;
        this.add(await this.ask(`&after=${this.page?.end ?? 0}`));
        this.missing = false;
      }
    } catch {
      // What is shown stays; the next change of the session asks again.
      this.missing = this.page === null;
    } finally {
      this.busy = false;
    }
  }

  async earlier(): Promise<void> {
    const { page } = this;
    if (!page || !this.more || this.busy) return;
    this.busy = true;
    try {
      const before = await this.ask(`&before=${page.start}`);
      if (before.log === page.log)
        this.page = {
          ...page,
          start: before.start,
          entries: [...before.entries, ...page.entries],
          failed: [...before.failed, ...page.failed],
        };
    } catch {
      /* asked again by the next scroll */
    } finally {
      this.busy = false;
    }
    if (this.again) await this.refresh();
  }

  /** The reader went back, or returned to the end. */
  follow(now: boolean): void {
    if (now === this.following) return;
    this.following = now;
    if (now) void this.refresh();
  }
}
