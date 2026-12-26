// Whether somebody is at this page. A window keeps its focus when its reader walks away, so
// what counts is that they did something here a short while ago.
const AWAY_AFTER = 120_000;
const SIGNS = ['pointerdown', 'pointermove', 'keydown', 'wheel', 'touchstart'] as const;

export class Presence {
  private last = Date.now();
  private away = false;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private readonly changed: (here: boolean) => void;

  constructor(changed: (here: boolean) => void) {
    this.changed = changed;
  }

  /** Milliseconds since they last did something here. */
  idle(): number {
    return Date.now() - this.last;
  }

  here(): boolean {
    return document.hasFocus() && this.idle() < AWAY_AFTER;
  }

  /** They did something just now. */
  readonly note = (): void => {
    // A computer that slept has not run the timer.
    const gone = this.idle() >= AWAY_AFTER;
    this.last = Date.now();
    if (this.away) this.watch();
    this.away = false;
    if (gone) this.changed(true);
  };

  /** The page lost its focus: their own doing, unless they had gone before. */
  left(): void {
    if (this.idle() < AWAY_AFTER) this.note();
  }

  private watch(): void {
    // Set again only when it runs out: the pointer moves far more often.
    this.timer = setTimeout(
      () => {
        if (this.idle() < AWAY_AFTER) {
          this.watch();
          return;
        }
        this.away = true;
        this.changed(false);
      },
      Math.max(0, AWAY_AFTER - this.idle()),
    );
  }

  attach(signal: AbortSignal): void {
    for (const sign of SIGNS) window.addEventListener(sign, this.note, { signal, passive: true, capture: true });
    signal.addEventListener('abort', () => {
      clearTimeout(this.timer);
    });
    this.watch();
  }
}
