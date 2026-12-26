#!/bin/sh
# What a page loads before it can show anything: every script its index.html names.
set -eu
cd "$(dirname "$0")/../web/dist"
limit=163840
total=$(grep -oE '/assets/[^"]+\.js' index.html | sort -u | while read -r file; do gzip -c ".$file"; done | wc -c)
if [ "$total" -eq 0 ] || [ "$total" -gt "$limit" ]; then
  echo "startup scripts: ${total} B gzipped, allowed are 1 to ${limit} B" >&2
  exit 1
fi
echo "startup scripts: ${total} B gzipped"
