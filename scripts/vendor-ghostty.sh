#!/bin/sh
# Reproduce the pinned, unmodified upstream bundle. npm is needed only for this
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
# WASM is already inlined in this upstream JS; no separate .wasm download.
gzip -9 -n -c "$TMP/package/dist/ghostty-web.js" > "$DEST/ghostty-web.js.gz"
ls -la "$DEST"
