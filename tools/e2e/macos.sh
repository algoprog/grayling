#!/bin/bash
# The end-to-end test of the macOS system, for GitHub's macOS computers (.github/workflows/e2e-macos.yml). It also runs on a Mac of your
# own (then it asks for the Accessibility permission the usual way, if it cannot grant it itself: see GRAYLING_E2E_NO_TCC).
#
#   tools/e2e/macos.sh            builds the harness, grants it Accessibility, runs TextEdit and Safari against it
#
# What it does, in order (docs/desktop.md, "How it is tested"):
#   1. builds `harness` (crates/grayling-macos/examples/harness.rs: the real loop, the real MacSystem, a fake brain);
#   2. grants it Accessibility and posting of key events in the TCC databases (GitHub's images have SIP off and passwordless sudo);
#      it is NOT granted Input Monitoring or Screen Recording: if everything works, the design's promise (no key listening, nothing
#      captured) holds. Screen Recording is given to the shell and screencapture only, for the pictures;
#   3. TextEdit with an empty plain-text document: types "Please let me know if you have any ques", takes a picture with the grey text
#      showing, presses Tab, reads the document back; then a word typed wrong (chip, Tab), Esc keeps it, and Tab with nothing showing goes
#      to the program (a tab character);
#   4. Safari with local pages: a textarea, a contenteditable (both must work), a password field and a `grayling-box` textarea (nothing
#      may show).
# Every check prints `ok: …` or `failed: …` (with what the harness said), all of them run, and the script ends non-zero if one failed.
# Pictures, the harness's log (JSON lines, no text except these test texts), the TCC tables and the system's facts are kept in $E2E_OUT.

set -u
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${E2E_OUT:-$ROOT/e2e-out}"
RUN_SECONDS="${E2E_SECONDS:-900}"
mkdir -p "$OUT/pics" "$OUT/data" "$OUT/pages"
LOG="$OUT/harness.log"
ERR="$OUT/harness.err"
: >"$LOG"
FAILED=0
CHECKS=0
HPID=""

say() { printf '%s\n' "$*"; }
ok() { CHECKS=$((CHECKS + 1)); say "ok: $1"; }
fail() {
  CHECKS=$((CHECKS + 1))
  FAILED=$((FAILED + 1))
  say "failed: $1"
  [ -n "${2:-}" ] && say "        $2"
  explain
}

# What the harness last said, to make a failure explain itself (technical facts; texts only of these test documents).
explain() {
  say "        -- the harness's last words --"
  for k in focus activate observe observer enable hotkey_refused armed permission worker_replaced replace_select; do
    jq -c "select(.kind==\"$k\")" "$LOG" 2>/dev/null | tail -n 2 | sed 's/^/        /'
  done
  jq -c 'select(.kind=="read" or .kind=="tap_read")' "$LOG" 2>/dev/null | tail -n 2 | sed 's/^/        /'
  jq -c 'select(.kind=="tap_show")' "$LOG" 2>/dev/null | tail -n 3 | sed 's/^/        /'
  jq -c 'select(.kind=="insert" or .kind=="replace" or .kind=="pass" or .kind=="hotkey")' "$LOG" 2>/dev/null | tail -n 4 | sed 's/^/        /'
  [ -s "$ERR" ] && { say "        -- harness stderr --"; tail -n 8 "$ERR" | sed 's/^/        /'; }
  say "        --"
}

with_timeout() { perl -e 'alarm shift; exec @ARGV' "$@"; }
osa() { with_timeout 20 osascript "$@" 2>&1; }

mark() { wc -l <"$LOG" | tr -d ' '; }
since() { tail -n +$(($1 + 1)) "$LOG"; }

# wait_for MARK JQ-FILTER SECONDS: a line after MARK for which the filter holds.
wait_for() {
  local m="$1" f="$2" t="${3:-6}" i=0
  while [ "$i" -lt $((t * 4)) ]; do
    if since "$m" | jq -c "select($f)" 2>/dev/null | head -n 1 | grep -q .; then return 0; fi
    sleep 0.25
    i=$((i + 1))
  done
  return 1
}

count_since() { since "$1" | jq -c "select($2)" 2>/dev/null | wc -l | tr -d ' '; }

type_text() {
  osa -e 'on run argv' -e 'tell application "System Events" to keystroke (item 1 of argv)' -e 'end run' -- "$1" >/dev/null
}
press() { # key code
  osa -e "tell application \"System Events\" to key code $1" >/dev/null
}

# ---------------------------------------------------------------------------------------------------------------------------------
say "== system"
{
  sw_vers
  uname -a
  echo "arch: $(uname -m)"
  echo "user: $(whoami)"
  csrutil status 2>&1 || true
  echo "jq: $(command -v jq || echo missing)"
} | tee "$OUT/system.txt"
command -v jq >/dev/null 2>&1 || { say "installing jq"; brew install jq >/dev/null 2>&1 || { say "failed: jq is needed"; exit 1; }; }

# ---------------------------------------------------------------------------------------------------------------------------------
say "== build"
if ! (cd "$ROOT" && cargo build -p grayling-macos --example harness 2>&1 | tail -n 5); then
  say "failed: the harness did not build"
  exit 1
fi
HARNESS="$OUT/harness"
cp "$ROOT/target/debug/examples/harness" "$HARNESS" 2>/dev/null || cp "${CARGO_TARGET_DIR:-$ROOT/target}/debug/examples/harness" "$HARNESS" || { say "failed: no harness binary"; exit 1; }
chmod +x "$HARNESS"
HARNESS="$(cd "$OUT" && pwd)/harness"
say "harness: $HARNESS"

# ---------------------------------------------------------------------------------------------------------------------------------
say "== permissions (TCC)"
TCC_SYS="/Library/Application Support/com.apple.TCC/TCC.db"
TCC_USER="$HOME/Library/Application Support/com.apple.TCC/TCC.db"

dump_tcc() {
  for db in "$TCC_SYS" "$TCC_USER"; do
    say "--- $db"
    sudo sqlite3 "$db" ".tables" ".schema access" "select service, client, client_type, auth_value, auth_reason, indirect_object_identifier from access where service in ('kTCCServiceAccessibility','kTCCServicePostEvent','kTCCServiceScreenCapture','kTCCServiceAppleEvents','kTCCServiceListenEvent') order by service, client" 2>&1 | head -n 80
  done
}

# grant DB SERVICE CLIENT [INDIRECT]: auth_value 2 = allowed, auth_reason 4 = set by the user (a system policy would be 5), client_type 1 = a path.
grant() {
  local db="$1" service="$2" client="$3" indirect="${4:-UNUSED}" itype="NULL"
  [ "$indirect" != "UNUSED" ] && itype=0
  sudo sqlite3 "$db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier_type, indirect_object_identifier, flags, last_modified) VALUES ('$service', '$client', 1, 2, 4, 1, $itype, '$indirect', 0, CAST(strftime('%s','now') AS INTEGER));" 2>&1 | sed 's/^/        sqlite: /'
}

if [ "${GRAYLING_E2E_NO_TCC:-}" = "1" ]; then
  say "GRAYLING_E2E_NO_TCC=1: the permissions are not touched; grant Accessibility to $HARNESS and to osascript by hand"
else
  say "before:"
  dump_tcc >"$OUT/tcc-before.txt" 2>&1
  head -n 40 "$OUT/tcc-before.txt"
  # Whoever sends keystrokes for the test (osascript, the shells, the runner) and the harness.
  PARENT_PATHS="$(ps -o comm= -p $PPID 2>/dev/null; ps -o comm= -p "$(ps -o ppid= -p $PPID | tr -d ' ')" 2>/dev/null)"
  CLIENTS=("$HARNESS" /usr/bin/osascript /bin/bash /bin/zsh /bin/sh /usr/bin/env /usr/bin/perl)
  while IFS= read -r p; do [ -n "$p" ] && CLIENTS+=("$p"); done <<<"$PARENT_PATHS"
  for db in "$TCC_SYS" "$TCC_USER"; do
    for c in "${CLIENTS[@]}"; do
      grant "$db" kTCCServiceAccessibility "$c"
      grant "$db" kTCCServicePostEvent "$c"
    done
  done
  # Automation: osascript and the shells may talk to System Events, TextEdit, Safari.
  for c in /usr/bin/osascript /bin/bash /bin/zsh /bin/sh; do
    for t in com.apple.systemevents com.apple.TextEdit com.apple.Safari com.apple.finder; do
      grant "$TCC_USER" kTCCServiceAppleEvents "$c" "$t"
    done
  done
  # Pictures only: the shell and screencapture may capture the screen. The harness may not.
  for c in /usr/sbin/screencapture /bin/bash /bin/zsh /bin/sh /usr/bin/osascript; do
    grant "$TCC_USER" kTCCServiceScreenCapture "$c"
    grant "$TCC_SYS" kTCCServiceScreenCapture "$c"
  done
  sudo killall tccd 2>/dev/null
  killall tccd 2>/dev/null
  sleep 1
  say "after:"
  dump_tcc >"$OUT/tcc-after.txt" 2>&1
  head -n 60 "$OUT/tcc-after.txt"
fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== start the harness"
defaults write com.apple.TextEdit RichText -int 0
for k in CorrectSpellingAutomatically CheckSpellingWhileTyping SmartQuotes SmartDashes TextReplacement SmartCopyPaste SmartLinks DataDetectors; do
  defaults write com.apple.TextEdit "$k" -bool false
done
for k in NSAutomaticTextCompletionEnabled NSAutomaticInlinePredictionEnabled NSAutomaticSpellingCorrectionEnabled NSAutomaticQuoteSubstitutionEnabled \
  NSAutomaticDashSubstitutionEnabled NSAutomaticTextReplacementEnabled NSAutomaticPeriodSubstitutionEnabled NSAutomaticCapitalizationEnabled; do
  defaults write -g "$k" -bool false
done
defaults write -g NSShowAppCentricOpenPanelInsteadOfUntitledFile -bool false

GRAYLING_E2E=1 "$HARNESS" --seconds "$RUN_SECONDS" --data "$OUT/data" --ready "$OUT/ready" >"$LOG" 2>"$ERR" &
HPID=$!
for _ in $(seq 1 80); do [ -e "$OUT/ready" ] && break; sleep 0.25; done
if [ -e "$OUT/ready" ] && kill -0 "$HPID" 2>/dev/null; then
  ok "the harness runs (pid $HPID)"
else
  fail "the harness did not start" "$(head -c 400 "$ERR")"
fi
TRUSTED="$(jq -r 'select(.kind=="harness") | .trusted' "$LOG" 2>/dev/null | head -n 1)"
if [ "$TRUSTED" = "true" ]; then
  ok "the harness has the Accessibility permission"
else
  fail "the harness is not trusted (AXIsProcessTrusted false)" "the grant to $HARNESS in the TCC database did not take; see tcc-after.txt"
fi

cleanup() {
  [ -n "$HPID" ] && kill "$HPID" 2>/dev/null
  osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
  osa -e 'tell application "Safari" to quit' >/dev/null 2>&1
  true
}
trap cleanup EXIT

pic() { # name
  if screencapture -x "$OUT/pics/$1.png" 2>"$OUT/pics/$1.err" && [ -s "$OUT/pics/$1.png" ]; then
    say "picture: pics/$1.png ($(wc -c <"$OUT/pics/$1.png" | tr -d ' ') bytes)"
  else
    say "no picture $1: $(head -c 200 "$OUT/pics/$1.err")"
  fi
}

# The windows of the harness on screen (layer, size): the overlay's panels. Needs JXA; where that does not run, the check is skipped.
overlay_windows() {
  osa -l JavaScript -e "ObjC.import('CoreGraphics'); ObjC.import('Foundation');
    var l = ObjC.deepUnwrap(ObjC.castRefToObject(\$.CGWindowListCopyWindowInfo(\$.kCGWindowListOptionOnScreenOnly, 0)));
    JSON.stringify(l.filter(function(w){return w.kCGWindowOwnerPID == $HPID;}).map(function(w){return {layer:w.kCGWindowLayer, w:w.kCGWindowBounds.Width, h:w.kCGWindowBounds.Height, x:w.kCGWindowBounds.X, y:w.kCGWindowBounds.Y};}))"
}

# ---------------------------------------------------------------------------------------------------------------------------------
say "== TextEdit"
osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
sleep 1
open -a TextEdit
sleep 3
osa -e 'tell application "TextEdit"' -e 'activate' -e 'if (count of documents) = 0 then make new document' -e 'set text of front document to ""' -e 'end tell' >"$OUT/textedit-open.txt"
sleep 1
M=$(mark)
osa -e 'tell application "TextEdit" to activate' >/dev/null
if wait_for "$M" '.kind=="focus" and .role=="AXTextArea"' 8; then
  ok "TextEdit's text area is seen as the focus (role AXTextArea)"
else
  fail "TextEdit's text area was not seen as the focus within 8 s" "front app: $(osa -e 'tell application "System Events" to get name of first process whose frontmost is true')"
fi
doc() { osa -e 'tell application "TextEdit" to get text of front document'; }

# -- completion: "ques" -> "questions"
M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
  ok "grey text shows after typing"
  sleep 0.5
  pic textedit-grey
  W="$(overlay_windows)"
  say "windows of the harness: $W"
  if echo "$W" | jq -e 'type=="array" and any(.[]; .layer==8 and .w>2)' >/dev/null 2>&1; then
    ok "an overlay panel (level 8) is on the screen"
  else
    say "skipped: no overlay panel was seen in the window list (JXA may not run here): $W"
  fi
  if wait_for "$M" '.kind=="tap_arm" and (.keys|index("Tab"))!=null' 4; then ok "Tab is armed while grey text shows"; else fail "Tab was not armed" "armed keys said: $(jq -c 'select(.kind=="armed")' "$LOG" | tail -n 2 | tr '\n' ' ')"; fi
else
  fail "no grey text after typing 'ques'" "the doc reads: $(doc)"
  pic textedit-nothing
fi
M=$(mark)
press 48
sleep 1.5
GOT="$(doc)"
if [ "$GOT" = "Please let me know if you have any questions" ]; then ok "Tab took the word: the document reads '…any questions'"; else fail "after Tab the document reads: '$GOT'" "wanted: 'Please let me know if you have any questions'"; fi
if wait_for "$M" '.kind=="hotkey" and .key=="tab"' 1; then ok "the Tab hotkey fired"; else fail "the Tab hotkey did not fire" "hotkey_refused: $(jq -c 'select(.kind=="hotkey_refused")' "$LOG" | tail -n 1)"; fi
pic textedit-after-tab

# -- a word typed wrong: chip, Tab
M=$(mark)
type_text " I definately "
if wait_for "$M" '.kind=="tap_show" and .chip==true' 8; then
  ok "the chip shows for 'definately'"
  sleep 0.5
  pic textedit-chip
  if wait_for "$M" '.kind=="shown" and .chip==true and .chip_target!=null' 2; then ok "the word's rectangle was found for the chip"; else say "note: no rectangle for the word (the chip is drawn at the caret): $(jq -c 'select(.kind=="shown")' "$LOG" | tail -n 1)"; fi
else
  fail "no chip after ' I definately '" "the doc reads: $(doc)"
  pic textedit-nochip
fi
press 48
sleep 1.5
GOT="$(doc)"
if [ "$GOT" = "Please let me know if you have any questions I definitely " ]; then ok "Tab put 'definitely' in place of 'definately'"; else fail "after Tab on the chip the document reads: '$GOT'" "wanted: 'Please let me know if you have any questions I definitely '"; fi
jq -c 'select(.kind=="replace" or .kind=="tap_replace")' "$LOG" | tail -n 2 | sed 's/^/        /'

# -- Esc keeps the word
M=$(mark)
type_text "teh "
if wait_for "$M" '.kind=="tap_show" and .chip==true' 8; then
  press 53
  sleep 1
  GOT="$(doc)"
  if [ "$GOT" = "Please let me know if you have any questions I definitely teh " ]; then ok "Esc kept 'teh' as typed"; else fail "after Esc the document reads: '$GOT'"; fi
  if wait_for "$M" '.kind=="tap_show" and .yes==false' 3; then ok "the chip went away with Esc"; else fail "the chip stayed after Esc"; fi
else
  fail "no chip after 'teh '" "the doc reads: $(doc)"
fi

# -- Tab with nothing showing goes to the program
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1.5
M=$(mark)
LASTARM="$(jq -c 'select(.kind=="tap_arm")' "$LOG" | tail -n 1)"
say "last arm: $LASTARM"
if echo "$LASTARM" | jq -e '.keys|length==0' >/dev/null 2>&1; then ok "no hotkey is held while nothing shows"; else fail "hotkeys are still held with nothing showing" "$LASTARM"; fi
press 48
sleep 1
GOT="$(doc)"
if [ "$GOT" = "$(printf '\t')" ]; then ok "Tab with nothing showing went to TextEdit (a tab character)"; else fail "Tab with nothing showing: the document reads '$(printf '%s' "$GOT" | od -c | head -n 2 | tr '\n' ' ')'" "wanted one tab character"; fi
if [ "$(count_since "$M" '.kind=="hotkey"')" = "0" ]; then ok "no hotkey fired for it"; else fail "a hotkey fired for a Tab with nothing showing"; fi
osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Safari"
cat >"$OUT/pages/common.js" <<'EOF'
function wire(id) {
  var el = document.getElementById(id);
  function show() { document.title = 'v:' + (el.value !== undefined ? el.value : el.innerText); }
  el.addEventListener('input', show);
  el.focus();
}
EOF
page() { # name, element html, id
  cat >"$OUT/pages/$1.html" <<EOF
<!doctype html><meta charset="utf-8"><title>$1</title>
<style>body{font:16px -apple-system,Helvetica;margin:30px} textarea,input,div.ce{display:block;width:520px;margin:10px 0;font:16px Helvetica;padding:6px} div.ce{border:1px solid #888;min-height:60px}</style>
$2
<script src="common.js"></script>
<script>wire('$3');</script>
EOF
}
page textarea '<textarea id="ta" rows="4" autofocus></textarea>' ta
page editable '<div id="ce" class="ce" contenteditable="true" autofocus></div>' ce
page password '<input id="pw" type="password" autofocus>' pw
page graybox '<textarea id="gb" class="grayling-box" rows="4" autofocus></textarea>' gb

safari_open() { # page
  osa -e 'on run argv' -e 'tell application "Safari"' -e 'activate' -e 'if (count of windows) = 0 then make new document' -e 'set URL of front document to (item 1 of argv)' -e 'end tell' -e 'end run' -- "file://$OUT/pages/$1.html" >/dev/null
  sleep 3
}
title() { osa -e 'tell application "Safari" to get name of front document'; }

open -a Safari
sleep 4
safari_open textarea
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
if wait_for "$M" '.kind=="focus"' 6; then say "focus seen: $(jq -c 'select(.kind=="focus")' "$LOG" | tail -n 1)"; else say "note: no focus report from Safari yet"; fi
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
  ok "grey text shows in a Safari textarea"
  sleep 0.5
  pic safari-textarea-grey
  press 48
  sleep 2
  T="$(title)"
  if [ "$T" = "v:Please let me know if you have any questions" ]; then ok "Tab took the word in the Safari textarea"; else fail "the Safari textarea reads: '$T'" "wanted 'v:Please let me know if you have any questions'"; fi
else
  fail "no grey text in the Safari textarea" "the page title says: $(title)"
  pic safari-textarea-nothing
fi

safari_open editable
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
  ok "grey text shows in a Safari contenteditable"
  sleep 0.5
  pic safari-editable-grey
  press 48
  sleep 2
  T="$(title)"
  if [ "$T" = "v:Please let me know if you have any questions" ]; then ok "Tab took the word in the Safari contenteditable"; else fail "the Safari contenteditable reads: '$T'" "wanted 'v:Please let me know if you have any questions'"; fi
else
  fail "no grey text in the Safari contenteditable" "the page title says: $(title)"
  pic safari-editable-nothing
fi

safari_open password
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
sleep 4
N=$(count_since "$M" '.kind=="tap_show" and .yes==true')
if [ "$N" = "0" ]; then ok "nothing shows in a password field"; else fail "$N suggestions showed in a password field"; fi
if [ "$(count_since "$M" '(.kind=="focus" and .text_box=="secure") or (.kind=="tap_read" and .secure==true)')" != "0" ]; then
  ok "the password field was seen as secure"
else
  fail "the password field was not reported secure" "the focus lines of Safari: $(since "$M" | jq -c 'select(.kind=="focus")' | tail -n 3 | tr '\n' ' ')"
fi
pic safari-password

safari_open graybox
M=$(mark)
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
type_text "Please let me know if you have any ques"
sleep 4
N=$(count_since "$M" '.kind=="tap_show" and .yes==true')
if [ "$N" = "0" ]; then ok "nothing shows in a grayling-box textarea"; else fail "$N suggestions showed in a grayling-box textarea"; fi
if [ "$(count_since "$M" '.kind=="tap_read" and .grayling_box==true')" != "0" ]; then ok "the class grayling-box was read (AXDOMClassList)"; else fail "the class grayling-box was not read" "classes seen: $(jq -c 'select(.kind=="tap_read") | .classes' "$LOG" | tail -n 3 | tr '\n' ' ')"; fi
pic safari-graybox
osa -e 'tell application "Safari" to quit' >/dev/null 2>&1

# ---------------------------------------------------------------------------------------------------------------------------------
say "== end"
kill "$HPID" 2>/dev/null
sleep 1
HPID=""
say "kinds in the harness log:"
jq -r '.kind' "$LOG" 2>/dev/null | sort | uniq -c | sort -rn | head -n 30
say "$CHECKS checks, $FAILED failed"
[ "$FAILED" -eq 0 ]
