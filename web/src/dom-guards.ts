import { tick } from 'svelte';

/** Returns true when a native open dialog or the settings modal backdrop is mounted. */
export function hasOpenModal(): boolean {
  return Boolean(document.querySelector('dialog[open], .settings-backdrop'));
}

export function prefersReducedMotion(): boolean {
  return typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

export function isCoarsePointer(): boolean {
  return typeof matchMedia !== 'undefined' && matchMedia('(pointer: coarse)').matches;
}

type EscapeHandler = (e: KeyboardEvent) => void;
const escapes: EscapeHandler[] = [];
function onKey(e: KeyboardEvent): void {
  if (e.key !== 'Escape') return;
  for (const handler of [...escapes].reverse()) {
    handler(e);
    if (e.defaultPrevented) return;
  }
}

/** Registers a capture-phase Escape keydown listener and returns its cleanup function. What opened
 *  last is asked first, and one that prevents the default keeps the key from those beneath it. */
export function onEscapeCapture(handler: EscapeHandler): () => void {
  if (!escapes.length) document.addEventListener('keydown', onKey, true);
  escapes.push(handler);
  return () => {
    const at = escapes.lastIndexOf(handler);
    if (at >= 0) escapes.splice(at, 1);
    if (!escapes.length) document.removeEventListener('keydown', onKey, true);
  };
}

/** Notes what has the keyboard, and returns what gives it back once the taker is gone, unless
 *  something else has it by then. */
export function returnFocus(): () => void {
  const before = document.activeElement;
  return () => {
    void tick().then(() => {
      if (document.activeElement && document.activeElement !== document.body) return;
      if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
    });
  };
}
