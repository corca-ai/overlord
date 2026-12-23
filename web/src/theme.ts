// Follows the system appearance unless this device chose a theme. web/index.html applies the same
// rule before the first paint, so a light page never flashes dark.
export const THEME_CHOICES = ['system', 'light', 'dark'] as const;
export type ThemeChoice = (typeof THEME_CHOICES)[number];

const STORAGE_KEY = 'overlord:theme';
const SYSTEM_LIGHT = '(prefers-color-scheme: light)';

export function parseThemeChoice(raw: string | null): ThemeChoice {
  return THEME_CHOICES.find((choice) => choice === raw) ?? 'system';
}

export function resolveTheme(choice: ThemeChoice, systemLight: boolean): 'light' | 'dark' {
  if (choice !== 'system') return choice;
  return systemLight ? 'light' : 'dark';
}

export function loadThemeChoice(): ThemeChoice {
  try {
    return parseThemeChoice(localStorage.getItem(STORAGE_KEY));
  } catch {
    return 'system';
  }
}

function applyTheme(choice: ThemeChoice): void {
  document.documentElement.dataset['theme'] = resolveTheme(choice, matchMedia(SYSTEM_LIGHT).matches);
  const chrome = getComputedStyle(document.body).backgroundColor;
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', chrome);
}

export function chooseTheme(choice: ThemeChoice): void {
  try {
    localStorage.setItem(STORAGE_KEY, choice);
  } catch {
    /* localStorage unavailable */
  }
  applyTheme(choice);
}

/** Applies the stored choice, then keeps up with the system and with other tabs. */
export function followTheme(): void {
  const refresh = (): void => {
    applyTheme(loadThemeChoice());
  };
  refresh();
  matchMedia(SYSTEM_LIGHT).addEventListener('change', refresh);
  addEventListener('storage', refresh);
}
