#!/bin/sh
# Checks (cargo clippy, all targets) a crate for the systems this computer cannot build for: `tools/check-cross.sh grayling-fetch`.
#
# `ring` (rustls' crypto, used by grayling-fetch) compiles a little C in its build script, which needs the target's headers. A check
# links nothing, so empty stand-ins for the few libc headers it includes are enough: they are made in a temporary folder. On a computer
# that has the real cross compilers (CI), run `cargo clippy --target …` as it is.
set -eu
crate="${1:-grayling-fetch}"
stub="$(mktemp -d)"
trap 'rm -rf "$stub"' EXIT
: > "$stub/TargetConditionals.h"
: > "$stub/stdlib.h"
printf '#define assert(x) ((void)0)\n' > "$stub/assert.h"
printf 'typedef __SIZE_TYPE__ size_t;\nvoid *memcpy(void *, const void *, size_t);\nvoid *memset(void *, int, size_t);\nint memcmp(const void *, const void *, size_t);\nvoid *memmove(void *, const void *, size_t);\nsize_t strlen(const char *);\n' > "$stub/string.h"
flags="-ffreestanding -nostdlibinc -I$stub"
for t in x86_64-pc-windows-gnu aarch64-apple-darwin; do
  rustup target add "$t" >/dev/null 2>&1 || true
  var="$(echo "$t" | tr '-' '_')"
  echo "== $t"
  env "CC_$var=clang" "CFLAGS_$var=$flags" "AR_$var=ar" cargo clippy -p "$crate" --all-targets --target "$t" -- -D warnings
done
