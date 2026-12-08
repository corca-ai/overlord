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

/** Registers a capture-phase Escape keydown listener on document and returns its cleanup function. */
export function onEscapeCapture(handler: (e: KeyboardEvent) => void): () => void {
  const onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') handler(e);
  };
  document.addEventListener('keydown', onKey, true);
  return () => {
    document.removeEventListener('keydown', onKey, true);
  };
}
