import { resolve } from 'node:path';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
export default defineConfig({
  root: 'web',
  plugins: [svelte()],
  define: {
    // mathjax-full/js/components/version.js falls back to eval('require') when unset.
    PACKAGE_VERSION: JSON.stringify('3.2.1'),
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    manifest: true,
    target: 'es2022',
    rollupOptions: {
      input: {
        index: resolve(import.meta.dirname, 'web/index.html'),
        design: resolve(import.meta.dirname, 'web/design.html'),
      },
      external: ['ghostty-web'],
      output: { paths: { 'ghostty-web': '/vendor/ghostty-web-0.4.0/ghostty-web.js' } },
    },
  },
  server: {
    // Development only: tests/browser_fixture.py daemon. Present the request as
    // same-origin loopback so the daemon's Host/Origin allowlist stays strict.
    // Fonts under web/vendor are served by Vite itself, as in the production bundle.
    proxy: Object.fromEntries(
      ['/api', '^/vendor/ghostty-web-'].map((path) => [
        path,
        {
          target: 'http://127.0.0.1:17379',
          changeOrigin: true,
          configure: (proxy: {
            on: (event: 'proxyReq', fn: (request: { removeHeader: (name: string) => void }) => void) => void;
          }) => {
            proxy.on('proxyReq', (request) => {
              request.removeHeader('origin');
            });
          },
        },
      ]),
    ),
    fs: { allow: ['..'] },
  },
});
