// Settings that several devices and hosts share, also while a host still answers.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import './page/plain';
import { pass, useClock } from './page/clock';
import { FakeHost } from './page/host';
import { loadLocalSettings, patchTypography, type AppSettings } from '../web/src/settings';

const { SettingsSync } = await import('../web/src/settings-sync.svelte.ts');

useClock(true);
const WHOLE = {
  ui_scale: 1.2,
  term_font_size: 12,
  term_line_height: 1,
  editor_font_size: 12,
  editor_line_height: 1.5,
  desktop_ui_scale: 1,
  desktop_term_font_size: 12,
  desktop_term_line_height: 1,
  desktop_editor_font_size: 12,
  desktop_editor_line_height: 1.5,
  mobile_rail: false,
  voice_hosts: '',
  voice_language: '',
  voice_keywords: 'alpha',
  updated_at: 1000,
};
type Stored = Partial<typeof WHOLE>;
const URLS: Record<string, string> = { mac: '', mini: 'https://mini' };
let stored: Record<string, Stored>;
/** Holds back what a host tells, one entry for each question. */
let gates: Promise<void>[];
let sync: InstanceType<typeof SettingsSync>;

beforeEach(() => {
  localStorage.clear();
  gates = [];
  stored = { mac: { ...WHOLE }, mini: { ...WHOLE } };
  for (const [name, url] of Object.entries(URLS)) {
    // Keeps its settings as the daemon does.
    new FakeHost(name, url, []).answers['/api/settings'] = async (body) => {
      if (body['updated_at'] === undefined) {
        const told = stored[name];
        await gates.shift();
        return told;
      }
      if (Number(body['updated_at']) >= stored[name]!.updated_at!) stored[name] = body;
      return stored[name];
    };
  }
  sync = new SettingsSync(
    () => Object.values(URLS),
    () => false,
  );
});
afterEach(() => {
  FakeHost.all.clear();
});

const scale = (uiScale: number): void => {
  sync.change(patchTypography(now(), false, { uiScale }));
};
const now = (): AppSettings => ({ ...sync.current });
const gate = (): (() => void) => {
  let open = (): void => {};
  gates.push(new Promise((resolve) => (open = resolve)));
  return open;
};
const each = (field: keyof typeof WHOLE): unknown[] => Object.values(stored).map((s) => s[field]);

test('a change reaches every host and this device', async () => {
  await sync.sync();
  scale(1.3);
  assert.equal(sync.note, 'Syncing…');
  await pass(5);
  assert.equal(sync.note, 'Synced to 2/2 hosts');
  assert.deepEqual(each('ui_scale'), [1.3, 1.3]);
  assert.equal(loadLocalSettings().uiScale, 1.3);
});

test('a host that knows fewer settings does not take them from the others', async () => {
  stored['mac'] = { ui_scale: 1.2, updated_at: 1000 };
  await sync.sync();
  scale(1.3);
  await pass(5);
  assert.deepEqual([stored['mini']!.voice_keywords, stored['mini']!.mobile_rail], ['alpha', false]);
});

test('a change made before a host has told of a newer one keeps both', async () => {
  await sync.sync();
  for (const name of ['mac', 'mini'])
    stored[name] = { ...WHOLE, voice_keywords: 'from the phone', updated_at: Date.now() - 10 };
  const answers = [gate(), gate()];
  const looking = sync.sync();
  scale(1.3);
  for (const answer of answers) answer();
  await looking;
  await pass(5);
  assert.deepEqual([each('voice_keywords'), each('ui_scale')], [Array(2).fill('from the phone'), [1.3, 1.3]]);
});

test('what a slow host tells of an earlier change of this page undoes nothing', async () => {
  await sync.sync();
  const mini = FakeHost.of('https://mini')!,
    answer = mini.answers['/api/settings']!;
  let release = (): void => {};
  const held = new Promise<void>((resolve) => (release = resolve));
  let told: Stored = {};
  mini.answers['/api/settings'] = async (body, query) => {
    if (body['updated_at'] !== undefined) return answer(body, query);
    await held;
    return told;
  };
  const looking = sync.sync();
  scale(1.3);
  await pass(5);
  told = { ...stored['mini'] };
  scale(1.2);
  await pass(5);
  release();
  await looking;
  await pass(5);
  assert.deepEqual([sync.current.uiScale, each('ui_scale')], [1.2, [1.2, 1.2]]);
});

test('a change made during one look is not forgotten by the next', async () => {
  await sync.sync();
  const answers = [gate(), gate()];
  const first = sync.sync();
  scale(1.3);
  await pass(5);
  for (const name of ['mac', 'mini'])
    stored[name] = { ...WHOLE, voice_keywords: 'from the phone', updated_at: Date.now() + 10 };
  await sync.sync();
  for (const answer of answers) answer();
  await first;
  await pass(5);
  assert.deepEqual([each('voice_keywords'), each('ui_scale')], [Array(2).fill('from the phone'), [1.3, 1.3]]);
});

test('two overlapping looks at the hosts do not undo what another device has chosen', async () => {
  await sync.sync();
  // Another device changes the keywords, and changes them back before the first look is over.
  stored['mini'] = { ...WHOLE, voice_keywords: 'beta', updated_at: 2000 };
  gates.push(Promise.resolve());
  const release = gate();
  const first = sync.sync();
  await pass(30);
  for (const name of ['mac', 'mini']) stored[name] = { ...WHOLE, ui_scale: 1.1, updated_at: 3000 };
  await sync.sync();
  release();
  await first;
  await pass(5);
  assert.deepEqual([each('voice_keywords'), each('updated_at')], [Array(2).fill('alpha'), [3000, 3000]]);
});
