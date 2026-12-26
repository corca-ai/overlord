import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  activeTypography,
  DEFAULT_SETTINGS,
  loadLocalSettings,
  patchTypography,
  pushSettingsToHosts,
  saveLocalSettings,
  syncSettingsAcrossHosts,
} from '../web/src/settings';

function createMemoryStorage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() {
      return map.size;
    },
    clear: () => map.clear(),
    getItem: (k: string) => map.get(k) ?? null,
    key: (i: number) => [...map.keys()][i] ?? null,
    removeItem: (k: string) => {
      map.delete(k);
    },
    setItem: (k: string, v: string) => {
      map.set(k, v);
    },
  };
}

function withStorage(fn: () => void | Promise<void>): Promise<void> {
  const prev = globalThis.localStorage;
  Object.defineProperty(globalThis, 'localStorage', { value: createMemoryStorage(), configurable: true });
  return Promise.resolve(fn()).finally(() => {
    Object.defineProperty(globalThis, 'localStorage', { value: prev, configurable: true });
  });
}

test('loadLocalSettings falls back to defaults and clamps out-of-range mobile & desktop values', async () => {
  await withStorage(() => {
    assert.deepEqual(loadLocalSettings(), DEFAULT_SETTINGS);
    localStorage.setItem(
      'overlord:settings',
      JSON.stringify({
        uiScale: 2.5,
        termFontSize: 4,
        termLineHeight: 9.9,
        editorFontSize: 99,
        editorLineHeight: 0.2,
        desktopUiScale: 0.5,
        desktopTermFontSize: 30,
        desktopTermLineHeight: 0.5,
        desktopEditorFontSize: 5,
        desktopEditorLineHeight: 4,
        updatedAt: 1700000000.9,
      }),
    );
    assert.deepEqual(loadLocalSettings(), {
      uiScale: 1.35,
      termFontSize: 9,
      termLineHeight: 1.8,
      editorFontSize: 22,
      editorLineHeight: 1,
      desktopUiScale: 0.85,
      desktopTermFontSize: 22,
      desktopTermLineHeight: 1,
      desktopEditorFontSize: 9,
      desktopEditorLineHeight: 2,
      mobileRail: true,
      voiceHosts: '',
      voiceLanguage: '',
      voiceKeywords: '',
      updatedAt: 1700000000,
    });
  });
});

test('activeTypography and patchTypography isolate mobile and desktop profiles', () => {
  const withMobile = patchTypography(DEFAULT_SETTINGS, false, { uiScale: 1.1, termFontSize: 11 });
  const withBoth = patchTypography(withMobile, true, { uiScale: 1.25, termFontSize: 15, editorFontSize: 14 });
  assert.equal(activeTypography(withBoth, false).uiScale, 1.1);
  assert.equal(activeTypography(withBoth, false).termFontSize, 11);
  assert.equal(activeTypography(withBoth, true).uiScale, 1.25);
  assert.equal(activeTypography(withBoth, true).termFontSize, 15);
  assert.equal(activeTypography(withBoth, true).editorFontSize, 14);
});

test('saveLocalSettings persists values readable by loadLocalSettings', async () => {
  await withStorage(() => {
    const next = {
      ...DEFAULT_SETTINGS,
      uiScale: 1.15,
      termFontSize: 14,
      termLineHeight: 1.2,
      editorFontSize: 13,
      editorLineHeight: 1.6,
      desktopTermFontSize: 16,
      mobileRail: false,
      updatedAt: 42,
    };
    saveLocalSettings(next);
    assert.deepEqual(loadLocalSettings(), next);
  });
});

test('syncSettingsAcrossHosts adopts newest host timestamp and replicates to stale hosts', async () => {
  const posted: string[] = [];
  const prevFetch = globalThis.fetch;
  globalThis.fetch = async (input: string | URL | Request, init?: RequestInit) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
    if (init?.method === 'POST') {
      posted.push(url);
      return new Response('{}', { status: 200 });
    }
    const payload = url.startsWith('https://a.ts.net')
      ? {
          ui_scale: 1.2,
          term_font_size: 15,
          term_line_height: 1.1,
          editor_font_size: 14,
          editor_line_height: 1.6,
          desktop_term_font_size: 17,
          updated_at: 200,
        }
      : {
          ui_scale: 1.0,
          term_font_size: 12,
          term_line_height: 1.0,
          editor_font_size: 12,
          editor_line_height: 1.5,
          desktop_term_font_size: 13,
          updated_at: 100,
        };
    return new Response(JSON.stringify(payload), { status: 200 });
  };

  try {
    await withStorage(async () => {
      const merged = await syncSettingsAcrossHosts(['https://a.ts.net', 'https://b.ts.net'], DEFAULT_SETTINGS);
      assert.equal(merged.uiScale, 1.2);
      assert.equal(merged.termFontSize, 15);
      assert.equal(merged.desktopTermFontSize, 17);
      assert.equal(merged.updatedAt, 200);
      await new Promise((r) => setTimeout(r, 10));
      assert.deepEqual(posted, ['https://b.ts.net/api/settings']);
      const okCount = await pushSettingsToHosts(['https://a.ts.net'], merged);
      assert.equal(okCount, 1);
    });
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test('syncSettingsAcrossHosts does not clobber local edits made while peer fetches are in flight', async () => {
  const prevFetch = globalThis.fetch;
  let resolvePeer: ((r: Response) => void) | undefined;
  globalThis.fetch = async (_input: string | URL | Request, init?: RequestInit) => {
    if (init?.method === 'POST') return new Response('{}', { status: 200 });
    return await new Promise<Response>((r) => {
      resolvePeer = r;
    });
  };
  try {
    await withStorage(async () => {
      let live = { ...DEFAULT_SETTINGS, termFontSize: 12, updatedAt: 100 };
      saveLocalSettings(live);
      const pending = syncSettingsAcrossHosts(['https://a.ts.net'], () => live);
      // User edits settings while peer fetch is still in flight.
      live = { ...live, termFontSize: 18, updatedAt: 300 };
      saveLocalSettings(live);
      resolvePeer!(new Response(JSON.stringify({ term_font_size: 15, updated_at: 200 }), { status: 200 }));
      const merged = await pending;
      assert.equal(merged.termFontSize, 18);
      assert.equal(merged.updatedAt, 300);
      assert.equal(loadLocalSettings().termFontSize, 18);
    });
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test('a change is later than what it changes, though that came from a clock ahead of this one', () => {
  const ahead = { ...DEFAULT_SETTINGS, updatedAt: Date.now() + 60_000 };
  assert.equal(patchTypography(ahead, false, { termFontSize: 18 }).updatedAt, ahead.updatedAt + 1);
  assert.ok(patchTypography(DEFAULT_SETTINGS, false, { termFontSize: 18 }).updatedAt > Date.now() - 1000);
});
