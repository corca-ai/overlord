// The extensions as they are switched and filled in, while the host still answers.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, test } from 'node:test';
import './page/plain';
import { pass, useClock } from './page/clock';
import { FakeHost, Refusal } from './page/host';
import type { FieldOf } from '../web/src/extension-settings.svelte.ts';

const { ExtensionSettings } = await import('../web/src/extension-settings.svelte.ts');

useClock();
let mac: FakeHost;
let all: InstanceType<typeof ExtensionSettings>;
const stored = { on: true, values: {} as Record<string, unknown> };
const known = (): object => {
  const field = (type: string, name: string, secret = false): object => ({
    spec: { type, secret },
    value: stored.values[name] ?? null,
    configured: true,
  });
  const config = {
    name: field('string', 'name'),
    loud: field('bool', 'loud'),
    limit: field('number', 'limit'),
    pin: field('number', 'pin', true),
  };
  const ext = { id: 'x', kind: 'agent', enabled: stored.on, globs: [], missing_requires: [], config };
  return { api_version: 1, extensions: [ext] };
};
const field = (key: string, secret = false): FieldOf => ({ ext: all.extensions[0]!, key, secret });
const sent = (): Record<string, unknown>[] => mac.sent('/api/ext/config');

beforeEach(async () => {
  Object.assign(stored, { on: true, values: {} });
  mac = new FakeHost('mac', '', []);
  mac.answers['/api/capabilities'] = known;
  mac.answers['/api/ext/config'] = async (body) => {
    await new Promise((resolve) => setTimeout(resolve, 20));
    stored.on = (body['enabled'] as boolean | undefined) ?? stored.on;
    Object.assign(stored.values, body['config']);
    return known();
  };
  all = new ExtensionSettings();
  await all.load();
});
afterEach(() => {
  FakeHost.all.clear();
});

test('changes go one after another, and a refused choice is undone', async () => {
  mac.answers['/api/ext/config'] = async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
    return new Refusal(500, 'disk full');
  };
  void all.write(field('name'), 'v');
  void all.toggle(all.extensions[0]!);
  const box = all.check(field('loud'), true);
  await pass(10);
  assert.equal(sent().length, 1);
  await pass(60);
  assert.deepEqual([sent().length, sent()[1]!['enabled'], await box], [3, false, false]);
  assert.deepEqual([all.why(field('name')), all.typed(field('name')), all.error], ['disk full', 'v', 'disk full']);
});

test('what is typed on while an extension is saved stays, and two clicks are two changes', async () => {
  void all.write(field('name'), 'ab');
  all.type(field('name'), 'abcd');
  await pass(30);
  assert.deepEqual([stored.values['name'], all.typed(field('name'))], ['ab', 'abcd']);
  void all.toggle(all.extensions[0]!);
  void all.toggle(all.extensions[0]!);
  await pass(60);
  assert.deepEqual([sent().length, stored.on], [3, true]);
  await Promise.all([all.write(field('name'), 'abcd'), pass(30)]);
  assert.equal(all.typed(field('name')), undefined, 'saved, it is what the host tells');
});

test('an emptied number is taken back, and an emptied secret is kept', async () => {
  await Promise.all([all.count(field('limit'), ' '), pass(30)]);
  assert.deepEqual(
    sent().map((body) => body['config']),
    [{ limit: null }],
  );
  await all.count(field('pin', true), '');
  assert.equal(sent().length, 1);
  await Promise.all([all.count(field('pin', true), '12'), pass(30)]);
  assert.deepEqual(sent()[1]!['secrets'], { pin: '12' });
});

test('what is no number is refused, and why stays in sight while others are saved', async () => {
  await all.count(field('limit'), '1,5');
  await all.count(field('pin', true), '', true);
  assert.equal(sent().length, 0);
  await Promise.all([all.write(field('name'), 'v'), pass(30)]);
  assert.deepEqual([all.why(field('limit')), all.why(field('name'))], ['Not a number', '']);
});

test('a host that does not answer says why, and is asked again', async () => {
  mac.answers['/api/capabilities'] = () => new Refusal(500, 'broken');
  await all.load();
  assert.match(all.error, /broken/);
  mac.answers['/api/capabilities'] = known;
  await all.load();
  assert.deepEqual([all.error, all.extensions.length], ['', 1]);
});
