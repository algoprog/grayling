#!/bin/bash
# The desktop app's real windows on Linux, driven like a person would: Xvfb, a session bus, WebKitWebDriver (which drives the app's own web
# view, the one the pages are shown in) and the engine host's fake brain. Pictures of every step and page are taken, every control is used, and
# what each does is read back from the files the app keeps. See docs/notes-shell.md and docs/e2e-shell.
#
#   tools/e2e/shell-linux.sh <grayling-desktop> <grayling> <out-dir> [dark|light]
#
# It needs what tools/e2e/shell.Dockerfile has: xvfb, dbus-x11, webkit2gtk-driver (WebKitWebDriver), node 22, imagemagick (for the pictures of the
# whole screen) and fonts. The app is a debug build made with the pages (apps/desktop/ui: npm run build) inside it. Nothing outside a
# temporary folder is touched (the pictures go to <out-dir>).
set -u
app="${1:?the grayling-desktop program}"
program="${2:?the grayling program}"
out="${3:?a folder for the pictures}"
theme="${4:-dark}"
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
tmp="$(mktemp -d)"
export GRAYLING_FAKE=1 GRAYLING_WEB_CONSOLE=1 GRAYLING_HOME="$tmp/home" XDG_DATA_HOME="$tmp/xdg/data" XDG_CONFIG_HOME="$tmp/xdg/config" XDG_CACHE_HOME="$tmp/xdg/cache" \
  NO_AT_BRIDGE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 TAURI_WEBVIEW_AUTOMATION=true LANG=C.UTF-8
unset GRAYLING_PROGRAM APPIMAGE
[ "$theme" = dark ] && export GTK_THEME=Adwaita:dark
mkdir -p "$GRAYLING_HOME" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
display=":$((90 + RANDOM % 9))"
rm -f "/tmp/.X${display#:}-lock"
Xvfb "$display" -screen 0 1100x800x24 -nolisten tcp >/dev/null 2>&1 &
xvfb=$!
export DISPLAY="$display"
sleep 1
eval "$(dbus-launch --sh-syntax)"
WebKitWebDriver --port=4445 >"$tmp/webdriver.log" 2>&1 &
driver=$!
sleep 1
node "$here/shell-linux.mjs" "$app" "$program" "$out" "$theme" "$tmp"
status=$?
kill "$driver" "$xvfb" "$DBUS_SESSION_BUS_PID" 2>/dev/null
"$program" stop >/dev/null 2>&1
pkill -9 -f "$tmp" 2>/dev/null
rm -rf "$tmp"
exit $status
