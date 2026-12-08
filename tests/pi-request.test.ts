import assert from 'node:assert/strict';
import { test } from 'node:test';
import { mkdtempSync, readFileSync, existsSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';
import { runInNewContext } from 'node:vm';
import { transformSync } from 'esbuild';

test('Pi bridge tracks raw user requests, ignores injected input, switches sessions and cleans up', () => {
  const dir = mkdtempSync(join(tmpdir(), 'overlord-pi-request-'));
  const handlers = new Map<string, (event: unknown, ctx: unknown) => unknown>();
  const mod: { exports: Record<string, unknown> } = { exports: {} };
  const source = readFileSync(new URL('../assets/pi-request-preview.ts', import.meta.url), 'utf8');
  const js = transformSync(source, { loader: 'ts', format: 'cjs', target: 'es2022' }).code;
  runInNewContext(js, {
    module: mod,
    exports: mod.exports,
    require: createRequire(import.meta.url),
    process: { pid: 4242, uptime: () => 100, env: { OVERLORD_SOCK: join(dir, 'hook.sock') } },
  });
  const factory = mod.exports['default'];
  if (typeof factory !== 'function') throw Error('extension did not export a factory');
  factory({
    on(name: string, fn: unknown) {
      if (typeof fn !== 'function') throw Error('invalid handler');
      handlers.set(name, (e, c) => fn(e, c));
    },
  });
  let branch: unknown[] = [
    { type: 'message', message: { role: 'user', content: 'previous request' } },
    { type: 'message', message: { role: 'assistant', content: 'not a request' } },
  ];
  const ctx = { cwd: '/project', sessionManager: { getSessionId: () => 'fixture', getBranch: () => branch } };
  const file = join(dir, 'pi/4242.json');
  const read = (): Record<string, unknown> => JSON.parse(readFileSync(file, 'utf8')) as Record<string, unknown>;
  try {
    handlers.get('session_start')?.({}, ctx);
    assert.equal(read()['latest_request'], 'previous request');
    handlers.get('input')?.({ source: 'interactive', text: 'newest\n user request' }, ctx);
    assert.equal(read()['latest_request'], 'newest user request');
    handlers.get('input')?.({ source: 'extension', text: 'injected' }, ctx);
    assert.equal(read()['latest_request'], 'newest user request');
    assert.equal(statSync(file).mode & 0o777, 0o600);
    branch = [];
    handlers.get('session_start')?.({}, ctx);
    assert.equal(read()['latest_request'], null);
    handlers.get('input')?.({ source: 'rpc', text: '한'.repeat(300) }, ctx);
    assert.equal(read()['latest_request'], '한'.repeat(240) + '…');
    handlers.get('session_shutdown')?.({}, ctx);
    assert.equal(existsSync(file), false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
