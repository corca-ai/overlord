# ghostty-web 0.4.0

- Upstream: https://github.com/coder/ghostty-web
- Package: https://www.npmjs.com/package/ghostty-web/v/0.4.0
- Tarball: https://registry.npmjs.org/ghostty-web/-/ghostty-web-0.4.0.tgz
- Tarball integrity: `sha512-0puDBik2qapbD/QQBW9o5ZHfXnZBqZWx/ctBiVtKZ6ZLds4NYb+wZuw1cRLXZk9zYovIQ908z3rvFhexAvc5Hg==`
- License: MIT (see LICENSE).

`ghostty-web.js.gz` is the unmodified ESM distribution, gzip-compressed with
`gzip -9 -n`. Ghostty's WASM is inlined by upstream. The tiny browser-external
module is an upstream optional Node file-loader stub, not a runtime dependency.
Reproduce with `scripts/vendor-ghostty.sh`; no npm install or frontend build is
needed for overlord. No CDN or external runtime requests.
