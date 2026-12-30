// What Overlord's own keyboard writes: its language, its modifiers, the syllable being composed,
// and in which order fingers that overlap are heard. It knows of fingers and keys, not of the page.
import { ArrowPad } from './arrow-pad.svelte.ts';
import { CharKeys } from './char-keys.svelte.ts';
import type { Direction } from './direction-pad';
import { createHangulComposer } from './hangul';
import { HeldKeys } from './held-keys';
import { ModKey, type ModOptions } from './mod-key.svelte.ts';
import { SpaceKey } from './space-key.svelte.ts';
import { TapKey } from './tap-key.svelte.ts';
import { controlText } from './terminal-input';
import type { ArcMenuId } from './vkb-arc-menu';
import { displayOf, EN_ROWS, KO_ROWS, type ActiveChar } from './vkb-char';

/** Where what is typed goes, and what the page decides about the keyboard. */
export interface Outlet {
  disabled: () => boolean;
  /** Ctrl is armed for the next key: it is shared with a keyboard of the desk. */
  control: () => boolean;
  toggleControl: () => void;
  text: (text: string, ime?: boolean) => void;
  key: (key: string) => unknown;
  compose: (text: string) => void;
  hide: () => void;
  menu?: ((id: ArcMenuId) => void) | undefined;
}

const LANGUAGE = 'overlord:vkb:lang';
const JAMO = /^[ㄱ-ㅎㅏ-ㅣ]$/;
const DOUBLE_TAP_MS = 350;

function savedLanguage(): 'ko' | 'en' {
  try {
    return localStorage.getItem(LANGUAGE) === 'ko' ? 'ko' : 'en';
  } catch {
    return 'en';
  }
}

/** A modifier as long as a finger is on it. */
export class Modifier {
  held = $state(false);
  /** It went with another key, and is not armed for the next one when it is let go. */
  spent = $state(false);
  private readonly before: () => void;

  constructor(before: () => void) {
    this.before = before;
  }

  readonly hold = (down: boolean): void => {
    if (down) this.before();
    this.held = down;
    this.spent = false;
  };

  clear(): void {
    this.held = this.spent = false;
  }
}

/** A key that keeps a finger, or shows something over itself. */
interface Resettable {
  readonly popped: boolean;
  reset: () => void;
}

export class Typist {
  language = $state<'ko' | 'en'>(savedLanguage());
  mode = $state<'text' | 'emoji' | 'math'>('text');
  shift = $state<'off' | 'once' | 'caps'>('off');
  /** Alt is armed for the next key. */
  private armedAlt = $state(false);
  private lastShift = 0;
  private readonly composer = createHangulComposer();
  private readonly held = new HeldKeys();
  readonly out: Outlet;

  private readonly fingers = {
    shift: this.modifier(),
    ctrl: this.modifier(),
    alt: this.modifier(),
  };

  readonly shiftActive = $derived(this.shift !== 'off' || this.fingers.shift.held);
  get ctrlActive(): boolean {
    return this.out.control() || this.fingers.ctrl.held;
  }
  readonly altActive = $derived(this.armedAlt || this.fingers.alt.held);
  /** Ctrl and Alt go with Latin letters, so those are on the keys as long as one of them is active. */
  get rows(): typeof EN_ROWS {
    const latin = this.ctrlActive || this.altActive || this.chars.chorded;
    return this.language === 'ko' && !latin ? KO_ROWS : EN_ROWS;
  }

  private readonly keys: Resettable[] = [];
  private readonly common = {
    disabled: (): boolean => this.out.disabled(),
    dismiss: (): void => {
      this.dismiss();
    },
  };
  readonly arrows = new ArrowPad(this.common.disabled, (direction) => this.arrow(direction));
  readonly chars = new CharKeys(this, this.arrows);
  readonly shiftKey = this.modKey({
    press: () => {
      this.pressShift();
    },
    modifier: this.fingers.shift,
    alts: [
      { label: 'esc', run: () => this.escape() },
      { label: '⇥', run: () => this.shortcut('Tab') },
      { label: '⇤', run: () => this.shortcut('BTab') },
    ],
  });
  readonly languageKey = this.modKey({
    press: () => {
      this.pressLanguage();
    },
    alts: [
      { label: '☺', smile: true, run: () => this.open('emoji') },
      { label: 'Σ', run: () => this.open('math') },
    ],
  });
  readonly ctrlKey = this.modKey({
    press: () => {
      this.flush();
      this.out.toggleControl();
    },
    modifier: this.fingers.ctrl,
  });
  readonly altKey = this.modKey({
    press: () => {
      this.armedAlt = !this.armedAlt;
    },
    modifier: this.fingers.alt,
  });
  readonly enter = this.own(new TapKey({ ...this.common, held: this.held, press: () => this.pressEnter() }));
  readonly backspace = this.own(
    new TapKey({ ...this.common, held: this.held, press: () => this.pressBackspace(), repeats: true }),
  );
  readonly space = this.own(
    new SpaceKey({
      ...this.common,
      held: this.held,
      press: () => {
        this.pressSpace();
      },
      menu: (id) => this.out.menu?.(id),
    }),
  );
  /** Something is shown over the keys, which a finger beside it must not move. */
  readonly popupOpen = $derived.by(() => this.chars.look.popId !== '' || this.keys.some((key) => key.popped));

  constructor(out: Outlet) {
    this.out = out;
  }

  private modifier(): Modifier {
    return new Modifier(() => {
      this.settle(true);
    });
  }

  private own<T extends Resettable>(key: T): T {
    this.keys.push(key);
    return key;
  }

  /** A key with a name on it instead of a letter. */
  modKey(options: Omit<ModOptions, 'disabled' | 'dismiss'>): ModKey {
    return this.own(new ModKey({ ...options, ...this.common }));
  }

  /** What is being composed goes out as it is. */
  readonly flush = (): void => {
    const text = this.composer.flush();
    this.out.compose('');
    if (text) this.out.text(text, true);
  };

  /** For another terminal: what was armed was meant for the last one. */
  disarm(): void {
    this.armedAlt = false;
  }

  /** Whatever a finger still holds comes before the key, or the modifier, that is pressed now. */
  settle(modifier = false): void {
    this.held.settle();
    this.chars.commit(modifier);
  }

  /** The keyboard takes its fingers off everything. */
  reset(): void {
    this.chars.reset();
    for (const modifier of Object.values(this.fingers)) modifier.clear();
    this.armedAlt = false;
    this.arrows.clear();
    for (const key of this.keys) key.reset();
  }

  /** The keyboard goes from the page. */
  destroy(): void {
    this.reset();
    this.composer.reset();
    this.out.compose('');
  }

  readonly dismiss = (): void => {
    this.flush();
    this.reset();
    this.out.hide();
  };

  /** A modifier that was held with another key is not armed for the next one when it is let go. */
  spend(): void {
    for (const modifier of Object.values(this.fingers)) if (modifier.held) modifier.spent = true;
  }

  /** Which modifiers a letter goes with, though they may be let go before it. */
  chord(): Pick<ActiveChar, 'chordShift' | 'chordCtrl' | 'chordAlt'> {
    const { shift, ctrl, alt } = this.fingers;
    return { chordShift: shift.held, chordCtrl: ctrl.held, chordAlt: alt.held };
  }

  private once(): void {
    if (this.shift === 'once') this.shift = 'off';
  }

  /** A letter key was let go, or another one was pressed after it. */
  write(entry: ActiveChar): void {
    if (this.out.disabled()) return;
    const { latin } = entry.key;
    if ((this.ctrlActive || entry.chordCtrl) && latin) {
      this.flush();
      this.spend();
      this.out.key(`C-${latin}`);
    } else if (this.altActive || entry.chordAlt) this.writeWithAlt(entry);
    else {
      const shown = this.shownOn(entry);
      this.spend();
      // One that is armed is applied where the text goes out.
      this.type(this.fingers.ctrl.held || entry.chordCtrl ? controlText(shown) : shown);
    }
    this.once();
  }

  private shownOn({ key, swipedUp, altIndex, chordShift }: ActiveChar): string {
    return displayOf(key, {
      shiftActive: this.shiftActive,
      forceShift: swipedUp,
      altIndex,
      chordShift,
    });
  }

  private writeWithAlt(entry: ActiveChar): void {
    this.flush();
    this.spend();
    const { latin } = entry.key,
      shown = this.shownOn(entry),
      upper = entry.swipedUp || this.shiftActive || entry.chordShift;
    const raw = latin && JAMO.test(shown) ? (upper ? latin.toUpperCase() : latin) : shown;
    this.out.text(`\x1b${raw}`, false);
    this.armedAlt = false;
  }

  /** One character, which may be a part of a syllable. */
  private type(ch: string): void {
    if (this.language === 'ko' && JAMO.test(ch)) {
      const step = this.composer.input(ch);
      if (step.commit) this.out.text(step.commit, true);
      this.out.compose(step.composing);
      return;
    }
    this.plain(ch);
  }

  /** Text that is no part of a syllable. */
  readonly plain = (text: string): void => {
    this.flush();
    this.out.text(text, false);
  };

  private arrow(direction: Direction): unknown {
    if (this.out.disabled()) return;
    this.settle(true);
    this.flush();
    this.spend();
    return this.out.key(this.shiftActive ? `S-${direction}` : direction);
  }

  private escape(): void {
    this.flush();
    if (this.out.control()) this.out.toggleControl();
    else this.out.key('Escape');
  }

  /** What a finger still holds, and what is being composed, comes before what is done now. */
  readonly before = (act: () => void): void => {
    this.settle();
    this.flush();
    act();
  };

  readonly shortcut = (key: string): void => {
    this.before(() => this.out.key(key));
  };

  private pressBackspace(): unknown {
    if (this.out.disabled()) return;
    this.chars.commit();
    this.spend();
    if (this.altActive) {
      this.plain('\x1b\x7f');
      this.armedAlt = false;
      return;
    }
    if (this.composer.composing()) {
      const step = this.composer.backspace();
      if (step.handled) {
        this.out.compose(step.composing);
        return;
      }
    }
    return this.out.key('BSpace');
  }

  // The finger may still be on the letter before.
  private pressEnter(): void {
    this.chars.commit();
    this.flush();
    this.spend();
    if (this.altActive) {
      this.out.text('\x1b\r', false);
      this.armedAlt = false;
      return;
    }
    this.out.key('Enter');
  }

  private pressSpace(): void {
    this.chars.commit();
    this.flush();
    this.spend();
    if (this.fingers.ctrl.held) {
      this.out.key('C-Space');
      return;
    }
    this.out.text(this.altActive ? '\x1b ' : ' ', false);
    this.armedAlt = false;
  }

  private pressShift(): void {
    const now = performance.now();
    if (this.shift === 'off') {
      this.shift = 'once';
      this.lastShift = now;
    } else {
      const twice = this.language === 'en' && this.shift === 'once' && now - this.lastShift < DOUBLE_TAP_MS;
      this.shift = twice ? 'caps' : 'off';
    }
  }

  private open(next: Typist['mode']): void {
    this.turnTo(() => {
      this.mode = next;
    });
  }

  private pressLanguage(): void {
    if (this.mode !== 'text') {
      this.open('text');
      return;
    }
    this.turnTo(() => {
      this.language = this.language === 'ko' ? 'en' : 'ko';
      try {
        localStorage.setItem(LANGUAGE, this.language);
      } catch {
        /* ignore storage errors */
      }
    });
  }

  /** Other keys take the place of these. */
  private turnTo(change: () => void): void {
    this.settle();
    this.chars.clear();
    this.flush();
    change();
    this.shift = 'off';
  }
}
