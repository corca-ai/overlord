// Reads color tokens back from the live page, so the Design Atlas never restates a value.

/** The `oklch()` a color resolves to in the page's theme, or in the one given. */
export function resolveColor(value: string, theme?: 'dark' | 'light'): string {
  const probe = document.createElement('span');
  if (theme) probe.dataset['theme'] = theme;
  probe.style.color = value;
  document.body.append(probe);
  const { color } = getComputedStyle(probe);
  probe.remove();
  return color;
}

/** What each token is computed from: another token, or null for a hand-picked seed. */
export function tokenSources(): Map<string, string | null> {
  const sources = new Map<string, string | null>();
  for (const rule of rootRules([...document.styleSheets].flatMap((sheet) => [...sheet.cssRules]))) {
    for (const name of rule.style) {
      if (name.startsWith('--')) {
        const from = /^(?:oklch\(\s*from )?var\((--[\w-]+)\)/.exec(rule.style.getPropertyValue(name).trim());
        sources.set(name, from?.[1] ?? null);
      }
    }
  }
  return sources;
}

function rootRules(rules: readonly CSSRule[]): CSSStyleRule[] {
  return rules.flatMap((rule) => {
    if (rule instanceof CSSImportRule) return rootRules([...(rule.styleSheet?.cssRules ?? [])]);
    return rule instanceof CSSStyleRule && rule.selectorText.startsWith(':root') ? [rule] : [];
  });
}
