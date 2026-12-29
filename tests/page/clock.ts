// Time that passes only when a test says so: for code that waits, without waiting for it.
import { afterEach, beforeEach, mock } from 'node:test';

const { setImmediate: soon } = globalThis;
/** Shorter than anything that is waited for, so what one wait sets off is not late for the next. */
const STEP = 5;
let now = 0;

/** Every test of the file runs on such a clock. With `dates`, the time of day goes with it. */
export function useClock(dates = false): void {
  beforeEach(() => {
    now = 1000;
    if (dates) mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: Date.now() });
    else mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    mock.method(performance, 'now', () => now);
  });
  afterEach(() => {
    mock.timers.reset();
    mock.restoreAll();
  });
}

/** No time at all still lets through what was only put off. Minutes pass sooner in larger steps. */
export async function pass(ms: number, stride = STEP): Promise<void> {
  let left = ms;
  do {
    const step = Math.min(stride, left);
    left -= step;
    now += step;
    mock.timers.tick(step);
    // Promises that a timer has settled go on before the next step.
    await new Promise<void>((done) => soon(done));
  } while (left > 0);
}
