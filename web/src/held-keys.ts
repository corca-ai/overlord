/** The key of the keyboard on the screen that acts when it is let go: Space, Enter or Backspace.
 *  Fast fingers overlap, so one still held acts as soon as the next is pressed, or the two
 *  would arrive the other way round. */
export class HeldKeys {
  private act: (() => void) | null = null;

  /** `act` ends the press, which takes it from here with `drop`, and does what the key does. */
  press(act: () => void): void {
    this.settle();
    this.act = act;
  }

  drop(act: () => void): void {
    if (this.act === act) this.act = null;
  }

  settle(): void {
    this.act?.();
  }
}
