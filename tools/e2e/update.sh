#!/bin/bash
# The app updates itself: Linux (the AppImage) and macOS (the .app). tools/e2e/update.ps1 is Windows'. .github/workflows/e2e-update.yml builds the
# app as 0.1.0 and as 0.1.1 and runs this.
#
#   tools/e2e/update.sh --os linux|macos --old <0.1.0 package> --new <0.1.1 update file> --badsig <file> --work <folder>
#
#   --old     Linux: the AppImage. macOS: the .dmg.
#   --new     Linux: Grayling-linux-x64.AppImage. macOS: Grayling-macos-arm64.app.tar.gz. Each with its `.sig` beside it (made with the key the app
#             was built with, by `tauri signer sign`).
#   --badsig  a well formed signature of something else, made with the same key (the updater must refuse what it does not sign).
#
# The app is built unsigned, with the real pages, its updater pointed at http://127.0.0.1:8899/latest.json, which tools/e2e/update-server.mjs serves.
# The 0.1.0 app is installed as a person does (Linux: the AppImage in a folder; macOS: copied from the .dmg to /Applications), started with
# GRAYLING_FAKE=1 and `welcomed` in its settings; a second client (the Node client, `other`) holds the engine host. GRAYLING_TEST_UPDATE=install
# makes the app look for an update and install it three seconds after its start (honoured only with GRAYLING_FAKE=1).
#
# What it checks:
#   - a wrong signature, a truncated file and a download that stands still (cut short by GRAYLING_TEST_UPDATE_STALL=8) are refused: 0.1.0 goes on, nothing is
#     changed (the installed copy, desktop.json, the data), nothing is left over; no server at all is quiet and gives the page's error;
#   - the update: within two minutes 0.1.1 runs (the app's and the engine host's version), one app and one `grayling serve`, the other client is connected again
#     by itself, desktop.json and the data are kept, nothing is left over, a second start (`--settings`) is answered by the running app;
#   - the process that reads text boxes has no TCP or UDP socket at any time (sampled every 0.2 s from outside), the updater's process has;
#   - quitting ends the engine host too when nobody else uses it (and does not while the other client is there);
#   - the update by itself (last): with `check_updates` off nothing is looked at; on, the app looks, downloads at once, waits while the other client "types"
#     (asks the engine host for suggestions), installs after the quiet time, and comes back hidden, with what to say once in Settings
#     (GRAYLING_TEST_UPDATE_FIRST / _EVERY / _QUIET: seconds, honoured only with GRAYLING_FAKE=1).
set -u

os="" old="" new="" badsig="" work=""
while [ $# -gt 0 ]; do
  case "$1" in
    --os) os="$2"; shift 2 ;;
    --old) old="$2"; shift 2 ;;
    --new) new="$2"; shift 2 ;;
    --badsig) badsig="$2"; shift 2 ;;
    --work) work="$2"; shift 2 ;;
    *) echo "unknown argument $1"; exit 2 ;;
  esac
done
[ -n "$os" ] && [ -f "$old" ] && [ -f "$new" ] && [ -f "$new.sig" ] && [ -f "$badsig" ] && [ -n "$work" ] || { sed -n '2,12p' "$0"; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$work"
W="$(cd "$work" && pwd)"
HOME_DIR="$W/home"
PORT=8899
PASS=0
FAIL=0

say() { printf '%s\n' "$*"; }
ok() { PASS=$((PASS + 1)); say "ok   $*"; }
bad() {
  FAIL=$((FAIL + 1)); say "FAIL $*"
  # What runs of ours, to read the failure by (and what the script itself takes for ours).
  say "     procs: $(procs | tr '\n' ';')  counts: app $(count_of app), host $(count_of host), updater $(count_of updater)"
  ps -eo pid=,ppid=,stat=,etime=,args= 2>/dev/null | grep -i grayling | grep -v -e grep | cut -c1-240 | sed 's/^/     ps: /'
}
check() { # description, command...
  local d="$1"; shift
  if "$@" >/dev/null 2>&1; then ok "$d"; else bad "$d"; fi
}
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum | cut -d' ' -f1; else shasum -a 256 | cut -d' ' -f1; fi; }
now() { date +%s; }

# ---- where things are ---------------------------------------------------------------------------------------------------------

case "$os" in
  linux)
    INSTALL_DIR="$W/apps"
    APP_FILE="$INSTALL_DIR/Grayling.AppImage"
    APP="$APP_FILE"
    APP_MARK="usr/bin/grayling-desktop"
    HOST_MARK="usr/bin/grayling serve"
    export XDG_DATA_HOME="$W/xdg/data" XDG_CONFIG_HOME="$W/xdg/config" XDG_CACHE_HOME="$W/xdg/cache" NO_AT_BRIDGE=1 WEBKIT_DISABLE_COMPOSITING_MODE=1
    mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME"
    TMP_ROOT="${TMPDIR:-/tmp}"
    ;;
  macos)
    INSTALL_DIR="/Applications"
    APP_FILE="/Applications/Grayling.app"
    APP="$APP_FILE/Contents/MacOS/grayling-desktop"
    APP_MARK="Grayling.app/Contents/MacOS/grayling-desktop"
    HOST_MARK="Grayling.app/Contents/MacOS/grayling serve"
    TMP_ROOT="${TMPDIR:-/tmp}"
    ;;
  *) say "--os is linux or macos"; exit 2 ;;
esac
export GRAYLING_HOME="$HOME_DIR"
export GRAYLING_FAKE=1
unset GRAYLING_PROGRAM GRAYLING_TEST_UPDATE GRAYLING_TEST_UPDATE_STALL GRAYLING_TEST_UPDATE_FIRST GRAYLING_TEST_UPDATE_EVERY GRAYLING_TEST_UPDATE_QUIET

# What is running of ours: "pid kind" for kind app (the process that reads text boxes), updater (`--updates`), host (`grayling serve`).
# Linux: by the program each process runs (the AppImage's AppRun starts it as `grayling-desktop --settings`, with no path). macOS: by the path.
procs() {
  if [ "$os" = "linux" ]; then
    local d pid exe args
    for d in /proc/[0-9]*; do
      pid="${d#/proc/}"
      exe="$(readlink "$d/exe" 2>/dev/null)" || continue
      case "$exe" in
        */.mount_*/usr/bin/grayling-desktop | */appimage_extracted_*/usr/bin/grayling-desktop)
          args="$(tr '\0' ' ' < "$d/cmdline" 2>/dev/null)"
          case "$args" in *--updates*) echo "$pid updater" ;; *) echo "$pid app" ;; esac ;;
        */.mount_*/usr/bin/grayling | */appimage_extracted_*/usr/bin/grayling)
          args="$(tr '\0' ' ' < "$d/cmdline" 2>/dev/null)"
          case "$args" in *" serve"*) echo "$pid host" ;; esac ;;
      esac
    done
    return 0
  fi
  # (The marks go in through the environment: on the command line of awk itself they would match the awk that looks.)
  ps -eo pid=,args= | APP_MARK="$APP_MARK" HOST_MARK="$HOST_MARK" awk '
    BEGIN { app = ENVIRON["APP_MARK"]; host = ENVIRON["HOST_MARK"] }
    { pid = $1; line = $0; sub(/^ *[0-9]+ +/, "", line) }
    index(line, host) > 0 { print pid, "host"; next }
    index(line, app) > 0 { print pid, (index(line, "--updates") > 0 ? "updater" : "app") }'
}
pids_of() { procs | awk -v k="$1" '$2 == k { print $1 }'; }
count_of() { pids_of "$1" | wc -l | tr -d ' '; }
count_is() { [ "$(count_of "$1")" = "$2" ]; }
have_app() { [ -n "$(pids_of app)" ]; }
has_client() { probe clients | grep -q "$1"; }
not_alive() { ! kill -0 "$1" 2>/dev/null; }

wait_for() { # seconds, command...
  local secs="$1"; shift
  local end=$(( $(now) + secs ))
  while [ "$(now)" -lt "$end" ]; do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 0.5
  done
  return 1
}

probe() { node "$root/tools/e2e/update-probe.mjs" "$HOME_DIR" "$1" 2>/dev/null; }
app_version() { probe desktop; }
host_version() { probe engine; }

# ---- install, start, quit -------------------------------------------------------------------------------------------------------

mount_point="$W/dmg"
install_old() {
  case "$os" in
    linux)
      mkdir -p "$INSTALL_DIR"
      cp "$old" "$APP_FILE"
      chmod +x "$APP_FILE"
      # No FUSE on a computer that has none: the AppImage then unpacks itself to run, which is what its own runtime does when asked.
      if [ ! -e /dev/fuse ] || ! command -v fusermount >/dev/null 2>&1; then export APPIMAGE_EXTRACT_AND_RUN=1; fi
      ;;
    macos)
      rm -rf "$APP_FILE"
      mkdir -p "$mount_point"
      hdiutil attach -nobrowse -readonly -mountpoint "$mount_point" "$old" >/dev/null || return 1
      cp -R "$mount_point/Grayling.app" /Applications/ || return 1
      hdiutil detach "$mount_point" >/dev/null || hdiutil detach -force "$mount_point" >/dev/null
      ;;
  esac
}

start_app() { # extra environment: NAME=value ...
  env "$@" "$APP" --hidden >>"$W/app.out" 2>&1 &
  disown $! 2>/dev/null || true
}

quit_app() {
  "$APP" --quit >"$W/quit.out" 2>&1 &
  local q=$!
  wait_for 20 count_is app 0 || {
    # (On macOS: where the stuck process is, before it is ended.)
    if [ "$os" = "macos" ]; then for p in $(pids_of app); do sample "$p" 1 2>/dev/null | head -80 | sed 's/^/     sample: /'; done; fi
    say "     the --quit process: $(kill -0 "$q" 2>/dev/null && echo 'still running' || echo ended); it said: $(head -c 300 "$W/quit.out" | tr '\n' ' ')"
    bad "the app did not end after --quit"
    for p in $(pids_of app); do kill -9 "$p" 2>/dev/null; done
  }
  kill "$q" 2>/dev/null
  wait_for 10 count_is updater 0
}

# ---- the data the update must keep, and what must not be left over --------------------------------------------------------------

write_data() {
  mkdir -p "$HOME_DIR/kept"
  printf '{ "welcomed": true, "precision": 0.35, "left_out": ["e2e.marker"] }\n' > "$HOME_DIR/desktop.json"
  printf 'what the person keeps\n' > "$HOME_DIR/kept/marker.txt"
}
data_hash() { (cd "$HOME_DIR" && cat desktop.json kept/marker.txt | sha); }
install_hash() {
  case "$os" in
    linux) sha < "$APP_FILE" ;;
    macos) (cd "$APP_FILE" && find . -type f | LC_ALL=C sort | while read -r f; do shasum -a 256 "$f"; done | shasum -a 256 | cut -d' ' -f1) ;;
  esac
}

# Files made since the start that look like ours (by their own names): temporary folders, leftovers of an installation. (macOS: `com.algoprog.grayling` is the
# running app's own folder, whose time moves each time the app starts: not a leftover.)
LEFT_RE='grayling|tauri|updat|\.old$|\.part$|\.tmp$|backup|appimage'
looks_ours() { while read -r f; do [ -n "$f" ] || continue; case "$f" in *com.apple.*) continue ;; esac; [ "${f##*/}" = com.algoprog.grayling ] && continue; b="${f##*/}"; echo "$b" | grep -qiE "$LEFT_RE" && echo "$f"; done; }
leftovers() {
  {
    find "$TMP_ROOT" -mindepth 1 -maxdepth 2 -newer "$W/t0" 2>/dev/null | grep -v "^$W" | grep -v '\.mount_' | grep -v 'appimage_extracted' | looks_ours
    find "$INSTALL_DIR" -mindepth 1 -maxdepth 1 -newer "$W/t0" 2>/dev/null | grep -v "^$APP_FILE\$" | looks_ours
    if [ "$os" = "linux" ]; then ls "$INSTALL_DIR" 2>/dev/null | grep -v '^Grayling.AppImage$' | sed "s|^|$INSTALL_DIR/|"; fi
    if [ "$os" = "macos" ]; then ls /Applications 2>/dev/null | grep -i grayling | grep -v '^Grayling.app$' | sed 's|^|/Applications/|'; hdiutil info 2>/dev/null | grep -i grayling; mount | grep -i grayling; fi
  } | sort -u
}
no_leftovers() { # description
  local l
  l="$(leftovers)"
  if [ -z "$l" ]; then ok "$1: nothing is left over"; else bad "$1: left over: $(echo "$l" | tr '\n' ' ')"; fi
}

# ---- the server, the holder, the sampler ----------------------------------------------------------------------------------------

mode_file="$W/mode"
serve="$W/serve"
server_pid=""
start_server() {
  [ -n "$server_pid" ] && kill -0 "$server_pid" 2>/dev/null && return 0
  rm -f "$W/server.ready"
  node "$root/tools/e2e/update-server.mjs" --dir "$serve" --mode-file "$mode_file" --port "$PORT" --badsig "$badsig" --log "$W/server.log" --ready "$W/server.ready" &
  server_pid=$!
  wait_for 15 test -f "$W/server.ready"
}
stop_server() {
  [ -n "$server_pid" ] && kill "$server_pid" 2>/dev/null
  [ -n "$server_pid" ] && wait "$server_pid" 2>/dev/null
  server_pid=""
}

holder_pid=""
start_holder() {
  rm -f "$W/holder.log.stop"
  node "$root/tools/e2e/update-holder.mjs" "$HOME_DIR" "$W/holder.log" &
  holder_pid=$!
}
stop_holder() {
  touch "$W/holder.log.stop"
  [ -n "$holder_pid" ] && { wait_for 10 not_alive "$holder_pid" || kill "$holder_pid" 2>/dev/null; wait "$holder_pid" 2>/dev/null; }
  holder_pid=""
}
holder_last() { tail -n 1 "$W/holder.log" 2>/dev/null; }

sampler_pid=""
# Every 0.2 s: the TCP and UDP sockets of the processes named grayling-desktop (listening ones too), each tagged app or updater.
sample_once() {
  case "$os" in
    linux) ss -H -tunapa 2>/dev/null | grep 'grayling-desk' | while read -r line; do
        for pid in $(echo "$line" | grep -o 'pid=[0-9]*' | cut -d= -f2 | sort -u); do
          printf '%s %s\n' "$pid" "$(echo "$line" | awk '{ print $1, $2, $5, $6 }')"
        done
      done ;;
    macos) lsof -nP -iTCP -iUDP -a -c grayling-desktop -F pPn 2>/dev/null | awk '/^p/ { pid = substr($0, 2) } /^P/ { pr = substr($0, 2) } /^n/ { print pid, pr, substr($0, 2) }' ;;
  esac
}
start_sampler() {
  : > "$W/net.log"
  (
    while [ ! -f "$W/sampler.stop" ]; do
      sample_once | while read -r pid rest; do
        k="$(ps -o args= -p "$pid" 2>/dev/null)"
        case "$k" in
          *--updates*) k=updater ;;
          *grayling-desktop*) k=app ;;
          *) k=unknown ;;
        esac
        printf '%s %s %s %s\n' "$(date +%s)" "$k" "$pid" "$rest" >> "$W/net.log"
      done
      sleep 0.2
    done
  ) &
  sampler_pid=$!
}
stop_sampler() {
  touch "$W/sampler.stop"
  [ -n "$sampler_pid" ] && { wait "$sampler_pid" 2>/dev/null; }
  sampler_pid=""
}

# ---- the run --------------------------------------------------------------------------------------------------------------------

cleanup() {
  stop_sampler
  stop_holder
  stop_server
  for p in $(pids_of updater) $(pids_of app); do kill -9 "$p" 2>/dev/null; done
  # What this run started is the host that is in its data folder.
  [ -f "$HOME_DIR/engine.json" ] && { p="$(sed -n 's/.*"pid": *\([0-9]*\).*/\1/p' "$HOME_DIR/engine.json")"; [ -n "$p" ] && kill "$p" 2>/dev/null; }
  case "$os" in macos) hdiutil detach -force "$mount_point" >/dev/null 2>&1 ;; esac
}
trap cleanup EXIT

say "== preparing"
rm -rf "$HOME_DIR" "$serve" "$W/app.out" "$W/net.log" "$W/server.log" "$W/holder.log" "$W/sampler.stop"
mkdir -p "$HOME_DIR" "$serve/files"
name="$(basename "$new")"
cp "$new" "$new.sig" "$serve/files/"
node "$root/tools/release/latest-json.mjs" --version 0.1.1 --dir "$serve/files" --out "$serve/latest.json" --base-url "http://127.0.0.1:$PORT/files" || { say "no latest.json"; exit 1; }
echo ok > "$mode_file"
[ -f "$root/packages/grayling/dist/node/index.js" ] || { say "the Node client is not built (npm run build in packages/grayling)"; exit 1; }
touch "$W/t0"
sleep 1
install_old || { say "could not install the old package"; exit 1; }
write_data
start_server || { say "the server did not start"; exit 1; }
before_install="$(install_hash)"
before_data="$(data_hash)"
start_sampler

say "== the 0.1.0 app, started as a person starts it"
start_app GRAYLING_TEST_UPDATE=none
wait_for 90 test -f "$HOME_DIR/engine.json" || { bad "the app did not start the engine host"; cat "$W/app.out" | head -20; exit 1; }
start_holder
wait_for 30 has_client other || true
check "the app started the engine host, and the other client is connected" test "$(probe clients)" = "desktop,other"
check "the app says 0.1.0" test "$(app_version)" = "0.1.0"
check "the engine host says 0.1.0" test "$(host_version)" = "0.1.0"
quit_app
check "quitting while another client is connected leaves the engine host running" test "$(count_of host)" = 1
check "...and the other client is still connected" test "$(probe clients)" = "other"
host0="$(probe pid)"

# ---- what is refused ------------------------------------------------------------------------------------------------------------

scenario() { # mode, what the log must say, description
  local mode="$1" expect="$2" what="$3"
  say "== $what"
  echo "$mode" > "$mode_file"
  : > "$HOME_DIR/app.log"
  local began; began="$(now)"
  start_app GRAYLING_TEST_UPDATE=install GRAYLING_TEST_UPDATE_STALL=8
  wait_for 60 grep -qE "update-test .*(check failed|install failed|newest)" "$HOME_DIR/app.log"
  local took=$(( $(now) - began ))
  local line; line="$(grep 'update-test' "$HOME_DIR/app.log" | tail -n 1)"
  say "     the app said: ${line#* }  (after $took s)"
  if echo "$line" | grep -q "$expect"; then ok "$what: the app says what the page shows"; else bad "$what: the app said '${line#* }', wanted '$expect'"; fi
  sleep 2
  check "$what: 0.1.0 goes on running (one app)" test "$(count_of app)" = 1
  check "$what: the app says 0.1.0" test "$(app_version)" = "0.1.0"
  check "$what: the engine host is the same one" test "$(probe pid)" = "$host0"
  check "$what: no updater process is left" test "$(count_of updater)" = 0
  check "$what: the installed copy is unchanged" test "$(install_hash)" = "$before_install"
  check "$what: desktop.json and the data are unchanged" test "$(data_hash)" = "$before_data"
  no_leftovers "$what"
  LAST_TOOK=$took
  quit_app
}

scenario badsig "The update could not be installed" "a wrong signature is refused"
scenario truncated "The update could not be installed" "a truncated file is refused"
scenario stall "The update could not be installed" "a download that stands still ends after the limit"
if [ "$LAST_TOOK" -ge 8 ] && [ "$LAST_TOOK" -le 40 ]; then ok "the stalled download ended after the shortened limit (8 s): $LAST_TOOK s from the start"; else bad "the stalled download ended after $LAST_TOOK s, not about 11 s (3 s + 8 s)"; fi
stop_server
scenario none "Grayling could not look for updates" "no server is quiet, and the page's error is plain"
start_server
check "the server answered the refused runs as asked" grep -q "truncated" "$W/server.log"

# ---- the update -----------------------------------------------------------------------------------------------------------------

say "== the update"
echo ok > "$mode_file"
: > "$HOME_DIR/app.log"
: > "$W/net.log"
began="$(now)"
start_app GRAYLING_TEST_UPDATE=install
app_pid0=""; wait_for 30 have_app; app_pid0="$(pids_of app | head -n 1)"
done_in=""
for _ in $(seq 1 240); do
  if [ "$(app_version)" = "0.1.1" ] && [ "$(host_version)" = "0.1.1" ] && echo "$(holder_last)" | grep -q "connected .* 0.1.1"; then done_in=$(( $(now) - began )); break; fi
  sleep 0.5
done
if [ -n "$done_in" ]; then ok "0.1.1 runs (the app, the engine host and the other client) after $done_in s"; else bad "0.1.1 is not running after two minutes: app $(app_version), host $(host_version), holder: $(holder_last)"; fi
sleep 5
say "     the app said: $(grep update-test "$HOME_DIR/app.log" | tr '\n' ';' | cut -c1-300)"
check "the app that runs is not the one that was started" test "$(pids_of app | head -n 1)" != "$app_pid0"
check "exactly one app is running" test "$(count_of app)" = 1
check "exactly one grayling serve is running" test "$(count_of host)" = 1
check "no updater process is left" test "$(count_of updater)" = 0
check "the engine host is a new one" test "$(probe pid)" != "$host0"
check "the other client is connected again by itself" test "$(probe clients)" = "desktop,other"
check "...it was disconnected and connected again (its own log says so)" test "$(grep -c '^.* connected ' "$W/holder.log")" -ge 2
check "desktop.json and the data are kept" test "$(data_hash)" = "$before_data"
check "the installed copy is the new one" test "$(install_hash)" != "$before_install"
case "$os" in
  linux) check "the AppImage says 0.1.1" sh -c "'$APP_FILE' --version | grep -q 'grayling-desktop 0.1.1'" ;;
  macos) check "the app bundle says 0.1.1" sh -c "'$APP' --version | grep -q 'grayling-desktop 0.1.1'" ;;
esac
no_leftovers "the update"
# The app is back (in the tray): its single instance answers a second start, which ends by itself.
"$APP" --settings >/dev/null 2>&1 &
second=$!
if wait_for 20 not_alive "$second"; then wait "$second"; second_exit=$?; else kill "$second" 2>/dev/null; second_exit=timeout; fi
check "a second start is answered by the running app (it ends by itself, exit 0, in time)" test "$second_exit" = 0
sleep 2
check "...and no second app is running" test "$(count_of app)" = 1
check "the log of the new app has no panic" sh -c "! grep -q panic '$HOME_DIR/app.log'"

# ---- the network ----------------------------------------------------------------------------------------------------------------

stop_sampler
main_sockets="$(awk '$2 == "app"' "$W/net.log" | wc -l | tr -d ' ')"
updater_sockets="$(awk '$2 == "updater"' "$W/net.log" | wc -l | tr -d ' ')"
unknown_sockets="$(awk '$2 == "unknown"' "$W/net.log" | wc -l | tr -d ' ')"
say "     sockets seen: app $main_sockets, updater $updater_sockets, not classified $unknown_sockets"
if [ "$main_sockets" = 0 ]; then ok "the process that reads text boxes had no TCP or UDP socket at any time"; else bad "the app had sockets: $(awk '$2 == "app"' "$W/net.log" | sort -u -k3,3 | head -5)"; fi
if [ "$updater_sockets" -gt 0 ]; then ok "the updater's process had sockets (it does the talking): $(awk '$2 == "updater"' "$W/net.log" | awk '{ print $4, $6, $7 }' | sort -u | head -3 | tr '\n' ' ')"; else bad "the sampler never saw the updater's process with a socket"; fi

# ---- quitting ------------------------------------------------------------------------------------------------------------------

say "== quit"
stop_holder
sleep 1
quit_app
check "quitting ends the engine host too when nobody else uses it" wait_for 15 count_is host 0
check "nothing of ours is running" sh -c "! ps -eo args= | grep -F -e '$APP_MARK' -e '$HOST_MARK' | grep -v grep | grep -q ."
check "the engine host's files are gone" sh -c "[ ! -f '$HOME_DIR/engine.json' ]"

# ---- the update by itself ---------------------------------------------------------------------------------------------------------

# Turned off (`check_updates` false): nothing looks, nothing downloads, nothing is asked of the server. Then on, which is how it comes: the app looks a few seconds
# after its start (GRAYLING_TEST_UPDATE_FIRST), downloads what it finds at once, and installs it when nothing has been typed for 15 s
# (GRAYLING_TEST_UPDATE_QUIET; the real time is five minutes). The person who types is the other client, which asks the engine host for a suggestion every second as the
# input method does (the app, here, takes a moved count of the host's answers for typing on every system, as it does on Linux). The app log says what it did.
say "== automatic updates"
QUIET=15
applog_epoch() { grep "$1" "$HOME_DIR/app.log" 2>/dev/null | tail -n 1 | cut -d' ' -f1; }
have_log() { grep -q "$1" "$HOME_DIR/app.log" 2>/dev/null; }
install_old || { say "could not install the old package again"; exit 1; }
before_install="$(install_hash)"
echo ok > "$mode_file"
printf '{ "welcomed": true, "precision": 0.35, "left_out": ["e2e.marker"], "check_updates": false }\n' > "$HOME_DIR/desktop.json"
: > "$HOME_DIR/app.log"
asked_before="$(grep -c 'latest.json' "$W/server.log" 2>/dev/null)"
start_app GRAYLING_TEST_UPDATE_FIRST=3 GRAYLING_TEST_UPDATE_EVERY=10 GRAYLING_TEST_UPDATE_QUIET=$QUIET
wait_for 90 test -f "$HOME_DIR/engine.json" || { bad "the app did not start the engine host"; }
sleep 25
check "turned off: the app did not look (the log says nothing of it)" sh -c "! grep -q 'update-auto' '$HOME_DIR/app.log'"
check "turned off: the server was not asked" test "$(grep -c 'latest.json' "$W/server.log" 2>/dev/null)" = "$asked_before"
check "turned off: nothing was downloaded" test -z "$(ls "$HOME_DIR/update" 2>/dev/null)"
check "turned off: the app started hidden (no window)" have_log "start hidden"
check "turned off: still 0.1.0" test "$(app_version)" = "0.1.0"
quit_app
# On: the one setting that is the person's, as it was.
printf '{ "welcomed": true, "precision": 0.35, "left_out": ["e2e.marker"] }\n' > "$HOME_DIR/desktop.json"
before_data="$(data_hash)"
: > "$HOME_DIR/app.log"
rm -f "$W/holder.log" "$W/holder.log.type"
start_app GRAYLING_TEST_UPDATE_FIRST=3 GRAYLING_TEST_UPDATE_EVERY=10 GRAYLING_TEST_UPDATE_QUIET=$QUIET
wait_for 90 test -f "$HOME_DIR/engine.json" || { bad "the app did not start the engine host"; }
start_holder
wait_for 30 has_client other || true
touch "$W/holder.log.type"
wait_for 90 have_log "update-auto downloaded"
check "on: it looked by itself, found 0.1.1 and downloaded it at once" sh -c "grep -q 'update-auto found 0.1.1' '$HOME_DIR/app.log' && grep -q 'update-auto downloaded' '$HOME_DIR/app.log'"
check "the downloaded package waits in the data folder, and nothing is installed yet" sh -c "[ -n \"\$(ls '$HOME_DIR/update' 2>/dev/null)\" ]"
check "...the installed copy is unchanged" test "$(install_hash)" = "$before_install"
# Typing goes on for longer than the quiet time that has passed since the start: nothing may be installed meanwhile.
sleep $((QUIET + 20))
check "while it is typed (for $((QUIET + 20)) s, longer than the quiet time) nothing is installed" sh -c "! grep -q 'update-auto installing' '$HOME_DIR/app.log'"
check "...the app still says 0.1.0" test "$(app_version)" = "0.1.0"
check "...and the other client was typing (its log says so)" grep -q " typing" "$W/holder.log"
rm -f "$W/holder.log.type"
typing_end="$(now)"
say "     typing ended at $typing_end"
done_in=""
for _ in $(seq 1 240); do
  if [ "$(app_version)" = "0.1.1" ] && [ "$(host_version)" = "0.1.1" ] && echo "$(holder_last)" | grep -q "connected .* 0.1.1"; then done_in=$(( $(now) - typing_end )); break; fi
  sleep 0.5
done
if [ -n "$done_in" ]; then ok "0.1.1 runs by itself, $done_in s after the typing ended"; else bad "0.1.1 is not running two minutes after the typing ended: app $(app_version), host $(host_version), holder: $(holder_last)"; fi
installing_at="$(applog_epoch 'update-auto installing')"
say "     installing began at ${installing_at:-?} (typing ended at $typing_end; quiet time $QUIET s)"
if [ -n "$installing_at" ] && [ "$installing_at" -ge $((typing_end + QUIET - 2)) ]; then ok "it waited for the quiet time after the last typing"; else bad "it installed ${installing_at:-never}, which is less than $QUIET s after the typing ended ($typing_end)"; fi
sleep 5
check "exactly one app is running" test "$(count_of app)" = 1
check "no updater process is left" test "$(count_of updater)" = 0
check "the new copy came back hidden (as at sign-in): its log says so, and no window was opened" sh -c "grep 'start ' '$HOME_DIR/app.log' | tail -n 1 | grep -q 'start hidden'"
check "the new copy knows what happened: Settings has 'Updated to 0.1.1' to show once" sh -c "grep -q '\"version\":\"0.1.1\"' '$HOME_DIR/updated.json'"
check "what was downloaded is gone" test -z "$(ls "$HOME_DIR/update" 2>/dev/null)"
check "the installed copy is the new one" test "$(install_hash)" != "$before_install"
check "desktop.json and the data are kept" test "$(data_hash)" = "$before_data"
no_leftovers "the automatic update"
stop_holder
sleep 1
quit_app
check "quitting ends the engine host too when nobody else uses it" wait_for 15 count_is host 0

say ""
say "update test: $PASS passed, $FAIL failed"
if [ "$FAIL" -gt 0 ]; then
  say "--- app.log"; head -30 "$HOME_DIR/app.log" 2>/dev/null
  say "--- app.out"; head -30 "$W/app.out" 2>/dev/null
  say "--- host.log"; tail -30 "$HOME_DIR/host.log" 2>/dev/null
  say "--- server.log"; tail -20 "$W/server.log" 2>/dev/null
  say "--- holder.log"; cat "$W/holder.log" 2>/dev/null
  exit 1
fi
