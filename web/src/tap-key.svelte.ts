// Enter and Backspace: they act when they are let go, or as soon as the next key is pressed.
import type { HeldKeys } from './held-keys';
import { repeater } from './key-repeat';
import { POPUP_DELAY_MS } from './vkb-char';
import type { Touch } from './vkb-touch';

const STRAYED = 28,
  REPEAT_AFTER = 320,
  REPEAT_EVERY = 55;

interface Options {
  held: HeldKeys;
  disabled: () => boolean;
  /** Resolves when the key has arrived, if it is to be repeated. */
  press: () => unknown;
  /** It goes on while it is held. */
  repeats?: boolean;
}

export class TapKey {
  active = $state(false);
  popped = $state(false);
  private contact: {
    id: number;
    startX: number;
    startY: number;
    repeated: boolean;
  } | null = null;
  private popping: ReturnType<typeof setTimeout> | undefined;
  private delay: ReturnType<typeof setTimeout> | undefined;
  private ticking: ReturnType<typeof setInterval> | undefined;
  private readonly repeat = repeater();
  private readonly on: Options;

  constructor(options: Options) {
    this.on = options;
  }

  readonly reset = (): void => {
    this.on.held.drop(this.release);
    clearTimeout(this.popping);
    clearTimeout(this.delay);
    clearInterval(this.ticking);
    this.contact = null;
    this.active = this.popped = false;
  };

  private readonly release = (): void => {
    const { contact } = this;
    this.reset();
    if (contact && !contact.repeated && !this.on.disabled()) void this.on.press();
  };

  private again(): void {
    if (this.on.disabled()) this.reset();
    else this.repeat(this.on.press);
  }

  down(at: Touch): void {
    // The other thumb may still be on this very key.
    this.on.held.press(this.release);
    const contact = {
      id: at.pointerId,
      startX: at.clientX,
      startY: at.clientY,
      repeated: false,
    };
    this.contact = contact;
    this.active = true;
    this.popping = setTimeout(() => {
      this.popped = true;
    }, POPUP_DELAY_MS);
    if (!this.on.repeats) return;
    this.delay = setTimeout(() => {
      contact.repeated = true;
      this.again();
      this.ticking = setInterval(() => {
        this.again();
      }, REPEAT_EVERY);
    }, REPEAT_AFTER);
  }

  move(at: Touch): boolean {
    const { contact } = this;
    if (contact?.id !== at.pointerId || contact.repeated) return false;
    if (Math.hypot(at.clientX - contact.startX, at.clientY - contact.startY) >= STRAYED) this.reset();
    return true;
  }

  up(at: Touch): boolean {
    if (this.contact?.id !== at.pointerId) return false;
    this.release();
    return true;
  }

  cancel(at: Touch): void {
    if (this.contact?.id === at.pointerId) this.reset();
  }
}
