#!/bin/sh
# SHA256SUMS of every file in a folder (not the SUMS file itself): `tools/release/checksums.sh <folder>`. Portable: sha256sum, or shasum on macOS.
set -eu
cd "${1:?folder}"
if command -v sha256sum >/dev/null 2>&1; then sum="sha256sum"; else sum="shasum -a 256"; fi
rm -f SHA256SUMS
# shellcheck disable=SC2086
find . -maxdepth 1 -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort | while read -r f; do $sum "$f"; done > SHA256SUMS
cat SHA256SUMS
