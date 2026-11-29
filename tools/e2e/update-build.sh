#!/bin/bash
# One build of the app for the update test (Linux and macOS; tools/e2e/update-build.ps1 is Windows'): the version set in the Cargo.toml files, the engine
# host and the app built unsigned with the real pages, an overlay for the updater (the test's key, this computer's server), the package copied out.
#
#   tools/e2e/update-build.sh <version> <out folder> <overlay.json> [debug]
#
# Linux: out/Grayling.AppImage. macOS: out/Grayling.dmg and out/Grayling.app.tar.gz (what the updater downloads). The pages must be built
# (apps/desktop/ui/dist). `debug` builds the debug profile (quick, for trying the test where there is no CI).
set -euo pipefail
version="${1:?version}"; out="${2:?out folder}"; overlay="${3:?overlay.json}"; profile="${4:-release}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
mkdir -p "$out"
target="$(rustc -vV | sed -n 's/^host: //p')"
node tools/e2e/set-version.mjs "$version"
# A quick release profile: nothing here is for people.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_STRIP=none
node apps/desktop/scripts/stage-program.mjs --target "$target" --profile "$profile"
flag=""; [ "$profile" = "debug" ] && flag="--debug"
case "$(uname -s)" in
  Linux) bundles="appimage" ;;
  Darwin) bundles="app,dmg" ;;
  *) echo "update-build.sh is for Linux and macOS"; exit 2 ;;
esac
(cd apps/desktop/src-tauri && NO_STRIP=true npx --yes "@tauri-apps/cli@${TAURI_CLI:-2.13.0}" build $flag --ci --target "$target" --bundles "$bundles" --config "$overlay")
b="apps/desktop/src-tauri/target/$target/$profile/bundle"
[ -n "${CARGO_TARGET_DIR:-}" ] && b="$CARGO_TARGET_DIR/$target/$profile/bundle"
case "$(uname -s)" in
  Linux) cp "$b"/appimage/*"_${version}_"*.AppImage "$out/Grayling.AppImage" ;;
  Darwin)
    cp "$b"/dmg/*"_${version}_"*.dmg "$out/Grayling.dmg"
    tar -czf "$out/Grayling.app.tar.gz" -C "$b/macos" Grayling.app ;;
esac
ls -la "$out"
