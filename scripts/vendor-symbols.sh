#!/bin/sh
# Build-time maintenance only. Pin and subset the monochrome media-control fallback.
set -eu
cd "$(dirname "$0")/.."
REV=e01865678215206327c6880911c8693237bb5a7f
DEST=web/vendor/noto-symbols2-e0186567
SYMBOL_TMP=$(mktemp -d)
trap 'rm -rf "$SYMBOL_TMP"' EXIT
BASE=https://raw.githubusercontent.com/google/fonts/$REV/ofl/notosanssymbols2
curl -fL "$BASE/NotoSansSymbols2-Regular.ttf" -o "$SYMBOL_TMP/font.ttf"
curl -fL "$BASE/OFL.txt" -o "$SYMBOL_TMP/OFL.txt"
printf '%s  %s\n' 7d5fb73b7ca67a6798101741f5d280a3d016a56a197afcd4199dbb57b4b82a21 "$SYMBOL_TMP/font.ttf" b118dd41337806a5d4797052c77caf3bd096aed783e5eb21b4d11154351e1ac0 "$SYMBOL_TMP/OFL.txt" | shasum -a 256 -c -
uv venv "$SYMBOL_TMP/venv"
uv pip install --python "$SYMBOL_TMP/venv/bin/python" 'fonttools[woff]==4.61.1' 'brotli==1.2.1' 'zopfli==0.4.3'
mkdir -p "$DEST"
"$SYMBOL_TMP/venv/bin/python" - "$SYMBOL_TMP/font.ttf" "$DEST/Symbols.woff2" <<'PY'
from fontTools.ttLib import TTFont
from fontTools import subset
import sys
font=TTFont(sys.argv[1],recalcTimestamp=False)
assert not any(table in font for table in ['COLR','CPAL','CBDT','CBLC','sbix','SVG '])
points=set(range(0x23f4,0x23fb))
assert points <= font.getBestCmap().keys()
options=subset.Options()
options.recalc_timestamp=False
subsetter=subset.Subsetter(options=options)
subsetter.populate(unicodes=points)
subsetter.subset(font)
assert set(font.getBestCmap())==points
font.flavor='woff2'
font.save(sys.argv[2])
print('Monochrome media controls U+23F4–U+23FA:',sys.argv[2])
PY
# Preserve the complete license text, normalizing upstream trailing whitespace.
LC_ALL=C sed 's/[[:blank:]]*$//' "$SYMBOL_TMP/OFL.txt" > "$DEST/OFL.txt"
