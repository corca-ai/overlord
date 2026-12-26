import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';
import { followTheme, parseThemeChoice, resolveTerminal, resolveTheme } from '../web/src/theme';

test('an unset or unknown choice follows the system', () => {
  assert.equal(parseThemeChoice(null), 'system');
  assert.equal(parseThemeChoice('sepia'), 'system');
  assert.equal(parseThemeChoice('light'), 'light');
  assert.equal(resolveTheme('system', true), 'light');
  assert.equal(resolveTheme('system', false), 'dark');
  assert.equal(resolveTheme('dark', true), 'dark');
});

test('the terminal is light only when chosen and the app is light', () => {
  assert.equal(resolveTerminal(null, 'light'), 'dark');
  assert.equal(resolveTerminal('light', 'light'), 'light');
  assert.equal(resolveTerminal('light', 'dark'), 'dark');
});

test('the inline script in index.html resolves every case as theme.ts does', () => {
  const html = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
  const script = /<script>([^]*?)<\/script>/.exec(html)?.[1] ?? assert.fail('no inline script');
  for (const stored of [null, 'system', 'light', 'dark', 'sepia']) {
    for (const matches of [true, false]) {
      const dataset: { theme?: string } = {};
      runInNewContext(script, {
        localStorage: { getItem: () => stored },
        matchMedia: () => ({ matches }),
        document: { documentElement: { dataset } },
      });
      assert.equal(dataset.theme, resolveTheme(parseThemeChoice(stored), matches), `${stored}, light ${matches}`);
    }
  }
});

test('another tab changes the theme here too, and what else it stores does not', async () => {
  await import('./page/browser');
  let asked = 0;
  const media = Object.assign(new EventTarget(), { matches: false });
  const real = globalThis.matchMedia;
  globalThis.matchMedia = (() => (asked++, media)) as unknown as typeof matchMedia;
  try {
    followTheme();
    localStorage.setItem('overlord:theme', 'light');
    const tell = (key: string | null): void => void window.dispatchEvent(new StorageEvent('storage', { key }));
    const before = asked;
    tell('overlord-draft:|/a.txt');
    assert.equal(asked, before);
    tell('overlord:theme');
    assert.equal(document.documentElement.dataset['theme'], 'light');
    localStorage.clear();
    tell(null);
    assert.equal(document.documentElement.dataset['theme'], 'dark');
  } finally {
    globalThis.matchMedia = real;
  }
});
