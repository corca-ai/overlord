// A finger on a key of Overlord's own keyboard, as far as the keys have to know of it.
export interface Touch {
  pointerId: number;
  clientX: number;
  clientY: number;
}

/** Takes a finger for the key it came down on, which hears of it wherever it goes from there.
 *  The field that is typed into keeps the focus. False if the key does nothing now. */
export function grab(e: PointerEvent, disabled: boolean): boolean {
  e.preventDefault();
  e.stopPropagation();
  if (disabled) return false;
  try {
    (e.currentTarget as HTMLElement | null)?.setPointerCapture(e.pointerId);
  } catch {
    /* synthetic pointer */
  }
  return true;
}

export const keyHeight = (e: PointerEvent): number =>
  (e.currentTarget as HTMLElement | null)?.getBoundingClientRect().height || 41;
