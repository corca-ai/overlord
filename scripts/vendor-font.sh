#!/bin/sh
# Build-time maintenance only: full glyph set of the exact requested Mono family, in two
# parts: the text of each weight, and the icons both weights share.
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
uv pip install --python "$TMP/venv/bin/python" 'fonttools[woff]==4.63.0' 'brotli==1.2.0' 'zopfli==0.4.3'
DEST=web/vendor/inconsolata-3.5.1
mkdir -p "$DEST"
"$TMP/venv/bin/python" - "$TMP/InconsolataNerdFontMono-Regular.ttf" "$TMP/InconsolataNerdFontMono-Bold.ttf" "$DEST" <<'PY'
from fontTools import subset
from fontTools.ttLib import TTFont
import sys
regular, bold, dest = sys.argv[1:]
fonts = {'Regular': regular, 'Bold': bold}
every = set(TTFont(regular).getBestCmap())
powerline = set(range(0xE0A0, 0xE0D8))
icons = {c for c in every if 0xE000 <= c <= 0xF8FF or c >= 0xF0000} - powerline
a, b = TTFont(regular), TTFont(bold)
names = a.getBestCmap(), b.getBestCmap()
assert names[0].keys() == names[1].keys()
assert all(a['glyf'][names[0][c]] == b['glyf'][names[1][c]] for c in icons), 'icons differ by weight'
def save(source, points, name):
    font = TTFont(source, recalcTimestamp=False)
    options = subset.Options(layout_features=['*'], recalc_timestamp=False, drop_tables=['PfEd'])
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=points)
    subsetter.subset(font)
    assert set(font.getBestCmap()) == points
    font.flavor = 'woff2'
    font.save(f'{dest}/{name}.woff2')
for name, source in fonts.items():
    save(source, every - icons, name)
save(regular, icons, 'Icons')
PY
cp "$TMP/OFL.txt" "$DEST/"
