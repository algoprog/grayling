#!/bin/bash
# The end-to-end test of the PACKED desktop app on GitHub's macOS computers (.github/workflows/e2e-app-macos.yml): the real Grayling.app (Tauri, the real pages,
# the engine host with GRAYLING_FAKE=1), unsigned (ad hoc), granted Accessibility in the TCC database by its bundle identifier com.algoprog.grayling, started
# the way a person starts it, and driven through TextEdit, Safari and Terminal. It repeats the main checks of tools/e2e/macos.sh against the app itself:
# grey text, Tab, a typo, Esc, a password field, nothing in Terminal, pause from the settings (desktop.json), quit; and says what the app costs
# (memory at rest, CPU while typing and idle) and takes pictures of the tray menu, the welcome window and the settings window (real WebKit).
#
#   GRAYLING_APP=<path of Grayling.app> tools/e2e/macos-app.sh
#
# The app writes what its macOS system does (the same technical facts as the harness's: focus, read, shown, hotkey, armed, insert…; never a text) as JSON lines to
# the file GRAYLING_E2E_REPORT names (apps/desktop/src-tauri/src/engine.rs); the script reads them to see what the app did.
set -u
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${E2E_OUT:-$ROOT/e2e-app-out}"
APP="${GRAYLING_APP:-$ROOT/apps/desktop/src-tauri/target/aarch64-apple-darwin/release/bundle/macos/Grayling.app}"
BUNDLE_ID="com.algoprog.grayling"
mkdir -p "$OUT/pics" "$OUT/pages"
LOG="$OUT/app-report.log"
ERR="$OUT/app.err"
: >"$LOG"
: >"$ERR"
FAILED=0
CHECKS=0
HPID=""
source "$ROOT/tools/e2e/macos-lib.sh"
DESK="$APP/Contents/MacOS/grayling-desktop"
HOST="$APP/Contents/MacOS/grayling"
APPPID=""

say "== the app"
{
  sw_vers
  echo "arch: $(uname -m)"
  echo "app: $APP"
  plutil -p "$APP/Contents/Info.plist" | grep -E "CFBundleIdentifier|LSUIElement|CFBundleShortVersionString|LSMinimumSystemVersion"
  codesign -dv "$APP" 2>&1 | head -n 6
  ls -la "$APP/Contents/MacOS"
} | tee "$OUT/system.txt"
command -v jq >/dev/null 2>&1 || { brew install jq >/dev/null 2>&1 || { say "failed: jq is needed"; exit 1; }; }
VER="$("$DESK" --version 2>&1)"
say "$VER"
case "$VER" in *"pages: real"*) ok "the app carries the real pages" ;; *) fail "the app carries the stand-in page: $VER" ;; esac
[ -x "$HOST" ] && ok "the app carries the engine host" || fail "no engine host in the app"

# ---------------------------------------------------------------------------------------------------------------------------------
say "== permissions (TCC): $BUNDLE_ID"
setup_tcc "$DESK" "$HOST"
# The code requirement of the (ad hoc) signature: `designated => cdhash H"…"`; the row names the program by its bundle identifier.
REQ="$(codesign -d -r- "$APP" 2>&1 | sed -n 's/^designated => //p' | head -n 1)"
say "designated requirement: $REQ"
CSREQ=""
if [ -n "$REQ" ] && csreq -r="=$REQ" -b "$OUT/req.bin" 2>"$OUT/csreq.err"; then CSREQ="$(xxd -p "$OUT/req.bin" | tr -d '\n')"; else say "no csreq blob ($(head -c 200 "$OUT/csreq.err" 2>/dev/null)): the row has none"; fi
for db in "$TCC_SYS" "$TCC_USER"; do
  f="$OUT/grant-app-$([ "$db" = "$TCC_SYS" ] && echo system || echo user).sql"
  : >"$f"
  for svc in kTCCServiceAccessibility kTCCServicePostEvent; do grant_bundle "$f" "$svc" "$BUNDLE_ID" "$CSREQ"; done
  sudo sqlite3 "$db" <"$f" 2>&1 | head -n 5 | sed 's/^/        sqlite: /'
done
sudo killall tccd 2>/dev/null
sleep 1
dump_tcc >"$OUT/tcc-app.txt" 2>&1
grep -h "$BUNDLE_ID" "$OUT/tcc-app.txt" | head -n 6
prepare_defaults

start_dismisser
cleanup() {
  [ -n "${DISMISSER:-}" ] && { pkill -P "$DISMISSER" 2>/dev/null; kill "$DISMISSER" 2>/dev/null; }
  [ -n "${SERVER:-}" ] && kill "$SERVER" 2>/dev/null
  "$DESK" --quit >/dev/null 2>&1
  pkill -f "$APP/Contents/MacOS" 2>/dev/null
  osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
  osa -e 'tell application "Safari" to quit' >/dev/null 2>&1
  osa -e 'tell application "Terminal" to quit' >/dev/null 2>&1
  true
}
trap cleanup EXIT

app_pid() { pgrep -f "$DESK" | head -n 1; }
host_pid() { pgrep -f "$HOST( |$)" | head -n 1; }
windows_of_app() { # the number of windows of the app that are on the screen (the app keeps its windows hidden, not closed): CGWindowList through JXA
  osa -l JavaScript -e "ObjC.import('CoreGraphics'); var l = ObjC.deepUnwrap(ObjC.castRefToObject(\$.CGWindowListCopyWindowInfo(\$.kCGWindowListOptionOnScreenOnly, 0))); l.filter(function(w){return w.kCGWindowOwnerPID == $1 && w.kCGWindowLayer == 0 && w.kCGWindowBounds.Width > 100;}).length" 2>/dev/null | tr -dc '0-9'
}

windows_info() { # name, size and place of the windows of the app that are on the screen
  osa -l JavaScript -e "ObjC.import('CoreGraphics'); var l = ObjC.deepUnwrap(ObjC.castRefToObject(\$.CGWindowListCopyWindowInfo(\$.kCGWindowListOptionOnScreenOnly, 0))); JSON.stringify(l.filter(function(w){return w.kCGWindowOwnerPID == $1;}).map(function(w){return {name:w.kCGWindowName, layer:w.kCGWindowLayer, b:w.kCGWindowBounds};}))" 2>/dev/null
}

# The app's type in the launch services: "Foreground" for a Dock app, "UIElement" for a menu bar app (an LSUIElement app, or one whose activation
# policy is Accessory). The app changes it when a window opens or its last window is destroyed, so it is polled.
app_type() { lsappinfo info -only ApplicationType "$1" 2>/dev/null | sed -n 's/.*"ApplicationType"="\([A-Za-z]*\)".*/\1/p'; }
wait_type() { # PID WANTED SECONDS: true as soon as the type is WANTED (polled every 0.25 s)
  local end=$(( $(date +%s) + $3 ))
  while :; do
    [ "$(app_type "$1")" = "$2" ] && return 0
    [ "$(date +%s)" -gt "$end" ] && return 1
    sleep 0.25
  done
}

# start_app HOME [ARGS]: the way a person starts it (open), with the environment of the test.
start_app() {
  local home="$1"
  shift
  mkdir -p "$home"
  with_timeout 30 open -n -a "$APP" --env GRAYLING_SWITCH_IDLE_SECS=40 --env GRAYLING_FAKE=1 --env GRAYLING_HOME="$home" --env GRAYLING_E2E_REPORT="$LOG" --args "$@"
  APPPID=""
  for _ in $(seq 1 60); do
    APPPID="$(app_pid)"
    [ -n "$APPPID" ] && break
    sleep 0.5
  done
  say "the app runs as pid ${APPPID:-none}"
}

# quit_app: `--quit` (a second start that tells the first), then it must be gone.
quit_app() {
  GRAYLING_HOME="${1:-$OUT/home}" "$DESK" --quit >/dev/null 2>&1
  for _ in $(seq 1 40); do [ -n "$(app_pid)" ] || break; sleep 0.25; done
}

# ---------------------------------------------------------------------------------------------------------------------------------
say "== first start: the welcome window (no desktop.json: welcomed is false)"
HOMEA="$OUT/home-welcome"
rm -rf "$HOMEA"
# macOS's own grey words are at their default (on: the key is not set) for this part: the welcome's Allow page offers to turn them off.
command -v cliclick >/dev/null 2>&1 || with_timeout 120 brew install cliclick >"$OUT/cliclick.log" 2>&1
defaults delete -g NSAutomaticInlinePredictionEnabled >/dev/null 2>&1
M=$(mark)
start_app "$HOMEA"
W=0
for _ in $(seq 1 60); do
  W="$(windows_of_app "$APPPID" 2>/dev/null | tr -dc '0-9')"
  [ "${W:-0}" -ge 1 ] 2>/dev/null && break
  sleep 0.5
done
if [ "${W:-0}" -ge 1 ] 2>/dev/null; then ok "the welcome window shows on the first start ($W window)"; else fail "no window on the first start" "windows: $W"; fi
sleep 9
pic app-welcome
WTEXT="$(osa -e "tell application \"System Events\" to tell (first process whose unix id is $APPPID)" -e 'set t to ""' -e 'repeat with e in (entire contents of window 1)' -e 'try' -e 'if role of e is "AXStaticText" then set t to t & (value of e) & " | "' -e 'end try' -e 'end repeat' -e 'return t' -e 'end tell' | head -c 400)"
say "welcome window text: $WTEXT"
if [ -n "$WTEXT" ] && ! echo "$WTEXT" | grep -q "execution error"; then ok "the welcome page has text in its DOM (AXStaticText)"; else say "note: System Events lists no static text in the welcome window (WebKit's content is not in its AX tree here); the picture shows the page"; fi
say "windows on the screen: $(windows_info "$APPPID")"
say "lsappinfo with the welcome window open: $(lsappinfo info -only ApplicationType "$APPPID" 2>&1 | head -n 2 | tr '\n' ' ')"
if wait_type "$APPPID" Foreground 10; then ok "the welcome window is open: the app is a Dock app (Foreground)"; else fail "the welcome window is open, and the app is '$(app_type "$APPPID")' (wanted Foreground)"; fi
# In front (the app's own window is not the active one: it was started by `open` behind the test): another picture, to tell a page that has not drawn
# yet from one that draws only when it is active.
osa -l JavaScript -e "ObjC.import('AppKit'); \$.NSRunningApplication.runningApplicationWithProcessIdentifier($APPPID).activateWithOptions(2)" >/dev/null 2>&1
sleep 3
say "frontmost now: $(osa -e 'tell application "System Events" to get name of first process whose frontmost is true')"
pic app-welcome-front
# The Allow page (the second step: Next): with the permission given and macOS's predictions on, it shows the card; "Turn macOS's off" writes the preference.
if command -v cliclick >/dev/null 2>&1; then
  cliclick "m:820,612" "c:820,612" >/dev/null 2>&1   # step 2: your words stay yours
  sleep 2
  cliclick "c:820,612" >/dev/null 2>&1   # step 3: Allow
  sleep 3
  pic app-welcome-allow
  say "NSAutomaticInlinePredictionEnabled before: $(defaults read -g NSAutomaticInlinePredictionEnabled 2>&1)"
  press 48
  sleep 1
  pic app-welcome-allow-focus
  press 49
  sleep 3
  pic app-welcome-allow-off
  PV="$(defaults read -g NSAutomaticInlinePredictionEnabled 2>&1)"
  if [ "$PV" = "0" ]; then ok "'Turn macOS's off' on the welcome's Allow page made NSAutomaticInlinePredictionEnabled $PV"; else fail "after the Allow page's button the preference reads '$PV'" "see app-welcome-allow*.png"; fi
else
  say "note: no cliclick: the Allow page was not driven"
fi
defaults write -g NSAutomaticInlinePredictionEnabled -bool false
# The same pages in Safari (this system's WebKit, an active window, the mock backend of the pages): does the first step draw there?
if [ -d "$ROOT/apps/desktop/ui/dist" ]; then
  python3 -m http.server 8766 --bind 127.0.0.1 --directory "$ROOT/apps/desktop/ui/dist" >"$OUT/http-ui.log" 2>&1 &
  UISRV=$!
  sleep 1
  with_timeout 30 open -a Safari "http://127.0.0.1:8766/index.html?window=welcome&mock=ready"
  sleep 8
  pic welcome-in-safari
  osa -e 'tell application "Safari" to quit' >/dev/null 2>&1
  kill "$UISRV" 2>/dev/null
fi
quit_app "$HOMEA"
[ -z "$(app_pid)" ] && ok "the app ended on --quit (welcome)" || fail "the app is still running after --quit"
pkill -f "$HOST" 2>/dev/null

# ---------------------------------------------------------------------------------------------------------------------------------
say "== start: welcomed (desktop.json), the way a person starts it, and then hidden (as at sign-in)"
HOMEB="$OUT/home-run"
rm -rf "$HOMEB"
mkdir -p "$HOMEB"
echo '{"welcomed": true}' >"$HOMEB/desktop.json"
M=$(mark)
defaults delete -g NSAutomaticInlinePredictionEnabled >/dev/null 2>&1   # on, as macOS has it: the General row shows its switch on
start_app "$HOMEB"
sleep 8
W="$(windows_of_app "$APPPID")"
if [ "${W:-0}" -ge 1 ] 2>/dev/null; then ok "a start by the person opens Settings (welcomed is true: no welcome window)"; else fail "no Settings window on a start by the person"; fi
if wait_type "$APPPID" Foreground 10; then ok "the settings window is open: the app is a Dock app (Foreground)"; else fail "the settings window is open, and the app is '$(app_type "$APPPID")' (wanted Foreground)"; fi
pic app-settings-start
defaults write -g NSAutomaticInlinePredictionEnabled -bool false
quit_app "$HOMEB"
pkill -f "$HOST" 2>/dev/null
sleep 1
M=$(mark)
start_app "$HOMEB" --hidden
if wait_for "$M" '.kind=="start" and .trusted==true' 30; then ok "the app's macOS system started, with the Accessibility permission"; else fail "the app's system did not start trusted" "$(since "$M" | jq -c 'select(.kind=="start")' | tail -n 1)"; fi
sleep 3
W="$(windows_of_app "$APPPID")"
if [ "${W:-0}" = "0" ]; then ok "no window with --hidden (a tray app)"; else fail "$W windows with welcomed true" "$(windows_info "$APPPID")"; fi
if wait_type "$APPPID" UIElement 10; then ok "started hidden (as at sign-in) the app is a menu bar app: no Dock icon (UIElement)"; else fail "started hidden, the app is '$(app_type "$APPPID")' (wanted UIElement)"; fi
for _ in $(seq 1 60); do [ -n "$(host_pid)" ] && break; sleep 0.5; done
HP="$(host_pid)"
if [ -n "$HP" ]; then ok "the app started the engine host (pid $HP)"; else fail "no engine host"; fi
for _ in $(seq 1 40); do GRAYLING_HOME="$HOMEB" "$HOST" status 2>&1 | grep -q desktop && break; sleep 0.5; done
if GRAYLING_HOME="$HOMEB" "$HOST" status 2>&1 | grep -q desktop; then ok "the host lists the client desktop"; else fail "the host does not list the client desktop" "$(GRAYLING_HOME="$HOMEB" "$HOST" status 2>&1 | head -n 8)"; fi
say "host answers: $(GRAYLING_HOME="$HOMEB" "$HOST" suggest "Please let me know if you have any ques" --json 2>&1 | head -c 200)"

# ---------------------------------------------------------------------------------------------------------------------------------
say "== memory at rest (20 s after the start, no window)"
sleep 20
mem_of() { ps -o rss= -p "$1" 2>/dev/null | awk '{printf "%.1f", $1/1024}'; }
tree_mem() { # all processes below a pid, in MB
  ps -axo pid=,ppid=,rss=,comm= | awk -v root="$1" '{p[$1]=$2; r[$1]=$3; c[$1]=$4} END{for(i in p){x=i; while(x in p){ if(x==root){s+=r[i]; break} x=p[x]; if(x==0||x==1)break}} printf "%.1f", s/1024}'
}
APPPID="$(app_pid)"
HP="$(host_pid)"
MEM_APP="$(mem_of "$APPPID")"
MEM_HOST="$(mem_of "${HP:-0}")"
MEM_TREE="$(tree_mem "$APPPID")"
FOOT="$(footprint "$APPPID" 2>/dev/null | grep -i "Footprint" | head -n 1 | sed 's/^ *//')"
say "memory at rest: app process ${MEM_APP} MB RSS, engine host ${MEM_HOST} MB RSS, the app's whole tree ${MEM_TREE} MB RSS; $FOOT"
printf '{"memory_mb":{"app":%s,"host":%s,"tree":%s}}\n' "${MEM_APP:-0}" "${MEM_HOST:-0}" "${MEM_TREE:-0}" >"$OUT/memory.json"

# CPU while idle for 60 s (top: the first sample is the average since the start and is left out).
cpu_mean() { # PID LOGFILE: the mean of the samples after the first (that one is the average since the start); and the largest
  awk -v pid="$1" '$1==pid {n++; if(n>1){s+=$2; c++; if($2>m)m=$2}} END{if(c) printf "%.2f", s/c; else printf "null"}' "$2"
}
cpu_max() {
  awk -v pid="$1" '$1==pid {n++; if(n>1 && $2>m)m=$2} END{printf "%.1f", m}' "$2"
}
say "== CPU, idle for 60 s"
top -l 61 -s 1 -pid "$APPPID" -pid "${HP:-1}" -stats pid,cpu >"$OUT/top-idle.txt" 2>&1
CPU_IDLE_APP="$(cpu_mean "$APPPID" "$OUT/top-idle.txt")"
CPU_IDLE_HOST="$(cpu_mean "${HP:-1}" "$OUT/top-idle.txt")"
say "idle CPU % over 60 s: app mean $CPU_IDLE_APP (max $(cpu_max "$APPPID" "$OUT/top-idle.txt")), host mean $CPU_IDLE_HOST (max $(cpu_max "${HP:-1}" "$OUT/top-idle.txt"))"

# ---------------------------------------------------------------------------------------------------------------------------------
say "== TextEdit"
osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
sleep 1
M0=$(mark)
with_timeout 30 open -a TextEdit
sleep 3
dismiss_dialogs
osa -e 'tell application "TextEdit"' -e 'activate' -e 'if (count of documents) = 0 then make new document' -e 'set text of front document to ""' -e 'end tell' >/dev/null
sleep 1
osa -e 'tell application "TextEdit" to activate' >/dev/null
if wait_for "$M0" '.kind=="focus" and .role=="AXTextArea"' 10; then ok "the app saw TextEdit's text area (AXTextArea)"; else fail "the app did not see TextEdit's text area"; fi
doc() { osa -e 'tell application "TextEdit" to get text of front document'; }

M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="shown" and .grey==true and .mid==false' 10; then
  ok "the app shows grey text after typing"
  sleep 0.7
  pic app-textedit-grey
  zoom app-textedit-grey
  baseline app-textedit-grey
  if wait_for "$M" '.kind=="armed" and (.keys|test("tab"))' 3; then ok "the app holds Tab while grey text shows"; else fail "Tab is not held" "$(jq -c 'select(.kind=="armed")' "$LOG" | tail -n 2 | tr '\n' ' ')"; fi
else
  fail "the app shows no grey text" "the doc reads: $(doc)"
  pic app-textedit-nothing
fi
M=$(mark)
press 48
sleep 1.5
GOT="$(doc)"
if [ "$GOT" = "Please let me know if you have any question " ]; then ok "Tab took the word in the app's suggestion, with a space after it (…any question )"; else fail "after Tab the document reads: '$GOT'" "wanted: 'Please let me know if you have any question '"; fi
if wait_for "$M" '.kind=="hotkey" and .key=="tab"' 1; then ok "the app's Tab hotkey fired"; else fail "the app's Tab hotkey did not fire"; fi

M=$(mark)
type_slow "I definately "
if wait_for "$M" '.kind=="shown" and .chip==true' 10; then
  ok "the app shows the chip for a word typed wrong"
  sleep 0.7
  pic app-textedit-chip
  zoom app-textedit-chip
else
  fail "no chip in the app for 'definately'" "the doc reads: $(doc)"
fi
press 48
sleep 1.5
GOT="$(doc)"
if [ "$GOT" = "Please let me know if you have any question I definitely " ]; then ok "Tab put 'definitely' in place of 'definately'"; else fail "after Tab on the chip the document reads: '$GOT'"; fi

M=$(mark)
type_slow "teh "
if wait_for "$M" '.kind=="shown" and .chip==true' 10; then
  press 53
  sleep 1
  GOT="$(doc)"
  if [ "$GOT" = "Please let me know if you have any question I definitely teh " ]; then ok "Esc kept 'teh' as typed"; else fail "after Esc the document reads: '$GOT'"; fi
  if wait_for "$M" '.kind=="hidden"' 3; then ok "the chip went away with Esc"; else fail "the chip stayed after Esc"; fi
else
  fail "no chip for 'teh '"
fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== whole sentences (a preview: off when installed, then switched on in desktop.json)"
# The host's fake brain corrects a sentence (GRAYLING_FAKE=1): the words it knows are fixed, a lone i is made I, the first letter a capital; Improve
# also rewrites a few phrases (very good becomes great). The loop asks for the sentence once it ends with a mark and a space.
# (A lone i, a grammar slip, and three words typed wrong: one chip, one Tab. The words the engine changed are marked once, and the words typed wrong
# that it left join them: the marks are 4.)
SENT="i will definately recieve teh message."
FIXED="I will definitely receive the message."
reset_doc() { osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null; osa -e 'tell application "TextEdit" to activate' >/dev/null; sleep 1.5; }
reset_doc
M=$(mark)
# (A sentence with a grammar slip and no typo: with two typos or more it is one set of them, as the tests after this one say.)
type_slow "So then i went home. "
sleep 3
N=$(count_since "$M" '.kind=="shown" and .sentence==true')
if [ "$N" = "0" ]; then ok "whole sentences are off when installed: no chip for a finished sentence"; else fail "$N sentence chips with the setting off"; fi
echo '{"welcomed": true, "fix_sentences": true}' >"$HOMEB/desktop.json"
sleep 3
reset_doc
M=$(mark)
type_slow "$SENT "
if wait_for "$M" '.kind=="shown" and .sentence==true and .marks==4' 12; then
  ok "the app shows the corrected sentence on a chip, with 4 changed words marked (the grammar slip and the three typos)"
  sleep 0.7
  pic app-textedit-sentence
  zoom app-textedit-sentence
  if wait_for "$M" '.kind=="armed" and (.keys|test("tab"))' 3; then ok "the app holds Tab while a corrected sentence shows"; else fail "Tab is not held for the sentence"; fi
else
  fail "no chip for the finished sentence" "the doc reads: $(doc); $(since "$M" | jq -c 'select(.kind=="shown")' | tail -n 3 | tr '\n' ' ')"
  pic app-textedit-sentence-nothing
fi
GOT="$(doc)"
if [ "$GOT" = "$SENT " ]; then ok "the text is untouched until Tab"; else fail "the document reads '$GOT' before Tab"; fi
press 48
sleep 1.5
GOT="$(doc)"
if [ "$GOT" = "$FIXED " ]; then ok "one Tab fixed the grammar slip and the three typos, and kept the space after the sentence"; else fail "after Tab on the sentence the document reads: '$GOT'" "wanted: '$FIXED '"; fi

# Esc dismisses it, the sentence stays as typed, and Tab is TextEdit's again.
reset_doc
M=$(mark)
type_slow "So then i went home. "
if wait_for "$M" '.kind=="shown" and .sentence==true and .marks==1' 12; then
  M=$(mark)
  press 53
  if wait_for "$M" '.kind=="hidden" or (.kind=="shown" and .sentence==false)' 4; then ok "Esc took the sentence's chip away"; else fail "the sentence's chip stayed after Esc"; fi
  sleep 0.7
  GOT="$(doc)"
  if [ "$GOT" = "So then i went home. " ]; then ok "Esc left the sentence as typed"; else fail "after Esc the document reads: '$GOT'"; fi
  press 48
  sleep 1
  GOT="$(doc)"
  if [ "$GOT" = "$(printf 'So then i went home. \t')" ]; then ok "Tab went to TextEdit again after Esc (a tab character)"; else fail "Tab after Esc: the document reads '$(printf '%s' "$GOT" | od -c | head -n 2 | tr '\n' ' ')'"; fi
else
  fail "no chip for 'So then i went home. '" "the doc reads: $(doc)"
fi

# Several typos alone take one Tab as well: with whole sentences off, a finished sentence with two words typed wrong is one chip with both fixes,
# one Tab puts both right, and Esc dismisses both (no chip of a single word comes back).
echo '{"welcomed": true, "fix_sentences": false}' >"$HOMEB/desktop.json"
sleep 3
reset_doc
M=$(mark)
type_slow "I definately recieve the message. "
if wait_for "$M" '.kind=="shown" and .sentence==true and .marks==2' 12; then
  ok "with whole sentences off, two typos in a finished sentence are one chip (both marked)"
  press 48
  sleep 1.5
  GOT="$(doc)"
  if [ "$GOT" = "I definitely receive the message. " ]; then ok "one Tab put both typos right"; else fail "after Tab the document reads: '$GOT'"; fi
else
  fail "no chip for two typos in a sentence, with whole sentences off" "the doc reads: $(doc); $(since "$M" | jq -c 'select(.kind=="shown")' | tail -n 3 | tr '\n' ' ')"
fi
reset_doc
M=$(mark)
type_slow "I definately recieve the message. "
if wait_for "$M" '.kind=="shown" and .sentence==true and .marks==2' 12; then
  M=$(mark)
  press 53
  sleep 1.5
  N=$(count_since "$M" '.kind=="shown" and (.sentence==true or .marks>0)')
  if [ "$N" = "0" ]; then ok "Esc dismissed both typos: no chip or mark comes back"; else fail "$N chips or marks came back after Esc"; fi
  GOT="$(doc)"
  if [ "$GOT" = "I definately recieve the message. " ]; then ok "Esc left the text as typed"; else fail "after Esc the document reads: '$GOT'"; fi
else
  fail "no chip for two typos in a sentence, before Esc" "the doc reads: $(doc)"
fi
echo '{"welcomed": true, "fix_sentences": true}' >"$HOMEB/desktop.json"
sleep 3

# Improve, on its shortcut (Control Shift Command G): the rewrite of the sentence just written; Tab puts it in.
reset_doc
M=$(mark)
type_slow "That was a very good day. "
sleep 2
M=$(mark)
osa -e 'tell application "System Events" to key code 5 using {control down, shift down, command down}' >/dev/null
if wait_for "$M" '.kind=="hotkey" and .key=="improve"' 4; then ok "the shortcut of Improve fired"; else fail "the shortcut of Improve did not fire" "$(since "$M" | jq -c 'select(.kind=="improve_armed" or .kind=="hotkey_refused")' | tail -n 2 | tr '\n' ' ')"; fi
if wait_for "$M" '.kind=="shown" and .sentence==true' 10; then
  ok "Improve shows the rewrite on a chip"
  press 48
  sleep 1.5
  GOT="$(doc)"
  if [ "$GOT" = "That was a great day. " ]; then ok "Tab put the rewrite in"; else fail "after Tab on Improve the document reads: '$GOT'"; fi
else
  fail "no chip after the shortcut of Improve" "the doc reads: $(doc)"
fi
echo '{"welcomed": true}' >"$HOMEB/desktop.json"
sleep 3
reset_doc

# -- Tab with nothing showing goes to the program
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 2
LASTARM="$(jq -c 'select(.kind=="armed")' "$LOG" | tail -n 1)"
if echo "$LASTARM" | jq -e '.count==0' >/dev/null 2>&1; then ok "no hotkey is held while nothing shows"; else fail "hotkeys are still held with nothing showing" "$LASTARM"; fi
press 48
sleep 1
GOT="$(doc)"
if [ "$GOT" = "$(printf '\t')" ]; then ok "Tab with nothing showing went to TextEdit (a tab character)"; else fail "Tab with nothing showing: the document reads '$(printf '%s' "$GOT" | od -c | head -n 2 | tr '\n' ' ')'"; fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== CPU while typing (about 12 s of keystrokes)"
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1
top -l 14 -s 1 -pid "$APPPID" -pid "${HP:-1}" -stats pid,cpu >"$OUT/top-typing.txt" 2>&1 &
TOPPID=$!
osa -e 'tell application "System Events"' -e 'repeat 3 times' -e 'keystroke "hello there my friend how are you today "' -e 'delay 0.3' -e 'end repeat' -e 'end tell' >/dev/null
wait "$TOPPID" 2>/dev/null
CPU_TYPE_APP="$(cpu_mean "$APPPID" "$OUT/top-typing.txt")"
CPU_TYPE_HOST="$(cpu_mean "${HP:-1}" "$OUT/top-typing.txt")"
say "typing CPU %: app mean $CPU_TYPE_APP (max $(cpu_max "$APPPID" "$OUT/top-typing.txt")), host mean $CPU_TYPE_HOST (max $(cpu_max "${HP:-1}" "$OUT/top-typing.txt"))"
printf '{"memory_mb":{"app":%s,"host":%s,"tree":%s},"cpu_idle_60s":{"app":%s,"host":%s},"cpu_typing":{"app":%s,"host":%s}}\n' "${MEM_APP:-0}" "${MEM_HOST:-0}" "${MEM_TREE:-0}" "$CPU_IDLE_APP" "$CPU_IDLE_HOST" "$CPU_TYPE_APP" "$CPU_TYPE_HOST" >"$OUT/cost.json"
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Terminal: nothing"
M=$(mark)
osa -e 'tell application "Terminal"' -e 'activate' -e 'do script ""' -e 'end tell' >/dev/null
sleep 3
dismiss_dialogs
# Terminal must be the program in front (on macOS 26 something took the front once): asked again until it is.
for _ in 1 2 3 4 5; do
  [ "$(osa -e 'tell application "System Events" to get name of first process whose frontmost is true')" = "Terminal" ] && break
  osa -e 'tell application "Terminal" to activate' >/dev/null
  sleep 2
done
say "in front: $(osa -e 'tell application "System Events" to get name of first process whose frontmost is true')"
M=$(mark)
type_text "Please let me know if you have any ques"
sleep 4
N=$(count_since "$M" '.kind=="shown"')
if [ "$N" = "0" ]; then ok "nothing shows in Terminal"; else fail "$N things showed in Terminal"; fi
say "Terminal focus: $(since "$M" | jq -c 'select(.kind=="focus") | [.role,.subrole,.text_box]' | tail -n 2 | tr '\n' ' ')"
pic app-terminal
osa -e 'tell application "Terminal" to quit' >/dev/null 2>&1

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Safari: a password field, grayling-box"
make_pages
serve_pages
safari_open() { # page
  osa -e 'on run argv' -e 'tell application "Safari"' -e 'activate' -e 'if (count of windows) = 0 then make new document' -e 'set URL of front document to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
  sleep 3
}
with_timeout 30 open -a Safari
sleep 4
dismiss_dialogs
safari_open password
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
sleep 4
N=$(count_since "$M" '.kind=="shown"')
if [ "$N" = "0" ]; then ok "nothing shows in a password field"; else fail "$N things showed in a password field"; fi
if [ "$(count_since "$M" '(.kind=="focus" and .text_box=="secure") or (.kind=="read" and .path=="secure")')" != "0" ]; then ok "the app saw the password field as secure"; else fail "the password field was not secure to the app"; fi
# Whole sentences on, and a finished sentence typed in the password field: nothing shows, nothing is asked.
echo '{"welcomed": true, "fix_sentences": true}' >"$HOMEB/desktop.json"
sleep 3
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_slow "I will definately recieve teh message. "
sleep 4
N=$(count_since "$M" '.kind=="shown"')
if [ "$N" = "0" ]; then ok "nothing shows in a password field for a finished sentence, with whole sentences on"; else fail "$N things showed in a password field with whole sentences on"; fi
echo '{"welcomed": true}' >"$HOMEB/desktop.json"
sleep 3
safari_open graybox
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
sleep 4
N=$(count_since "$M" '.kind=="shown"')
if [ "$N" = "0" ]; then ok "nothing shows in a grayling-box textarea"; else fail "$N things showed in a grayling-box textarea"; fi
safari_open textarea
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="shown" and .grey==true' 10; then ok "the app shows grey text in a Safari textarea"; sleep 0.5; pic app-safari-grey; else fail "no grey text in a Safari textarea"; fi
osa -e 'tell application "Safari" to quit' >/dev/null 2>&1

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Chrome's accessibility switch: after 2 s as the active program, off when paused, when it is left for a while, and when the app ends"
CHROME="/Applications/Google Chrome.app"
if [ -d "$CHROME" ]; then
  mkdir -p "$OUT/chrome-profile"
  M=$(mark)
  # Started in the background (`open -g`): it must not be the active program until the test says so. Chrome's first start takes 20 to 45 s on these
  # computers, and the checks wait for its window: a visit made while Chrome is still coming up is not one of 0.7 s (on macOS 26 Chrome takes the front
  # by itself when its window comes up, and stays there until something else is activated).
  T0=$(date +%s)
  with_timeout 120 open -g -n -a "Google Chrome" --args --user-data-dir="$OUT/chrome-profile" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "$URL/textarea.html"
  CPID=""
  CWINDOWS=0
  for _ in $(seq 1 60); do
    CPID="$(pgrep -f "user-data-dir=$OUT/chrome-profile" | head -n 1)"
    if [ -n "$CPID" ]; then CWINDOWS="$(osa -e "tell application \"System Events\" to count windows of (first process whose unix id is $CPID)")"; fi
    [ "$CWINDOWS" -ge 1 ] 2>/dev/null && break
    sleep 2
  done
  if [ "$CWINDOWS" -ge 1 ] 2>/dev/null; then say "Chrome's window came up $(($(date +%s) - T0)) s after it was started"; else fail "Chrome's window did not come up" "pid '$CPID', windows: $CWINDOWS"; fi
  sleep 6
  eui() { osa -e "tell application \"System Events\" to get value of attribute \"AXEnhancedUserInterface\" of (first process whose unix id is $CPID)"; }
  # Chrome may have taken the front by itself when its window came up (it does on macOS 26), and been switched on: then the test waits until it has been
  # left long enough for the switch to go off again (GRAYLING_SWITCH_IDLE_SECS), and only then tries a visit that is too short for it.
  osa -e 'tell application "TextEdit" to activate' >/dev/null
  for _ in $(seq 1 30); do [ "$(eui)" != "true" ] && break; sleep 3; done
  if [ "$(eui)" != "true" ]; then
    M=$(mark)
    # In one script: starting a second `osascript` takes long enough on a slow computer to make the visit one of more than 2 s.
    osa -e 'tell application "Google Chrome" to activate' -e 'delay 0.7' -e 'tell application "TextEdit" to activate' >/dev/null
    sleep 5
    if [ "$(count_since "$M" '.kind=="switch" and .on==true')" = "0" ] && [ "$(eui)" != "true" ]; then ok "a visit to Chrome of less than 2 s puts no switch on (it reads $(eui))"; else fail "the switch was put on by a visit of 0.7 s: $(eui)"; fi
  else
    say "note: Chrome stayed switched on while it was not in front"
  fi
  M=$(mark)
  osa -e 'tell application "Google Chrome" to activate' >/dev/null
  if wait_for "$M" '.kind=="switch" and .on==true' 10; then ok "after Chrome has been the active program for 2 s the switch is on ($(since "$M" | jq -c 'select(.kind=="switch" and .on==true)' | head -n 1))"; else fail "no switch after Chrome was active for 10 s" "$(since "$M" | jq -c 'select(.kind=="enable" or .kind=="switch" or .kind=="activate")' | tail -n 3 | tr '\n' ' ')"; fi
  sleep 2
  [ "$(eui)" = "true" ] && ok "the attribute reads true" || say "note: the attribute reads $(eui)"
  # Paused: off again.
  M=$(mark)
  UNTIL=$(python3 -c 'import time; print(int(time.time()*1000) + 600000)')
  echo "{\"welcomed\": true, \"paused_until\": $UNTIL}" >"$HOMEB/desktop.json"
  if wait_for "$M" '.kind=="switch" and .on==false' 10; then ok "pausing took the switch off ($(since "$M" | jq -c 'select(.kind=="switch")' | head -n 1))"; else fail "pausing did not take the switch off"; fi
  sleep 1
  [ "$(eui)" != "true" ] && ok "the attribute reads $(eui) after the pause" || fail "the attribute still reads true after the pause"
  # Not paused any more: on again (Chrome is still the active program).
  M=$(mark)
  echo '{"welcomed": true}' >"$HOMEB/desktop.json"
  if wait_for "$M" '.kind=="switch" and .on==true' 12; then ok "after the pause the switch is on again"; else fail "the switch did not come back after the pause"; fi
  # Left for a while (the app runs with GRAYLING_SWITCH_IDLE_SECS=40 here, instead of ten minutes; the app ends within it, further below): off.
  M=$(mark)
  osa -e 'tell application "TextEdit" to activate' >/dev/null
  if wait_for "$M" '.kind=="switch" and .on==false' 65; then ok "Chrome not the active program for 40 s (the test's ten minutes): the switch is off"; else fail "the switch stayed on while Chrome was left"; fi
  sleep 1
  [ "$(eui)" != "true" ] && ok "the attribute reads $(eui)" || fail "the attribute still reads true"
  # (Chrome stays open: the app's end is checked below.)
fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== pause from the settings (desktop.json)"
osa -e 'tell application "TextEdit" to activate' >/dev/null
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1
UNTIL=$(python3 -c 'import time; print(int(time.time()*1000) + 600000)')
echo "{\"welcomed\": true, \"paused_until\": $UNTIL}" >"$HOMEB/desktop.json"
sleep 3
M=$(mark)
type_text "Please let me know if you have any ques"
sleep 4
N=$(count_since "$M" '.kind=="shown"')
if [ "$N" = "0" ]; then ok "paused: nothing shows"; else fail "paused, and $N things showed"; fi
LASTARM="$(jq -c 'select(.kind=="armed")' "$LOG" | tail -n 1)"
if echo "$LASTARM" | jq -e '.count==0' >/dev/null 2>&1; then ok "paused: no hotkey held"; else fail "paused, and hotkeys are held" "$LASTARM"; fi
echo '{"welcomed": true}' >"$HOMEB/desktop.json"
sleep 3
M=$(mark)
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="shown" and .grey==true' 10; then ok "after the pause ends (the file changed back) the grey text shows again"; else fail "no grey text after the pause"; fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== the tray menu and the settings window (pictures)"
# The tray icon is an item of the second menu bar (the system's status items); nothing may show meanwhile (Esc is a hotkey while something shows).
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 2
# A real mouse click at the status item's place (an AX press does not open the menu: the tray's click handler opens Settings instead).
TRAYPOS="$(osa -e "tell application \"System Events\" to tell (first process whose unix id is $APPPID)" -e 'set p to position of menu bar item 1 of menu bar 2' -e 'set z to size of menu bar item 1 of menu bar 2' -e 'return (((item 1 of p) + (item 1 of z) / 2) as integer as text) & " " & (((item 2 of p) + (item 2 of z) / 2) as integer as text)' -e 'end tell')"
say "tray item at: $TRAYPOS"
read -r TX TY <<<"$(echo "$TRAYPOS" | tr -d ',')"
# A real mouse event is needed (System Events' `click at` is an AX action and the status item ignores it): cliclick posts one.
command -v cliclick >/dev/null 2>&1 || with_timeout 120 brew install cliclick >"$OUT/cliclick.log" 2>&1
if command -v cliclick >/dev/null 2>&1; then
  cliclick "m:${TX:-0},${TY:-0}" "c:${TX:-0},${TY:-0}" >"$OUT/tray-click.txt" 2>&1
else
  say "note: no cliclick: $(tail -n 2 "$OUT/cliclick.log" | tr '\n' ' ')"
fi
sleep 1.5
pic app-tray-menu
osa -e "tell application \"System Events\" to tell (first process whose unix id is $APPPID)" -e 'get name of every menu item of menu 1 of menu bar item 1 of menu bar 2' -e 'end tell' 2>&1 | head -n 3 | tee "$OUT/tray-items.txt"
if grep -q "Settings" "$OUT/tray-items.txt" 2>/dev/null; then ok "the tray menu opened: $(head -c 200 "$OUT/tray-items.txt")"; else say "note: the tray menu's items were not read ($(head -c 120 "$OUT/tray-items.txt")); the picture shows it if it opened"; fi
press 53
sleep 1
GRAYLING_HOME="$HOMEB" "$DESK" --settings general >/dev/null 2>&1
sleep 5
W="$(windows_of_app "$APPPID" 2>/dev/null | tr -dc '0-9')"
if [ "${W:-0}" -ge 1 ] 2>/dev/null; then ok "the settings window opens (--settings general): $W window on the screen"; else fail "no settings window on the screen"; fi
if wait_type "$APPPID" Foreground 10; then ok "the settings window opened from the tray's second start: the app is a Dock app (Foreground)"; else fail "the settings window is open, and the app is '$(app_type "$APPPID")' (wanted Foreground)"; fi
pic app-settings
say "settings window: $(osa -e "tell application \"System Events\" to tell (first process whose unix id is $APPPID) to get {name of window 1, size of window 1}")"
GRAYLING_HOME="$HOMEB" "$DESK" --settings suggestions >/dev/null 2>&1
sleep 3
pic app-settings-suggestions
# Closed as a person closes it: Cmd+W in the window (the app is in front: System Events makes it so). The app must be a menu bar app again within 2 s.
osa -e "tell application \"System Events\" to tell (first process whose unix id is $APPPID) to set frontmost to true" >/dev/null
sleep 0.5
osa -e 'tell application "System Events" to keystroke "w" using command down' >/dev/null
CLOSED_AT=$(python3 -c 'import time; print(time.time())')
if wait_type "$APPPID" UIElement 2; then ok "closing the settings window (Cmd+W) made the app a menu bar app again within 2 s (UIElement, $(python3 -c "import time; print(round(time.time() - $CLOSED_AT, 2))") s)"; else fail "the settings window was closed, and the app is '$(app_type "$APPPID")' 2 s later (wanted UIElement)"; fi
W="$(windows_of_app "$APPPID" 2>/dev/null | tr -dc '0-9')"
if [ "${W:-0}" = "0" ]; then ok "no window is left after Cmd+W"; else fail "$W windows left after Cmd+W" "$(windows_info "$APPPID")"; fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== quit leaves nothing running, and no hotkey held"
CHROME_ON=0
if [ -n "${CPID:-}" ] && kill -0 "$CPID" 2>/dev/null; then
  M=$(mark)
  osa -e 'tell application "Google Chrome" to activate' >/dev/null
  if wait_for "$M" '.kind=="switch" and .on==true' 12; then CHROME_ON=1; say "Chrome's switch is on again before the quit: $(eui)"; else say "note: Chrome's switch did not come on before the quit"; fi
fi
osa -e 'tell application "TextEdit" to activate' >/dev/null
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1
M=$(mark)
type_text "Please let me know if you have any prob"
wait_for "$M" '.kind=="shown" and .grey==true' 10 && ok "grey text shows (Tab is held) just before the quit" || fail "no grey text before the quit"
quit_app "$HOMEB"
sleep 2
if [ -z "$(app_pid)" ]; then ok "the app ended on --quit"; else fail "the app is still running after --quit"; fi
if [ "$CHROME_ON" = "1" ]; then
  if [ "$(eui)" != "true" ]; then ok "quitting took Chrome's switch off (it reads $(eui))"; else fail "Chrome's switch is still on after the app quit"; fi
  if [ "$(count_since "$M" '.kind=="switch" and .on==false')" != "0" ]; then ok "the app said so before it went"; else fail "no switch-off report on quit"; fi
  osa -e 'tell application "Google Chrome" to quit' >/dev/null 2>&1
  kill "$CPID" 2>/dev/null
fi
if [ -z "$(host_pid)" ]; then ok "the engine host ended with it"; else say "note: the engine host still runs (it ends by itself after ten idle minutes): $(host_pid)"; GRAYLING_HOME="$HOMEB" "$HOST" stop >/dev/null 2>&1; fi
sleep 1
LEFT="$(ps -axo pid=,command= | grep -E "Grayling.app" | grep -v grep | grep -v "macos-app" | grep -v "grayling serve" | head -n 5)"
if [ -z "$LEFT" ]; then ok "nothing of the app is left running (the engine host is shared and was stopped above)"; else fail "left running: $LEFT"; fi
# No hotkey held: Tab goes to TextEdit, though grey text was showing a moment ago.
osa -e 'tell application "TextEdit" to activate' >/dev/null
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1
press 48
sleep 1
GOT="$(doc)"
if [ "$GOT" = "$(printf '\t')" ]; then ok "after the quit Tab goes to the program (no hotkey is held)"; else fail "after the quit Tab did not reach TextEdit: '$GOT'"; fi

say "== end"
say "memory/CPU: $(cat "$OUT/cost.json" 2>/dev/null)"
jq -r '.kind' "$LOG" 2>/dev/null | sort | uniq -c | sort -rn | head -n 20
say "$CHECKS checks, $FAILED failed"
[ "$FAILED" -eq 0 ]
