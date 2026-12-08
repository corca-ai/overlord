#!/bin/sh
# Build-time maintenance only: full glyph set, exact requested Mono family, no subset.
# Requires uv. The deployed binary needs neither Python nor external font/CDN access.
set -eu
cd "$(dirname "$0")/.."
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
URL=https://github.com/ryanoasis/nerd-fonts/releases/download/v3.5.1/Inconsolata.tar.xz
curl -fL "$URL" -o "$TMP/font.tar.xz"
printf '%s  %s\n' be1903b0016d398e3dc5b25814438b8d0fa44ca9e0ac5d9775130f406345d586 "$TMP/font.tar.xz" | shasum -a 256 -c -
tar -xJf "$TMP/font.tar.xz" -C "$TMP"
uv venv "$TMP/venv"
uv pip install --python "$TMP/venv/bin/python" 'fonttools[woff]==4.61.1' 'brotli==1.2.1' 'zopfli==0.4.3'
DEST=web/vendor/inconsolata-3.5.1
mkdir -p "$DEST"
"$TMP/venv/bin/python" - "$TMP" "$DEST" <<'PY'
from fontTools.ttLib import TTFont
from pathlib import Path
import sys
src, dest = map(Path, sys.argv[1:])
for style in ['Regular', 'Bold']:
    font = TTFont(src / f'InconsolataNerdFontMono-{style}.ttf', recalcTimestamp=False)
    font.flavor = 'woff2'
    font.save(dest / f'{style}.woff2')
PY
cp "$TMP/OFL.txt" "$DEST/"
