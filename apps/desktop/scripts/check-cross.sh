#!/bin/sh
# Checks the desktop app (cargo clippy, all targets) for the systems this computer is not: `apps/desktop/scripts/check-cross.sh [TARGET...]`
# (default: both macOS targets and the three Windows ones). Nothing is linked, so no SDK is needed, but `ring` (rustls' crypto, which the
# updater uses) compiles a little C in its build script and wants the target's headers: empty stand-ins for the few it includes are made in
# a temporary folder, as in tools/check-cross.sh. On a computer that has the real tools (CI) run `cargo clippy --target …` as it is.
set -eu
here="$(cd "$(dirname "$0")/.." && pwd)"
stub="$(mktemp -d)"
trap 'rm -rf "$stub"' EXIT
: > "$stub/TargetConditionals.h"
: > "$stub/stdlib.h"
printf '#define assert(x) ((void)0)\n' > "$stub/assert.h"
printf 'typedef __SIZE_TYPE__ size_t;\nvoid *memcpy(void *, const void *, size_t);\nvoid *memset(void *, int, size_t);\nint memcmp(const void *, const void *, size_t);\nvoid *memmove(void *, const void *, size_t);\nsize_t strlen(const char *);\n' > "$stub/string.h"
# What MSVC's <intrin.h> declares and ring uses (clang knows these only with the Windows SDK's headers).
cat > "$stub/ms.h" <<'EOT'
#ifndef __ASSEMBLER__
unsigned long _byteswap_ulong(unsigned long);
unsigned long long _byteswap_uint64(unsigned long long);
unsigned long long _umul128(unsigned long long, unsigned long long, unsigned long long *);
unsigned char _addcarry_u64(unsigned char, unsigned long long, unsigned long long, unsigned long long *);
unsigned char _subborrow_u64(unsigned char, unsigned long long, unsigned long long, unsigned long long *);
#endif
EOT
# The resource compilers of Windows (tauri-winres wants one to embed the manifest): a check links nothing, so they only have to make the file
# they are asked for.
mkdir -p "$stub/bin"
for rc in llvm-rc x86_64-w64-mingw32-windres aarch64-w64-mingw32-windres; do
  cat > "$stub/bin/$rc" <<'EOT'
#!/bin/sh
# /FO out.res in.rc (llvm-rc) or -i in.rc -o out.o (windres): touch the output
out=""
prev=""
for a in "$@"; do
  case "$a" in /FO*|/fo*) out="${a#/??}" ;; esac
  [ "$prev" = "/FO" ] || [ "$prev" = "/fo" ] || [ "$prev" = "-o" ] && out="$a"
  prev="$a"
done
[ -n "$out" ] && : > "$out"
exit 0
EOT
  chmod +x "$stub/bin/$rc"
done
# `lib.exe`'s way of being asked for an archive (`-out:file`), for `ring`'s build script.
cat > "$stub/bin/msar" <<'EOT'
#!/bin/sh
for a in "$@"; do case "$a" in -out:*|/out:*|-OUT:*|/OUT:*) : > "${a#*:}" ;; esac; done
exit 0
EOT
chmod +x "$stub/bin/msar"
PATH="$stub/bin:$PATH"
flags="-ffreestanding -nostdlibinc -I$stub"
targets="${*:-aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-gnu x86_64-pc-windows-msvc aarch64-pc-windows-msvc}"
for t in $targets; do
  rustup target add "$t" >/dev/null 2>&1 || true
  var="$(echo "$t" | tr '-' '_')"
  echo "== $t"
  extra=""
  ar=ar
  case "$t" in *windows-msvc) extra="-include $stub/ms.h"; ar="$stub/bin/msar" ;; esac
  env "CC_$var=clang" "CFLAGS_$var=$flags $extra" "AR_$var=$ar" \
    cargo clippy --manifest-path "$here/src-tauri/Cargo.toml" --all-targets --target "$t" -- -D warnings
done
