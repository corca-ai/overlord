// Lets Node import the app's components as they are: compiled for the browser, without a bundler.
import { readFileSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { fileURLToPath } from 'node:url';
import { transformSync } from 'esbuild';
import { compile, compileModule } from 'svelte/compiler';

const DEV = process.env['NODE_ENV'] !== 'production';

function compiled(url: string): string {
  const filename = fileURLToPath(url),
    source = readFileSync(filename, 'utf8');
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
