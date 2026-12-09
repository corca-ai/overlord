// Colour mode: follows the device (prefers-color-scheme) unless a person picks Light or Dark.
export type ThemeMode = 'system' | 'light' | 'dark';
export type Scheme = 'light' | 'dark';

export const THEME_MODES: readonly ThemeMode[] = ['system', 'light', 'dark'];
export const DEFAULT_THEME: ThemeMode = 'system';

/** Browser chrome colour per scheme: the sRGB value of --bg (a meta tag cannot take oklch). */
const CHROME: Record<Scheme, string> = { dark: '#0e1013', light: '#f0f4f7' };

export function normalizeTheme(raw: unknown): ThemeMode {
  return raw === 'light' || raw === 'dark' || raw === 'system' ? raw : DEFAULT_THEME;
}

export function resolveScheme(mode: ThemeMode, systemLight: boolean): Scheme {
  if (mode === 'system') return systemLight ? 'light' : 'dark';
  return mode;
}

function systemQuery(): MediaQueryList | null {
  return typeof matchMedia === 'function' ? matchMedia('(prefers-color-scheme: light)') : null;
}

/** Fired on window after the scheme on <html> changed, for canvases that bake colours in. */
export const SCHEME_EVENT = 'overlord:scheme';

/** Writes data-theme on <html> (tokens in theme.css and color-scheme follow it) and tints the browser chrome. */
function applyTheme(mode: ThemeMode): Scheme {
  const scheme = resolveScheme(mode, systemQuery()?.matches ?? false);
  const root = document.documentElement;
  if (root.dataset['theme'] !== scheme) {
    root.dataset['theme'] = scheme;
    window.dispatchEvent(new Event(SCHEME_EVENT));
  }
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', CHROME[scheme]);
  return scheme;
}

/** Calls `onChange` when the device setting flips; returns the unsubscribe function. */
function watchSystemScheme(onChange: () => void): () => void {
  const query = systemQuery();
  query?.addEventListener('change', onChange);
  return () => {
    query?.removeEventListener('change', onChange);
  };
}

/** Applies `mode` and, in system mode, keeps following the device; returns the cleanup for an effect. */
export function followTheme(mode: ThemeMode): () => void {
  applyTheme(mode);
  return mode === 'system'
    ? watchSystemScheme(() => {
        applyTheme(mode);
      })
    : () => {};
}

/** The scheme currently on <html>; dark before anything was applied. */
export function currentScheme(): Scheme {
  return document.documentElement.dataset['theme'] === 'light' ? 'light' : 'dark';
}
