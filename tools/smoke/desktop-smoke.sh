#!/bin/bash
# The smoke test of a packaged desktop app on Linux and macOS (tools/smoke/desktop-smoke.ps1 is the Windows one). The release workflow runs it on
# the app as it was installed from the package, on each system.
#
#   tools/smoke/desktop-smoke.sh <grayling-desktop> <grayling>
#
# What it checks, in order:
#   1. `grayling --version` of the program the app carries, and that the app carries the real pages (its `--version` says `pages: real`; a
#      build made before `npm run build` of apps/desktop/ui has the debug build's stand-in page).
#   2. The app starts (`--hidden`, with GRAYLING_FAKE=1 and a data folder of its own in a temporary place).
#   3. The engine host was started BY THE APP (its engine.json appears before this script has run a single `grayling` command), and the app
#      is connected to it (`grayling status` names the client `desktop`).
#   4. A suggestion is answered ("Please let me know if you have any ques" -> "tions"-like completion, shown).
#   5. A second start (`--settings`) tells the first and ends; the first is still there.
#   6. `--quit` ends the app; the host is stopped by `grayling stop` (it would end by itself after ten idle minutes); and nothing of Grayling's
#      or of its web view is left running.
# Linux needs a display: run it under `xvfb-run -a dbus-run-session -- tools/smoke/desktop-smoke.sh …`.
set -u
app="${1:?the grayling-desktop program}"
program="${2:?the grayling program}"
fail() { echo "SMOKE FAILED: $*" >&2; [ -f "$tmp/app.log" ] && { echo "--- app output"; head -40 "$tmp/app.log"; }; [ -f "$tmp/home/app.log" ] && { echo "--- app.log"; head -20 "$tmp/home/app.log"; }; cleanup; exit 1; }
tmp="$(mktemp -d)"
app_pid=""
cleanup() {
  "$program" stop >/dev/null 2>&1 || true
  [ -n "$app_pid" ] && kill -9 "$app_pid" 2>/dev/null || true
  pkill -9 -f "$tmp" 2>/dev/null || true
  rm -rf "$tmp"
}
mkdir -p "$tmp/home" "$tmp/xdg/data" "$tmp/xdg/config" "$tmp/xdg/cache"
export GRAYLING_FAKE=1 GRAYLING_HOME="$tmp/home" XDG_DATA_HOME="$tmp/xdg/data" XDG_CONFIG_HOME="$tmp/xdg/config" XDG_CACHE_HOME="$tmp/xdg/cache" NO_AT_BRIDGE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
unset GRAYLING_PROGRAM

echo "== 1. the program the app carries, and the pages"
"$program" --version || fail "grayling --version"
version_line="$("$app" --version 2>&1)" || fail "$app --version"
echo "$version_line"
case "$version_line" in
  *"pages: real"*) ;;
  *) fail "the app carries the stand-in page, not the real ones: build the pages first (cd apps/desktop/ui && npm ci && npm run build), then the app" ;;
esac

echo "== 2. the app starts"
"$app" --hidden >"$tmp/app.log" 2>&1 &
app_pid=$!

echo "== 3. the app starts the engine host and connects to it"
for _ in $(seq 1 120); do
  [ -f "$tmp/home/engine.json" ] && break
  kill -0 "$app_pid" 2>/dev/null || fail "the app ended by itself"
  sleep 0.5
done
[ -f "$tmp/home/engine.json" ] || fail "the engine host did not start within 60 s"
for _ in $(seq 1 60); do
  "$program" status 2>&1 | grep -q "desktop" && break
  sleep 0.5
done
"$program" status 2>&1 | grep -q "desktop" || fail "the host does not list the client desktop: $("$program" status 2>&1 | head -12)"
echo "connected: $("$program" status 2>&1 | grep Connected)"

echo "== 4. a suggestion is answered"
out="$("$program" suggest "Please let me know if you have any ques" --json 2>&1)"
echo "$out" | head -2
echo "$out" | grep -q '"show":true' || fail "no suggestion was shown: $out"
echo "$out" | grep -q '"word":"tion' || fail "the word is not the one the fake brain gives: $out"

echo "== 5. a second start shows Settings in the first and ends"
"$app" --settings general >/dev/null 2>&1 || fail "the second start failed"
sleep 2
kill -0 "$app_pid" 2>/dev/null || fail "the first copy ended when a second was started"

echo "== 6. quit"
"$app" --quit >/dev/null 2>&1
for _ in $(seq 1 40); do kill -0 "$app_pid" 2>/dev/null || break; sleep 0.25; done
kill -0 "$app_pid" 2>/dev/null && fail "the app did not end after --quit"
wait "$app_pid" 2>/dev/null
"$program" stop >/dev/null 2>&1
sleep 1
# What is left: a program named grayling or grayling-desktop (`ps` shortens a name to 15 characters on Linux and gives the whole path on macOS), or a
# web view's process of this test (WebKit on Linux: children of the app, which end with it).
left="$(ps -eo pid=,comm= | awk '{ n = split($2, a, "/"); b = a[n]; if (b ~ /^grayling(-deskto(p)?)?$/ || b ~ /^WebKit(Web|Network|GPU)/) print }')"
if [ -n "$left" ]; then
  fail "something is still running: $left"
fi
echo "nothing is left running"
cleanup
echo "SMOKE OK"
