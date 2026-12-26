#!/bin/sh
# Reproduce the pinned upstream bundle, with its inlined WASM taken out into a file. npm is needed only for this
# maintenance task, never to build or run overlord. Update the routes/imports
# and integrity together when deliberately upgrading ghostty-web.
set -eu
cd "$(dirname "$0")/.."
V=0.4.0
EXPECTED='sha512-0puDBik2qapbD/QQBW9o5ZHfXnZBqZWx/ctBiVtKZ6ZLds4NYb+wZuw1cRLXZk9zYovIQ908z3rvFhexAvc5Hg=='
DEST=web/vendor/ghostty-web-$V
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
(cd "$TMP" && npm pack --ignore-scripts --json "ghostty-web@$V" > pack.json)
node -e 'const fs=require("fs"),crypto=require("crypto"); const sum="sha512-"+crypto.createHash("sha512").update(fs.readFileSync(process.argv[1])).digest("base64"); if(sum!==process.argv[2]) throw Error("tarball integrity mismatch");' "$TMP/ghostty-web-$V.tgz" "$EXPECTED"
(cd "$TMP" && tar xzf "ghostty-web-$V.tgz")
mkdir -p "$DEST"
cp "$TMP/package/dist/"__vite-browser-external-*.js "$TMP/package/LICENSE" "$DEST/"
# Upstream inlines the WASM as base64. As a file of its own it is smaller, and the browser
# compiles it while it arrives.
node -e 'const fs=require("fs"),zlib=require("zlib"),[from,to,url]=process.argv.slice(1);
const parts=fs.readFileSync(from,"utf8").split(/data:application\/wasm;base64,([A-Za-z0-9+\/=]+)/);
if(parts.length!==3) throw Error("expected one inlined WASM");
fs.writeFileSync(to+"/ghostty-web.js",parts[0]+url+parts[2]);
fs.writeFileSync(to+"/ghostty-vt.wasm",Buffer.from(parts[1],"base64"));' \
  "$TMP/package/dist/ghostty-web.js" "$TMP" "/vendor/ghostty-web-$V/ghostty-vt.wasm"
for f in ghostty-web.js ghostty-vt.wasm; do gzip -9 -n -c "$TMP/$f" > "$DEST/$f.gz"; done
ls -la "$DEST"
