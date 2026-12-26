// Typing into the page's own fields (search boxes, settings) with Overlord's keyboard, so
// that a phone never brings up its own. Every field is covered as it is touched; none has
// to ask for it.
import { applyComposerKey, applyComposerText } from './voice';

type Field = HTMLInputElement | HTMLTextAreaElement;

const TYPED = new Set(['text', 'search', 'url', 'tel', 'email', 'password', 'number']);
/** The key names of the keyboard, as a browser reports the same keys. */
const KEY_NAMES: Readonly<Record<string, string>> = {
  BSpace: 'Backspace',
  DC: 'Delete',
  BTab: 'Tab',
  Up: 'ArrowUp',
  Down: 'ArrowDown',
  Left: 'ArrowLeft',
  Right: 'ArrowRight',
  PPage: 'PageUp',
  NPage: 'PageDown',
};
const ALIASES: Readonly<Record<string, string>> = { 'C-a': 'Home', 'C-e': 'End', 'C-h': 'BSpace', 'C-m': 'Enter' };
const ALT_BACKSPACE = '\x1b\x7f';

/** Alt is an escape character before the key, which only a terminal takes. In text it would
 *  stay as a control character nobody sees. */
export function typeWithoutAlt(
  to: { text: (value: string, ime?: boolean) => void; key: (name: string) => void },
  value: string,
  ime?: boolean,
): void {
  if (!value.startsWith('\x1b')) to.text(value, ime);
  else if (value === ALT_BACKSPACE) to.key('C-w');
  else if (value === '\x1b\r') to.key('Enter');
}

function keyEvent(name: string): KeyboardEvent {
  const ctrlKey = name.startsWith('C-'),
    shiftKey = name.startsWith('S-') || name === 'BTab',
    bare = name.replace(/^[CS]-/, '');
  return new KeyboardEvent('keydown', {
    key: KEY_NAMES[bare] ?? bare,
    ctrlKey,
    shiftKey,
    bubbles: true,
    cancelable: true,
  });
}

/** One focused field, taking what the keyboard sends. */
export class FieldTyping {
  readonly node: Field;
  /** Where the syllable being composed is, inside the field's own text. */
  private composing: { start: number; text: string } | null = null;
  private edited = false;

  constructor(node: Field) {
    this.node = node;
  }

  private focused(): boolean {
    return this.node.ownerDocument.activeElement === this.node;
  }

  private range(): [number, number] {
    const { node, composing } = this;
    if (composing && node.value.startsWith(composing.text, composing.start))
      return [composing.start, composing.start + composing.text.length];
    const start = node.selectionStart ?? node.value.length;
    return [start, node.selectionEnd ?? start];
  }

  private apply(value: string, caret: number): void {
    const { node } = this,
      changed = node.value !== value;
    if (changed) node.value = value;
    // Safari gives focus back to a field whose caret is moved after it was left.
    if (this.focused()) node.setSelectionRange(caret, caret);
    if (!changed) return;
    this.edited = true;
    node.dispatchEvent(new Event('input', { bubbles: true }));
  }

  private insert(value: string): number {
    const [start, end] = this.range();
    const next = applyComposerText(this.node.value, [start, end], value);
    this.apply(next.value, next.caret);
    return start;
  }

  readonly text = (value: string): void => {
    if (value === ALT_BACKSPACE) {
      this.key('C-w');
      return;
    }
    if (value.startsWith('\x1b')) return; // Alt with a letter means nothing here
    this.insert(this.node.tagName === 'TEXTAREA' ? value : value.replace(/\s*[\r\n]+\s*/g, ' '));
    this.composing = null;
  };

  readonly compose = (value: string): void => {
    if (!value && !this.composing) return;
    const start = this.insert(value);
    // A field already left has no caret to say where the finished syllable goes.
    this.composing = value || !this.focused() ? { start, text: value } : null;
  };

  readonly key = (name: string): void => {
    this.composing = null;
    // The field may have a use of its own for the key, as a list has for arrows and Enter.
    if (this.node.dispatchEvent(keyEvent(name))) this.edit(ALIASES[name] ?? name);
  };

  private edit(name: string): void {
    const { node } = this,
      [start, end] = this.range(),
      leave = (): void => {
        node.blur();
      };
    const own: Record<string, () => void> = {
      Escape: leave,
      Tab: leave,
      BTab: leave,
      'C-c': () => void this.copy(),
      'C-v': () => void this.paste(),
      'C-u': () => {
        this.apply(node.value.slice(end), 0);
      },
      'C-k': () => {
        this.apply(node.value.slice(0, start), start);
      },
      'C-w': () => {
        this.deleteWord(start, end);
      },
      ...(node.tagName === 'TEXTAREA' ? {} : { Enter: this.submit }),
    };
    if (own[name]) {
      own[name]();
      return;
    }
    const next = applyComposerKey(node.value, [start, end], name);
    if (next && next !== 'cancel') this.apply(next.value, next.caret);
  }

  private deleteWord(start: number, end: number): void {
    const { value } = this.node,
      from = start === end ? value.slice(0, start).search(/\S+\s*$/) : start;
    if (from >= 0) this.apply(value.slice(0, from) + value.slice(end), from);
  }

  private readonly submit = (): void => {
    const { form } = this.node;
    this.commit();
    if (form) form.requestSubmit();
    else this.node.blur();
  };

  /** A browser reports a change only of what it typed itself. */
  private commit(): void {
    if (!this.edited) return;
    this.edited = false;
    this.node.dispatchEvent(new Event('change', { bubbles: true }));
  }

  /** The field has lost focus. */
  readonly leave = (): void => {
    this.composing = null;
    this.commit();
  };

  readonly copy = async (): Promise<void> => {
    const [start, end] = this.range();
    await navigator.clipboard
      .writeText(start === end ? this.node.value : this.node.value.slice(start, end))
      .catch(() => undefined);
  };

  readonly paste = async (): Promise<void> => {
    const text = await navigator.clipboard.readText().catch(() => '');
    if (text) this.text(text);
  };

  /** Scrolls the panel the field is in, and nothing else, until the field shows. */
  readonly reveal = (): void => {
    let panel = this.node.parentElement;
    while (panel && !/auto|scroll/.test(getComputedStyle(panel).overflowY)) panel = panel.parentElement;
    if (!panel) return;
    const field = this.node.getBoundingClientRect(),
      view = panel.getBoundingClientRect(),
      gap = 12;
    if (field.bottom + gap > view.bottom) panel.scrollTop += field.bottom + gap - view.bottom;
    else if (field.top - gap < view.top) panel.scrollTop -= view.top - field.top + gap;
  };
}

/** The field a touch on `target` will focus, or null if it is none that people type into. */
function fieldAt(target: EventTarget | null): Field | null {
  const node = target instanceof Element ? (target.closest('label')?.control ?? target) : null;
  if (node instanceof HTMLTextAreaElement) return node;
  return node instanceof HTMLInputElement && TYPED.has(node.type) ? node : null;
}

interface Options {
  /** Sends what the keyboard is still composing. */
  flush: () => void;
  change: (field: FieldTyping | null) => void;
}

/** Follows which field has focus. `inputmode="none"` is what keeps the system's keyboard
 *  away, and has to be there before the focus is. A field that says so in its own markup
 *  (the terminal, the voice composer) takes the keyboard's input its own way. */
class FieldWatcher {
  private readonly options: Options;
  private readonly ours = new WeakSet<Field>();
  private readonly listeners = new AbortController();
  private current: FieldTyping | null = null;
  // A field that is removed or disabled may lose focus without an event.
  private readonly gone = new MutationObserver(() => {
    this.settle();
  });

  constructor(options: Options) {
    this.options = options;
    const listen = { capture: true, signal: this.listeners.signal };
    document.addEventListener('pointerdown', this.press, listen);
    document.addEventListener('focusin', this.focus, listen);
    document.addEventListener('focusout', this.left, listen);
  }

  private claim(target: EventTarget | null): Field | null {
    const node = fieldAt(target);
    if (!node || (node.inputMode === 'none' && !this.ours.has(node))) return null;
    node.inputMode = 'none';
    // These two have no caret a page can move; their values are checked where they are used.
    if (node instanceof HTMLInputElement && (node.type === 'number' || node.type === 'email')) node.type = 'text';
    this.ours.add(node);
    return node;
  }

  private begin(node: Field): void {
    if (this.current?.node === node) return;
    // A syllable begun elsewhere stays there.
    if (this.current) this.end();
    else this.options.flush();
    this.current = new FieldTyping(node);
    this.gone.observe(document.body, { subtree: true, childList: true, attributeFilter: ['disabled', 'inert'] });
    document.documentElement.classList.add('field-typing');
    this.options.change(this.current);
  }

  private end(): void {
    const field = this.current;
    if (!field) return;
    this.gone.disconnect();
    this.options.flush();
    this.current = null;
    field.leave();
    document.documentElement.classList.remove('field-typing');
    this.options.change(null);
  }

  private settle(): void {
    if (this.current && document.activeElement !== this.current.node) this.end();
  }

  // The event can come while the page is taking the field away, when nothing may be changed yet,
  // and in the middle of a tap on a button, which must not move before the tap is over.
  private readonly left = (): void => {
    setTimeout(() => {
      this.settle();
    });
  };

  private readonly press = (e: Event): void => {
    const node = this.claim(e.target);
    if (!node) return;
    if (this.current?.node === node) this.options.flush(); // the caret is about to move
    else if (document.activeElement === node) this.begin(node); // no focus event will come
  };

  private readonly focus = (e: Event): void => {
    const node = this.claim(e.target);
    if (node) this.begin(node);
  };

  readonly stop = (): void => {
    this.end();
    this.listeners.abort();
  };
}

export function watchFields(options: Options): () => void {
  return new FieldWatcher(options).stop;
}
