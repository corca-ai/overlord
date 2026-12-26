// Follows the system appearance unless this device chose a theme. web/index.html applies the same
// rule before the first paint, so a light page never flashes dark.
export const THEME_CHOICES = ['system', 'light', 'dark'] as const;
export type ThemeChoice = (typeof THEME_CHOICES)[number];

/** The terminal stays dark unless this device lets it follow a light app. */
export const TERMINAL_CHOICES = ['dark', 'light'] as const;
export type TerminalChoice = (typeof TERMINAL_CHOICES)[number];

const STORAGE_KEY = 'overlord:theme';
const TERMINAL_KEY = 'overlord:terminal-theme';
const SYSTEM_LIGHT = '(prefers-color-scheme: light)';

export function parseThemeChoice(raw: string | null): ThemeChoice {
  return THEME_CHOICES.find((choice) => choice === raw) ?? 'system';
}

export function resolveTheme(choice: ThemeChoice, systemLight: boolean): 'light' | 'dark' {
  if (choice !== 'system') return choice;
  return systemLight ? 'light' : 'dark';
}

export function resolveTerminal(choice: string | null, app: 'light' | 'dark'): TerminalChoice {
  return choice === 'light' ? app : 'dark';
}

function load(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function store(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* localStorage unavailable */
  }
}

export const loadThemeChoice = (): ThemeChoice => parseThemeChoice(load(STORAGE_KEY));
export const loadTerminalChoice = (): TerminalChoice => (load(TERMINAL_KEY) === 'light' ? 'light' : 'dark');

/** What the terminal shows now; color.css reads the same attribute. */
export const terminalTheme = (): TerminalChoice =>
  document.documentElement.dataset['terminal'] === 'light' ? 'light' : 'dark';

const terminalWatchers = new Set<(theme: TerminalChoice) => void>();
export function onTerminalTheme(watcher: (theme: TerminalChoice) => void): () => void {
  terminalWatchers.add(watcher);
  return () => {
    terminalWatchers.delete(watcher);
  };
}

function applyTheme(choice: ThemeChoice): void {
  const root = document.documentElement.dataset,
    app = resolveTheme(choice, matchMedia(SYSTEM_LIGHT).matches),
    before = terminalTheme();
  root['theme'] = app;
  root['terminal'] = resolveTerminal(load(TERMINAL_KEY), app);
  const chrome = getComputedStyle(document.body).backgroundColor;
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', chrome);
  const after = terminalTheme();
  if (after !== before) for (const watcher of terminalWatchers) watcher(after);
}

export function chooseTheme(choice: ThemeChoice): void {
  store(STORAGE_KEY, choice);
  applyTheme(choice);
}

export function chooseTerminal(choice: TerminalChoice): void {
  store(TERMINAL_KEY, choice);
  applyTheme(loadThemeChoice());
}

/** Applies the stored choice, then keeps up with the system and with other tabs. */
export function followTheme(): void {
  const refresh = (): void => {
    applyTheme(loadThemeChoice());
  };
  refresh();
  matchMedia(SYSTEM_LIGHT).addEventListener('change', refresh);
  addEventListener('storage', ({ key }) => {
    // Without a name when everything was cleared.
    if (key === null || key === STORAGE_KEY || key === TERMINAL_KEY) refresh();
  });
}
