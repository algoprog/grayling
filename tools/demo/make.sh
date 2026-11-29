#!/bin/sh
# Makes docs/images/* and brand/social.png again. The engine must be running on 8831 (see README.md).
set -e
cd "$(dirname "$0")"
[ -d node_modules ] || npm ci
export GRAYLING_WEB="${GRAYLING_WEB:-$PWD/../../packages/grayling/dist}"
[ -f "$GRAYLING_WEB/web/index.js" ] || { echo "build packages/grayling first (npm ci && npm run build), or set GRAYLING_WEB" >&2; exit 1; }
out=../../docs/images
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for theme in dark light; do
  node film.mjs "$theme" "$tmp/film-$theme"
  python3 assemble.py "$tmp/film-$theme" "$out" "$theme" --still-take 3
done
STILLS_JSON="$tmp/stills.json" node stills.mjs "$out" ../../brand
node -e "
const fs = require('fs');
const r = (f) => JSON.parse(fs.readFileSync(f, 'utf8'));
fs.writeFileSync('shown.json', JSON.stringify({ film: r('$tmp/film-dark/takes.json'), stills: r('$tmp/stills.json') }, null, 1) + '\n');
"
