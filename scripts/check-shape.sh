#!/bin/sh
# Corners and transitions use the steps in web/src/shape.css (0, 50% and 1px hairlines aside).
# design.css is exempt: it draws the Design Atlas's phone and window frames.
set -eu

cd "$(dirname "$0")/.."
files=$(find web/src -name '*.css' -o -name '*.svelte' | grep -vE '/(shape|design)\.css$')
# shellcheck disable=SC2086
found=$(awk '
  /border-radius:/ && /border-radius: *[^;]*[0-9]px/ && !/border-radius: *1px/ { print FILENAME ":" FNR ": " $0 }
  /transition:/ { inside = 1 }
  inside && /transition:|^[[:space:]]+[a-z-]+ [0-9.]/ {
    line = $0; sub(/.*transition:/, "", line); sub(/;.*/, "", line)
    if (line ~ /[0-9.]m?s/) print FILENAME ":" FNR ": " $0
  }
  /;/ { inside = 0 }
' $files)
if [ -n "$found" ]; then
  echo "error: corner or transition outside the steps in web/src/shape.css:" >&2
  echo "$found" | cut -c1-200 >&2
  exit 1
fi
