#!/bin/sh
# Enforce OKLCH-only colors in UI CSS and Svelte files (no rgb/rgba/hsl/hsla/hex literals).
set -eu

cd "$(dirname "$0")/.."
found=$(grep -rnE '(rgba?|hsla?)\(|(:|\s)#[0-9a-fA-F]{3,8}\b' web/src/*.css web/src/*.svelte || true)
if [ -n "$found" ]; then
  echo "error: non-OKLCH color literal found (use oklch(...) instead):" >&2
  echo "$found" >&2
  exit 1
fi
