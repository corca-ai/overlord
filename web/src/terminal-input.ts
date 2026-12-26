import { graphemes } from './ansi';
import { pasted } from './clipboard-paste';
import { InputQueue } from './input-queue';
// A native textarea supplies mobile keyboards and IME; only committed edits go
// to the PTY. Retaining local context lets iOS replace a syllable/word without
// replaying it, and makes compositionend + the final input event idempotent.
export type TerminalCommand = { key: string } | { text: string; submit: false; raw?: true };
export type SendResult = boolean | 'retry';
/** The longest paste a host takes, in bytes of UTF-8. */
const MAX_PASTE = 1024 * 1024;
interface Options {
  enabled: () => boolean;
  control?: () => boolean;
  releaseControl?: () => void;
  send: (command: TerminalCommand, id: string) => Promise<SendResult>;
  focus: (focused: boolean) => void;
  /** `text`: what the IME is still composing. `sent`: IME text handed to the
   * terminal just now, which the screen will not show until its echo arrives. */
  composition: (text: string, sent?: string) => void;
  /** An image was pasted, which the terminal itself cannot take. */
  image?: (image: Blob) => void;
  /** Called with the number of buffered inputs when retrying after a transient failure (0 once flushed). */
  onQueue?: (count: number) => void;
  /** A paste was too long, and nothing of it was sent. */
  tooLong?: () => void;
  /** Typing goes nowhere since an input was refused, until the terminal is tapped (false again). */
  onStop?: (stopped: boolean) => void;
}
export function shiftedKey(key: string, shift: boolean): string {
  if (!shift) return key;
  if (key === 'Tab') return 'BTab';
  return ['Up', 'Down', 'Left', 'Right'].includes(key) ? 'S-' + key : key;
}
const KEY_NAMES: Readonly<Record<string, string>> = {
  Enter: 'Enter',
  Backspace: 'BSpace',
  Delete: 'DC',
  Escape: 'Escape',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Home: 'Home',
  End: 'End',
  PageUp: 'PPage',
  PageDown: 'NPage',
  Tab: 'Tab',
};
/** So many deletions are still sent as keys. More, one request each, would hold up what is typed next. */
const MAX_BACKSPACES = 8;
const SENTINEL = '\u200b';
// C0 control bytes; keep IME text and literal paste intact.
export const controlText = (text: string): string =>
  Array.from(text, (c) => {
    if (c === '?') return '\x7f';
    if (c === ' ') return '\0';
    const point = c.codePointAt(0)!,
      code = point >= 97 && point <= 122 ? point - 32 : point;
    return code >= 64 && code <= 95 ? String.fromCharCode(code & 31) : c;
  }).join('');
// Physical key fallback so Ctrl+A etc. work regardless of active IME language (e.g. Korean).
function controlKeyFromEvent(e: KeyboardEvent, ctrlArmed: boolean): string | null {
  if (!(e.ctrlKey || ctrlArmed) || e.metaKey || e.altKey) return null;
  // The letter this layout has there, else the place of the key.
  if (/^[a-z]$/i.test(e.key)) return 'C-' + e.key.toLowerCase();
  const code = e.code ?? '';
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return 'C-' + letter[1]!.toLowerCase();
  if (code === 'BracketLeft') return 'Escape';
  if (code === 'BracketRight') return 'C-]';
  if (code === 'Backslash') return 'C-\\';
  if (code === 'Space') return 'C-Space';
  if (code === 'Digit6') return 'C-^';
  return null;
}
class TerminalInputController {
  private readonly node: HTMLTextAreaElement;
  private readonly options: Options;
  private previous = '';
  private composing = false;
  private shiftDown = false;
  private disposed = false;
  private failed = false;
  private composed = false; // an IME composition contributed to the text not yet committed
  private finish: ReturnType<typeof setTimeout> | undefined;
  private readonly queue: InputQueue;

  constructor(node: HTMLTextAreaElement, options: Options) {
    this.node = node;
    this.options = options;
    this.queue = new InputQueue({
      enabled: () => !this.disposed && options.enabled(),
      send: options.send,
      waiting: (count) => options.onQueue?.(count),
      refused: () => {
        this.stop(true);
      },
    });
    this.reset();
    node.addEventListener('click', this.click);
    node.addEventListener('compositionstart', this.start);
    node.addEventListener('compositionupdate', this.update);
    node.addEventListener('compositionend', this.end);
    node.addEventListener('input', this.input);
    node.addEventListener('beforeinput', this.before);
    node.addEventListener('keydown', this.keydown);
    node.addEventListener('keyup', this.keyup);
    node.addEventListener('paste', this.paste);
    node.addEventListener('focus', this.focus);
    node.addEventListener('blur', this.blur);
  }

  private stop(stopped: boolean): void {
    if (stopped === this.failed) return;
    this.failed = stopped;
    this.options.onStop?.(stopped);
  }

  private value(): string {
    return this.node.value.startsWith(SENTINEL) ? this.node.value.slice(1) : this.node.value;
  }

  private reset(): void {
    this.previous = '';
    this.node.value = SENTINEL;
    this.node.setSelectionRange(1, 1);
  }

  private enqueue(command: TerminalCommand, done?: (sent: boolean) => void): void {
    if (this.disposed || this.failed || !this.options.enabled()) {
      done?.(false);
      return;
    }
    this.queue.push(command, done);
  }

  readonly flush = (): void => {
    this.queue.flush();
  };

  private consumeControl(): boolean {
    const active = !!this.options.control?.();
    if (active) this.options.releaseControl?.();
    return active;
  }

  private erase(count: number): void {
    if (count > MAX_BACKSPACES) this.enqueue({ text: '\x7f'.repeat(count), submit: false, raw: true });
    else for (let i = 0; i < count; i++) this.enqueue({ key: 'BSpace' });
  }

  private commit(): void {
    clearTimeout(this.finish);
    this.finish = undefined;
    const next = this.value();
    const old = graphemes(this.previous),
      current = graphemes(next);
    let common = 0;
    while (common < old.length && common < current.length && old[common] === current[common]) common++;
    const text = current.slice(common).join('');
    const ctrl = (old.length > common || !!text) && this.consumeControl();
    this.erase(old.length - common);
    if (text)
      this.enqueue({
        text: ctrl ? controlText(current[common]!) + current.slice(common + 1).join('') : text,
        submit: false,
        raw: true,
      });
    // Only plain IME text is reported as sent: ordinary typing may never echo
    // (passwords, shortcuts), and control input or a replacement is not text to show.
    const sent = this.composed && !ctrl && old.length === common ? text : '';
    this.composed = false;
    this.previous = next;
    this.options.composition('', sent);
  }

  private sendKey(key: string): Promise<boolean> {
    if (this.composing) return Promise.resolve(false);
    this.commit();
    this.consumeControl();
    const result = new Promise<boolean>((done) => {
      this.enqueue({ key }, done);
    });
    this.reset();
    return result;
  }

  private rearm(): void {
    if (!this.failed || this.composing) return;
    this.stop(false);
    this.reset();
  }

  readonly key = (k: string): Promise<boolean> => {
    this.rearm();
    return this.sendKey(k);
  };

  readonly text = (value: string, ime = false): void => {
    if (!value || this.composing) return;
    this.rearm();
    this.commit();
    const ctrl = this.consumeControl();
    const parts = graphemes(value);
    const out = ctrl && parts.length ? controlText(parts[0]!) + parts.slice(1).join('') : value;
    this.enqueue({ text: out, submit: false, raw: true });
    if (ime && !ctrl) this.options.composition('', out);
    this.reset();
  };

  private readonly start = (): void => {
    // Chromium ends one syllable and starts the next inside a single task, so the
    // timer set by `end` never fires between them and a whole word would wait for
    // its last syllable. What just ended is final: commit it now.
    if (this.finish !== undefined) this.commit();
    this.composing = true;
    this.composed = true;
  };

  private readonly update = (e?: CompositionEvent): void => {
    const next = graphemes(this.value()),
      old = graphemes(this.previous);
    let common = 0;
    while (common < old.length && common < next.length && old[common] === next[common]) common++;
    this.options.composition(e?.data || next.slice(common).join(''));
  };

  private readonly end = (): void => {
    this.composing = false;
    // Safari and Chromium disagree about which side of compositionend their
    // final input event lands on. Leave the native value intact across both.
    this.finish = setTimeout(() => {
      if (!this.disposed && !this.composing) this.commit();
    }, 0);
  };

  private readonly input = (e: Event): void => {
    const event = e as InputEvent;
    if (this.composing || event.isComposing) {
      this.update();
      return;
    }
    this.commit();
    // Bound the context only outside composition; most edits keep the native
    // word intact so Korean keyboards can revise their last committed syllable.
    if (this.previous.length > 1024) this.reset();
  };

  private readonly before = (e: Event): void => {
    const event = e as InputEvent;
    if (this.composing || event.isComposing) return;
    if (event.inputType === 'insertLineBreak' || event.inputType === 'insertParagraph') {
      event.preventDefault();
      void this.sendKey('Enter');
    } else if (
      (event.inputType === 'deleteContentBackward' || event.inputType === 'deleteWordBackward') &&
      !this.value()
    ) {
      event.preventDefault();
      void this.sendKey(event.inputType === 'deleteWordBackward' ? 'C-w' : 'BSpace');
    }
  };

  private handleControlKeydown(e: KeyboardEvent): boolean {
    const ctrlCommand = controlKeyFromEvent(e, !!this.options.control?.());
    if (!ctrlCommand) return false;
    e.preventDefault();
    const key = shiftedKey(ctrlCommand, e.shiftKey || this.shiftDown);
    if (this.composing) {
      // The syllable the IME still holds goes first. It stays in the field, where the IME may
      // write it once more without anything new to send.
      this.composing = false;
      this.commit();
      this.consumeControl();
      this.enqueue({ key });
    } else void this.sendKey(key);
    return true;
  }

  private readonly keydown = (e: KeyboardEvent): void => {
    e.stopPropagation();
    if (e.key === 'Shift') {
      this.shiftDown = true;
      return;
    }
    if (this.handleControlKeydown(e)) return;
    if (this.composing || e.isComposing || e.keyCode === 229) return;
    if (e.altKey && e.key === 'Enter' && !e.metaKey) {
      e.preventDefault();
      this.text('\x1b\r');
      return;
    }
    if (e.metaKey || e.altKey) return;
    // Keep WebKit's surrounding text/composition range intact. Preventing the
    // native delete and resetting value here makes Korean IME reuse stale text
    // on the next syllable. The resulting input event sends the remote edit.
    if (e.key === 'Backspace' && !e.ctrlKey && this.value()) {
      this.consumeControl();
      return;
    }
    const command = KEY_NAMES[e.key];
    if (command) {
      e.preventDefault();
      void this.sendKey(shiftedKey(command, e.shiftKey || this.shiftDown));
    }
  };

  private readonly keyup = (e: KeyboardEvent): void => {
    if (e.key === 'Shift') {
      e.stopPropagation();
      this.shiftDown = e.shiftKey;
    }
  };

  private readonly paste = (e: ClipboardEvent): void => {
    if (this.composing) return;
    if (!e.clipboardData) return;
    e.preventDefault();
    const clip = pasted(e.clipboardData);
    if (typeof clip === 'string') this.insert(clip);
    else this.options.image?.(clip);
  };

  /** Hands over text as one paste, which a program can tell from typing. */
  readonly insert = (text: string): void => {
    if (!text) return;
    if (text.length > MAX_PASTE / 4 && new TextEncoder().encode(text).length > MAX_PASTE) {
      this.options.tooLong?.();
      return;
    }
    this.rearm();
    // A syllable the IME still holds is left alone and follows the paste.
    if (this.composing) {
      this.enqueue({ text, submit: false });
      return;
    }
    this.commit();
    this.consumeControl();
    this.enqueue({ text, submit: false });
    this.reset();
  };

  private readonly focus = (): void => {
    this.stop(false);
    this.reset();
    this.options.focus(true);
  };

  private readonly blur = (): void => {
    this.shiftDown = false;
    clearTimeout(this.finish);
    this.finish = undefined;
    if (!this.composing) this.commit();
    this.composing = false;
    this.composed = false;
    this.options.composition('');
    this.options.focus(false);
  };

  // A failed send stops all input so a burst is never delivered in part. Focus
  // re-arms it; so does a tap, because the focused editor gets no new focus event.
  private readonly click = (): void => {
    this.rearm();
    if (!this.composing) this.node.setSelectionRange(this.node.value.length, this.node.value.length);
  };

  readonly shifted = (): boolean => this.shiftDown;

  readonly cancel = (): void => {
    this.stop(false);
    this.shiftDown = false;
    this.queue.leave();
    clearTimeout(this.finish);
    this.finish = undefined;
    this.composing = false;
    this.composed = false;
    this.reset();
    this.options.composition('');
  };

  readonly destroy = (): void => {
    this.disposed = true;
    this.queue.leave();
    clearTimeout(this.finish);
    this.node.removeEventListener('click', this.click);
    this.node.removeEventListener('compositionstart', this.start);
    this.node.removeEventListener('compositionupdate', this.update);
    this.node.removeEventListener('compositionend', this.end);
    this.node.removeEventListener('input', this.input);
    this.node.removeEventListener('beforeinput', this.before);
    this.node.removeEventListener('keydown', this.keydown);
    this.node.removeEventListener('keyup', this.keyup);
    this.node.removeEventListener('paste', this.paste);
    this.node.removeEventListener('focus', this.focus);
    this.node.removeEventListener('blur', this.blur);
  };
}
export function terminalInput(
  node: HTMLTextAreaElement,
  options: Options,
): {
  destroy: () => void;
  cancel: () => void;
  flush: () => void;
  shifted: () => boolean;
  key: (key: string) => Promise<boolean>;
  text: (value: string, ime?: boolean) => void;
  insert: (text: string) => void;
} {
  const ctl = new TerminalInputController(node, options);
  return {
    key: ctl.key,
    text: ctl.text,
    insert: ctl.insert,
    flush: ctl.flush,
    shifted: ctl.shifted,
    cancel: ctl.cancel,
    destroy: ctl.destroy,
  };
}
