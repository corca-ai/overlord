import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { afterEach, test } from 'node:test';
import { runInNewContext } from 'node:vm';
import { session } from './page/host';
import { Page, until } from './page/page';

const SOURCE = readFileSync(new URL('../src/daemon/sw.js', import.meta.url), 'utf8');

interface Client {
  url: string;
  visibilityState: string;
  focused: boolean;
  answers: boolean;
  did: string[];
}

/** The service worker with these pages open; what it opens by itself is in `opened`. */
function worker(clients: Client[]) {
  const handlers = new Map<string, (event: unknown) => void>();
  const opened: string[] = [];
  const shown: string[] = [];
  const pages = clients.map((client) => {
    const page = {
      ...client,
      focus: async () => page,
      navigate: async (to: string) => void client.did.push(`load ${to}`),
      postMessage: (message: { open: string }, [port]: MessagePort[]) => {
        client.did.push(`go ${message.open}`);
        if (client.answers) port!.postMessage(true);
        port!.close();
      },
    };
    return page;
  });
  const self = {
    addEventListener: (type: string, run: (event: unknown) => void) => handlers.set(type, run),
    clients: { matchAll: async () => pages, openWindow: async (to: string) => void opened.push(to) },
    registration: { showNotification: async (title: string) => void shown.push(title) },
  };
  // It waits for an answer, but not in a test.
  const soon = (run: () => void): unknown => setTimeout(run, 300);
  runInNewContext(SOURCE, { self, URL, MessageChannel, setTimeout: soon, clearTimeout });
  const fire = async (type: string, event: Record<string, unknown>): Promise<void> => {
    let work: Promise<unknown> = Promise.resolve();
    handlers.get(type)!({ ...event, waitUntil: (p: Promise<unknown>) => (work = p) });
    await work;
  };
  const tap = (): Promise<void> =>
    fire('notificationclick', { notification: { close: () => {}, data: { url: '/t/mac/2' } } });
  return { fire, tap, opened, shown };
}

const client = (url: string, more: Partial<Client> = {}): Client => ({
  url: `https://mac.example${url}`,
  visibilityState: 'hidden',
  focused: false,
  answers: true,
  did: [],
  ...more,
});

test('a tap leads an open page to the terminal without loading it again, if it answers', async () => {
  const [file, page, old] = [client('/f/mac?file=a'), client('/'), client('/', { answers: false })];
  const first = worker([file, page]);
  await first.tap();
  assert.deepEqual([file.did, page.did, first.opened], [[], ['go /t/mac/2'], []]);
  await worker([old]).tap();
  assert.deepEqual(old.did, ['go /t/mac/2', 'load /t/mac/2']);
  const alone = worker([file]);
  await alone.tap();
  assert.deepEqual([file.did, alone.opened], [[], ['/t/mac/2']]);
});

test('nothing is shown over a page that is looked at, and a push without words is shown', async () => {
  const seen = worker([client('/', { visibilityState: 'visible', focused: true })]);
  await seen.fire('push', { data: { json: () => ({ title: 'mac' }) } });
  assert.deepEqual(seen.shown, []);
  await seen.fire('push', { data: { json: () => ({ title: 'mac', tag: 'overlord:test' }) } });
  assert.deepEqual(seen.shown, ['mac']);
  for (const [url, focused] of [
    ['/', false],
    ['/f/mac?file=a', true],
  ] as const) {
    const beside = worker([client(url, { visibilityState: 'visible', focused })]);
    await beside.fire('push', { data: { json: () => ({ title: 'mac' }) } });
    assert.deepEqual(beside.shown, ['mac'], url);
  }
  const hidden = worker([client('/')]);
  await hidden.fire('push', { data: null });
  assert.deepEqual(hidden.shown, ['Overlord']);
});

let page: Page | undefined;
afterEach(async () => {
  await page?.close();
  page = undefined;
});

test('the page goes to the terminal of a notification, and refuses one it does not know', async () => {
  const container = new EventTarget();
  Object.defineProperty(navigator, 'serviceWorker', { value: container, configurable: true });
  page = new Page({ hosts: { mac: [session('%1'), session('%2')] }, path: '/t/mac/1' });
  await until('the terminal', () => page!.screen().includes('screen of %1'));
  const tap = (open: string): boolean => {
    let answered = false;
    const ports = [{ postMessage: () => (answered = true) }];
    container.dispatchEvent(Object.assign(new Event('message'), { data: { open }, ports }));
    return answered;
  };
  assert.equal(tap('/t/elsewhere/2'), false);
  await page.click('Settings');
  await until('the settings', () => page!.find('.settings-backdrop'));
  assert.equal(tap('/t/mac/2'), true);
  await until('the other terminal', () => page!.screen().includes('screen of %2'));
  assert.equal(location.pathname, '/t/mac/2');
  assert.equal(page.find('.settings-backdrop'), null);
  Reflect.deleteProperty(navigator, 'serviceWorker');
});
