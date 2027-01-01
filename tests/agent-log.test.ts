import assert from 'node:assert/strict';
import { afterEach, test } from 'node:test';
import './page/plain';
import { FakeHost, Refusal, session } from './page/host';

const { AgentLog } = await import('../web/src/agent-log.svelte.ts');

afterEach(() => {
  FakeHost.all.clear();
});

/** A log whose records are numbers: each stands at ten times its number and is ten long. */
class Records {
  name = 'a';
  count = 0;
  /** How many come at once. */
  most = 1000;
  asked: string[] = [];
  readonly log: InstanceType<typeof AgentLog>;

  constructor() {
    const host = new FakeHost('mac', '', [session('%1')]);
    host.answers['/api/log'] = (_, query) => {
      query.delete('pane');
      this.asked.push(String(query));
      const known = query.get('log') === this.name;
      const before = known ? query.get('before') : null,
        after = known ? query.get('after') : null;
      const end = before === null ? this.count : Number(before) / 10;
      const start = after === null ? Math.max(0, end - this.most) : Number(after) / 10;
      const entries = Array.from({ length: end - start }, (__, i) => ({
        pos: (start + i) * 10,
        kind: 'tool',
        text: String(start + i),
        id: `t${start + i}`,
      }));
      return {
        log: this.name,
        start: start * 10,
        end: end * 10,
        entries,
        failed: [] as string[],
      };
    };
    this.log = new AgentLog(
      () => '',
      () => '%1',
    );
  }
  get shown(): string {
    return this.log.entries.map((e) => e.text).join(' ');
  }
}

test('the end comes first, then only what was added, and what came before on request', async () => {
  const r = new Records();
  r.count = 5;
  r.most = 2;
  await r.log.refresh();
  assert.deepEqual([r.shown, r.log.more], ['3 4', true]);
  r.count = 6;
  await r.log.refresh();
  assert.equal(r.shown, '3 4 5');
  await r.log.earlier();
  await r.log.earlier();
  assert.deepEqual([r.shown, r.log.more], ['0 1 2 3 4 5', false]);
  await r.log.earlier();
  assert.deepEqual(r.asked, ['', 'log=a&after=50', 'log=a&before=30', 'log=a&before=10']);
});

test('a reader who went back is left alone until the end is in sight', async () => {
  const r = new Records();
  r.count = 2;
  await r.log.refresh();
  r.log.follow(false);
  r.count = 3;
  await r.log.refresh();
  assert.equal(r.shown, '0 1');
  r.log.follow(true);
  await new Promise(setImmediate);
  await r.log.refresh();
  assert.equal(r.shown, '0 1 2');
});

test('changes during an answer are asked for once', async () => {
  const r = new Records();
  r.count = 1;
  await Promise.all([r.log.refresh(), r.log.refresh(), r.log.refresh()]);
  assert.equal(r.asked.length, 2);
});

test('another log replaces the first, and a long one is let go at the top', async () => {
  const r = new Records();
  r.count = 2;
  await r.log.refresh();
  r.name = 'b';
  r.count = 1;
  await r.log.refresh();
  assert.equal(r.shown, '0');
  r.count = 400;
  await r.log.refresh();
  assert.deepEqual([r.log.entries.length, r.log.entries[0]?.text, r.log.more], [300, '100', true]);
  await r.log.earlier();
  assert.equal(r.log.entries.length, 400);
});

test('without a log it says so, and an outage keeps what is shown', async () => {
  const r = new Records(),
    host = FakeHost.of('')!;
  const answer = host.answers['/api/log']!;
  host.answers['/api/log'] = () => new Refusal(404, 'no log');
  await r.log.refresh();
  assert.ok(r.log.missing);
  host.answers['/api/log'] = answer;
  r.count = 1;
  await r.log.refresh();
  assert.ok(!r.log.missing);
  host.online = false;
  await r.log.refresh();
  await r.log.earlier();
  assert.deepEqual([r.shown, r.log.missing], ['0', false]);
});
