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

# Colors are computed from the seeds in color.css, so no other file states one in numbers.
# Lightness math stays there too: it must follow the pole, or it breaks in one theme.
# design-fixtures.ts is exempt: it holds a sample document with its own styles.
found=$(grep -rnE 'oklch\([[:space:]]*[0-9.]|oklch\(from var\([a-z-]+\) (calc|[0-9])' web/src --include='*.css' --include='*.svelte' --include='*.ts' | grep -vE '^web/src/(color.css|design-fixtures.ts):' || true)
if [ -n "$found" ]; then
  echo "error: numeric oklch() or lightness math outside web/src/color.css (use a token or oklch(from var(--token) l ...)):" >&2
  echo "$found" >&2
  exit 1
fi

# A layout variable that shares a token's name silently breaks every color computed from it.
# Pointing a token at another token (--fg: var(--fg-muted)) is allowed.
tokens=$(sed -nE 's/^  --([a-z-]+):.*/\1/p' web/src/color.css | sort -u | paste -sd '|' -)
found=$(grep -rnE "(^|[[:space:];{])--($tokens):" web/src --include='*.css' --include='*.svelte' | grep -vE '^web/src/color.css:' | grep -vE ':[[:space:]]*var\(--[a-z-]+\);' || true)
if [ -n "$found" ]; then
  echo "error: a color token from web/src/color.css is redefined (rename the variable):" >&2
  echo "$found" >&2
  exit 1
fi
