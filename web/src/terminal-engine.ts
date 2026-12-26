// What a terminal needs before it can be drawn: Ghostty's WASM and the fonts.
import { Ghostty } from 'ghostty-web';
import { FONT } from './terminal-render';

declare global {
  interface Window {
    /** The answer that index.html asked for ahead of time. */
    engineCode?: Promise<Response>;
  }
}

export const fontReady = Promise.all(
  [
    ...['400', '700'].map((weight) => document.fonts.load(`${weight} 14px "${FONT}"`)),
    document.fonts.load('400 14px "Noto Sans Symbols 2"', '⏵⏺'),
  ].map((request) =>
    request.catch((e: unknown) => {
      console.warn('Terminal font unavailable; using fallback', e);
    }),
  ),
);

/** Compiled while it arrives; Ghostty.load would wait for all of it first. */
async function loadEngineOnce(): Promise<Ghostty> {
  const wasm = window.engineCode ?? fetch('/vendor/ghostty-web-0.4.0/ghostty-vt.wasm');
  delete window.engineCode;
  const { instance } = await WebAssembly.instantiateStreaming(wasm, { env: { log: () => {} } });
  return new Ghostty(instance);
}
/** A module that failed stays failed until the page is loaded again, so a connection that is
 *  gone for a moment, as when a phone wakes, must not fail it. */
export async function loadEngine(): Promise<Ghostty> {
  for (const wait of [300, 1000, 3000, 8000]) {
    try {
      return await loadEngineOnce();
    } catch (e: unknown) {
      console.warn('Terminal engine unavailable; trying again', e);
      await new Promise((resolve) => setTimeout(resolve, wait));
    }
  }
  return loadEngineOnce();
}
