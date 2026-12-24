#!/usr/bin/env tsx
// Opens the Design Atlas in headless Chrome at each grid width and runs web/src/design-checks.ts in the page.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { createServer } from 'vite';
import type { CheckResult } from '../web/src/design-checks';

// Index rail, three modules, two modules, one module at true phone width.
const WIDTHS = [1600, 1440, 900, 390];
const THEMES = ['dark', 'light'];
const TIMEOUT_MS = 15_000;
const CHROMES = [
  process.env['CHROME_PATH'],
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  '/usr/bin/google-chrome',
  '/usr/bin/chromium',
];
const READY = `!!document.querySelector('.atlas-page main:not([inert]) .cm-content') && document.fonts.status === 'loaded'`;

type Send = (method: string, params?: object) => Promise<any>;

async function until<T>(what: string, probe: () => Promise<T | undefined> | T | undefined): Promise<T> {
  const deadline = Date.now() + TIMEOUT_MS;
  while (Date.now() < deadline) {
    const value = await probe();
    if (value) return value;
    await sleep(100);
  }
  throw new Error(`timed out waiting for ${what}`);
}

async function connect(profile: string, errors: string[]): Promise<{ send: Send; close: () => void }> {
  const portFile = path.join(profile, 'DevToolsActivePort');
  const port = await until('Chrome', () => (fs.existsSync(portFile) ? fs.readFileSync(portFile, 'utf8').split('\n')[0] : ''));
  const page = await until('a Chrome tab', async () => {
    const targets = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()) as { type: string; webSocketDebuggerUrl: string }[];
    return targets.find((t) => t.type === 'page');
  });
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => { ws.onopen = resolve; ws.onerror = reject; });
  const pending = new Map<number, { resolve: (value: unknown) => void; reject: (error: Error) => void }>();
  let id = 0;
  ws.onmessage = ({ data }) => {
    const msg = JSON.parse(String(data));
    if (msg.method === 'Runtime.exceptionThrown') {
      const thrown = msg.params.exceptionDetails;
      errors.push(thrown.exception?.description ?? thrown.text);
    }
    const call = pending.get(msg.id);
    pending.delete(msg.id);
    if (msg.error) call?.reject(new Error(msg.error.message));
    else call?.resolve(msg.result);
  };
  const send: Send = (method, params = {}) =>
    new Promise((resolve, reject) => {
      pending.set(++id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });
  return { send, close: () => { ws.close(); } };
}

async function evaluate(send: Send, expression: string): Promise<any> {
  const { result, exceptionDetails } = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
}

function report(view: string, results: CheckResult[], errors: string[]): boolean {
  const all = [...results, { id: 'page-errors', count: 1, details: errors.splice(0) }];
  for (const { id, count, details } of all) {
    const problems = count > 0 ? details : [...details, 'inspected nothing'];
    console.log(`${problems.length ? 'FAIL' : 'ok  '} ${view} ${id} (${count})`);
    for (const line of problems) console.log(`       ${line}`);
  }
  return all.every((r) => r.count > 0 && r.details.length === 0);
}

async function checkAll(url: string, profile: string): Promise<boolean> {
  const errors: string[] = [];
  const { send, close } = await connect(profile, errors);
  await send('Runtime.enable');
  // Fixtures are inert: never let a specimen reach a daemon behind the dev proxy.
  await send('Network.enable');
  await send('Network.setBlockedURLs', { urls: ['*/api/*'] });
  let ok = true;
  for (const [theme, width] of THEMES.flatMap((t) => WIDTHS.map((w) => [t, w] as const))) {
    const view = `${theme} ${width}px`;
    await send('Emulation.setDeviceMetricsOverride', { width, height: 900, deviceScaleFactor: 1, mobile: false });
    await send('Page.navigate', { url: `${url}?theme=${theme}` });
    // A navigation in flight destroys the page context, so a failed probe only means "not yet".
    const ready = until(`every specimen in ${view}`, () => evaluate(send, `innerWidth === ${width} && ${READY}`).catch(() => false));
    // Still run the checks after a timeout: they name what is missing.
    await ready.catch((error: Error) => errors.push(error.message));
    const results = await evaluate(send, `import('/src/design-checks.ts').then((m) => m.runDesignChecks())`);
    ok = report(view, results, errors) && ok;
  }
  close();
  return ok;
}

async function main(): Promise<boolean> {
  const chromePath = CHROMES.find((p) => p && fs.existsSync(p));
  if (!chromePath) throw new Error('Chrome not found; set CHROME_PATH');
  // Own cache and port, so a dev server that is already running stays untouched.
  const server = await createServer({ cacheDir: path.resolve('node_modules/.vite-design'), logLevel: 'error', server: { host: '127.0.0.1', port: 5199 } });
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'overlord-design-'));
  await server.listen();
  // On Linux a scrollbar would take 15px from the page; on a phone and on macOS it lies over it.
  const chrome = spawn(chromePath, ['--headless=new', '--hide-scrollbars', '--no-first-run', '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank'], { stdio: 'ignore' });
  const exited = new Promise((resolve) => chrome.once('exit', resolve));
  try {
    return await checkAll(`${server.resolvedUrls?.local[0]}design.html`, profile);
  } finally {
    chrome.kill();
    await exited;
    // Chrome's helpers outlive it for a moment and still write here. What they leave behind says nothing about the design.
    await fs.promises.rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }).catch((e: unknown) => {
      console.warn(`left ${profile} behind: ${String(e)}`);
    });
    await server.close();
  }
}

process.exit((await main()) ? 0 : 1);
