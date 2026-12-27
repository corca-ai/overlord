// Lets Node import the app's components as they are: compiled for the browser, without a bundler.
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { basename } from 'node:path';
import { fileURLToPath } from 'node:url';
import { transformSync } from 'esbuild';
import { compile, compileModule, VERSION } from 'svelte/compiler';

const DEV = process.env['NODE_ENV'] !== 'production';

// Every test file is a process of its own, and most of them load the whole page.
const KEPT = fileURLToPath(new URL('../../node_modules/.cache/overlord-page/', import.meta.url));
mkdirSync(KEPT, { recursive: true });
const RECIPE = `${VERSION} ${DEV} ${readFileSync(fileURLToPath(import.meta.url), 'utf8')}`;

function compiled(url: string): string {
  const filename = fileURLToPath(url),
    source = readFileSync(filename, 'utf8');
  // One file for each source, signed with what it was made of. The signature comes last: coverage counts lines.
  const kept = KEPT + basename(filename);
  const signature = `\n//${createHash('sha256').update(`${RECIPE}\0${filename}\0${source}`).digest('hex')}`;
  try {
    const code = readFileSync(kept, 'utf8');
    if (code.endsWith(signature)) return code;
  } catch {
    // Not compiled yet.
  }
  const code = compileFile(filename, source) + signature;
  // Written aside and moved, so that no other process reads half of it.
  writeFileSync(`${kept}.${process.pid}`, code);
  renameSync(`${kept}.${process.pid}`, kept);
  return code;
}

function compileFile(filename: string, source: string): string {
  if (filename.endsWith('.svelte')) {
    return compile(source, { filename, generate: 'client', css: 'external', dev: DEV }).js.code;
  }
  const plain = transformSync(source, { loader: 'ts', target: 'es2022' }).code;
  return compileModule(plain, { filename, generate: 'client', dev: DEV }).js.code;
}

registerHooks({
  resolve(specifier, context, next) {
    // Svelte has another build for servers, which is what Node would get.
    const svelte = /^(svelte|esm-env)(\/|$)/.test(specifier);
    // Vite adds the extension to what a component imports.
    const bare =
      context.parentURL?.endsWith('.svelte') &&
      /^\.\.?\/[^?]*$/.test(specifier) &&
      !/\.(svelte|ts|css)$/.test(specifier);
    if (bare) return next(`${specifier}.ts`, context);
    return next(specifier, svelte ? { ...context, conditions: [...context.conditions, 'browser'] } : context);
  },
  load(url, context, next) {
    if (/\.svelte(\.ts)?$/.test(url)) return { format: 'module', source: compiled(url), shortCircuit: true };
    if (url.endsWith('.css')) return { format: 'module', source: '', shortCircuit: true };
    if (/\.svg(\?\w+)?$/.test(url)) {
      const text = url.endsWith('?raw') ? readFileSync(fileURLToPath(url), 'utf8') : url;
      return { format: 'module', source: `export default ${JSON.stringify(text)}`, shortCircuit: true };
    }
    return next(url, context);
  },
});
