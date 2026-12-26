// What was typed and is on its way to the host: one at a time and in order, because two
// requests may overtake each other.
import type { SendResult, TerminalCommand } from './terminal-input';

interface Options {
  enabled: () => boolean;
  send: (command: TerminalCommand, id: string) => Promise<SendResult>;
  /** How many inputs wait for the host to come back (0 once they are sent). */
  waiting: (count: number) => void;
  /** The host refused an input, and the ones behind it are dropped. */
  refused: () => void;
}
interface Item {
  id: string;
  command: TerminalCommand;
  done: ((sent: boolean) => void) | undefined;
  attempted?: boolean;
  /** Typed before the terminal was left: until when it is still worth sending. */
  until?: number;
}
const MAX_QUEUE = 256;
/** A key that arrives later than this may meet another question than the one it answers. */
const PARTING_MS = 2000;

function coalesces(last: Item | undefined, command: TerminalCommand): last is Item & { command: { text: string } } {
  return !!(
    'text' in command &&
    command.raw &&
    last &&
    !last.attempted &&
    !last.until &&
    !last.done &&
    'text' in last.command &&
    last.command.raw &&
    last.command.text.length + command.text.length <= 4096
  );
}

export class InputQueue {
  private readonly on: Options;
  private readonly prefix = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  private seq = 0;
  private items: Item[] = [];
  private running = false;
  private retries = 0;
  private reported = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(options: Options) {
    this.on = options;
  }

  private report(count: number): void {
    if (count === this.reported) return;
    this.reported = count;
    this.on.waiting(count);
  }

  private calm(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  push(command: TerminalCommand, done?: (sent: boolean) => void): void {
    // Coalesce adjacent committed text only into an unattempted tail item so a
    // retried command's payload and idempotency key stay immutable.
    const last = this.items.at(-1);
    if (!done && 'text' in command && coalesces(last, command)) last.command.text += command.text;
    else if (this.items.length >= MAX_QUEUE) {
      done?.(false);
      return;
    } else this.items.push({ id: `${this.prefix}-${++this.seq}`, command, done });
    if (this.reported > 0) this.report(this.items.length);
    if (!this.timer) void this.drain();
  }

  discard(): void {
    this.calm();
    this.retries = 0;
    for (const item of this.items) item.done?.(false);
    this.items = [];
    this.report(0);
  }

  /** The terminal is left. What was typed a moment ago still goes to it, the Enter behind
   * the text above all; what has waited for a lost host does not. */
  leave(): void {
    if (this.reported > 0 || this.timer) {
      this.discard();
      return;
    }
    const until = Date.now() + PARTING_MS;
    for (const item of this.items) {
      item.until ??= until;
      item.done?.(false);
      item.done = undefined;
    }
  }

  /** The next one that is still to be sent; those that are not are dropped. */
  private next(): Item | undefined {
    const now = Date.now();
    while (this.items[0]?.until !== undefined && this.items[0].until <= now) this.items.shift();
    const item = this.items[0];
    if (!item || item.until !== undefined || this.on.enabled()) return item;
    this.discard();
    return undefined;
  }

  private retry(): void {
    this.report(this.items.length);
    const delay = Math.min(2000, 300 * 2 ** Math.min(this.retries++, 3));
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.drain();
    }, delay);
  }

  /** Whether to go on with the next one. */
  private settle(item: Item, result: SendResult): boolean {
    if (result === true) {
      this.items.shift();
      this.retries = 0;
      item.done?.(true);
      if (this.reported > 0) this.report(this.items.length);
      return true;
    }
    if (item.until !== undefined) {
      this.items = this.items.filter((other) => other.until === undefined);
      return true;
    }
    if (result === 'retry') {
      this.retry();
      return false;
    }
    this.on.refused();
    this.discard();
    return false;
  }

  private async drain(): Promise<void> {
    if (this.running) return;
    this.calm();
    this.running = true;
    try {
      for (let item = this.next(); item; item = this.next()) {
        item.attempted = true;
        const result = await this.on.send(item.command, item.id).catch((): SendResult => false);
        if (this.items[0] === item && !this.settle(item, result)) break;
      }
    } finally {
      this.running = false;
    }
  }

  flush(): void {
    if (!this.items.length || !this.on.enabled()) return;
    this.calm();
    this.retries = 0;
    void this.drain();
  }
}
