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
  screencapture -x "$OUT/pics/failed-$FAILED.png" 2>/dev/null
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

# A system dialog of another process (an Automation prompt, "… wants to control TextEdit") takes the focus and keeps it: click "Allow" on any
# window with the subrole AXSystemDialog. Run once now and every few seconds in the background for the whole test.
dismiss_dialogs() {
  with_timeout 25 osascript -e 'tell application "System Events"' \
    -e 'set out to ""' \
    -e 'repeat with p in (every process)' \
    -e 'try' \
    -e 'if subrole of window 1 of p is "AXSystemDialog" then' \
    -e 'set b to ""' \
    -e 'try' \
    -e 'click button "Allow" of window 1 of p' \
    -e 'set b to "Allow"' \
    -e 'on error' \
    -e 'try' \
    -e 'click button "OK" of window 1 of p' \
    -e 'set b to "OK"' \
    -e 'end try' \
    -e 'end try' \
    -e 'set out to out & (name of p) & ":" & b & ";"' \
    -e 'end if' \
    -e 'end try' \
    -e 'end repeat' \
    -e 'return out' \
    -e 'end tell' 2>&1
}
DISMISSER=""
start_dismisser() {
  (
    while true; do
      r="$(dismiss_dialogs)"
      [ -n "$r" ] && echo "$(date +%T) $r" >>"$OUT/dialogs.log"
      sleep 2
    done
  ) >/dev/null 2>&1 &
  DISMISSER=$!
}

# zoom NAME: a crop of the last picture round the grey text (4 times larger), from the last grey_frame the harness drew.
zoom() {
  local f x y w h sc
  f="$(jq -c 'select(.kind=="grey_frame" or .kind=="chip_frame")' "$LOG" | tail -n 1)"
  [ -z "$f" ] && return
  sc="$(jq -r 'select(.kind=="harness") | .scale // 1' "$LOG" | head -n 1)"
  read -r x y w h < <(echo "$f" | jq -r --argjson sc "$sc" '.frame | "\(((.[0]-70)*$sc)|floor|if .<0 then 0 else . end) \(((.[1]-14)*$sc)|floor|if .<0 then 0 else . end) \(((.[2]+140)*$sc)|floor) \(((.[3]+28)*$sc)|floor)"')
  [ -s "$OUT/pics/$1.png" ] || return
  sips -c "$h" "$w" --cropOffset "$y" "$x" "$OUT/pics/$1.png" --out "$OUT/pics/$1-crop.png" >/dev/null 2>&1 &&
    sips -z $((h * 4)) $((w * 4)) "$OUT/pics/$1-crop.png" --out "$OUT/pics/$1-zoom.png" >/dev/null 2>&1 && say "zoom: pics/$1-zoom.png ($f)"
}

# click_named PROCESS BUTTON: a button by name, in the window, in its sheet, or anywhere under the window (the layout differs between macOS versions).
click_named() {
  osa -e 'on run argv' -e 'set n to item 2 of argv' -e 'tell application "System Events" to tell process (item 1 of argv)' \
    -e 'try' -e 'click button n of window 1' -e 'return "window"' -e 'end try' \
    -e 'try' -e 'click button n of sheet 1 of window 1' -e 'return "sheet"' -e 'end try' \
    -e 'try' -e 'repeat with e in (entire contents of window 1)' -e 'try' -e 'if (role of e is "AXButton") and (name of e is n) then' -e 'click e' -e 'return "deep"' -e 'end if' -e 'end try' -e 'end repeat' -e 'end try' \
    -e 'return "not found"' -e 'end tell' -e 'end run' -- "$1" "$2"
}

# baseline NAME: the grey text stands on the baseline of the text before it (a picture measure: tools/e2e/baseline.py); light appearance only.
baseline() {
  local f sc r
  if [ ! -x "$OUT/venv/bin/python" ]; then
    python3 -m venv "$OUT/venv" >/dev/null 2>&1 && "$OUT/venv/bin/pip" install --quiet pillow >"$OUT/venv.log" 2>&1
  fi
  if ! "$OUT/venv/bin/python" -c 'import PIL' 2>/dev/null; then say "skipped: no PIL for the baseline measure of $1 ($(tail -n 2 "$OUT/venv.log" 2>/dev/null | tr '\n' ' '))"; return; fi
  f="$(jq -c 'select(.kind=="grey_frame")' "$LOG" | tail -n 1)"
  sc="$(jq -r 'select(.kind=="harness") | .scale // 1' "$LOG" | head -n 1)"
  [ -s "$OUT/pics/$1.png" ] && [ -n "$f" ] || { say "skipped: no picture or frame for the baseline of $1"; return; }
  r="$("$OUT/venv/bin/python" "$ROOT/tools/e2e/baseline.py" "$OUT/pics/$1.png" "$sc" $(echo "$f" | jq -r '.caret | "\(.[0]) \(.[1]) \(.[3])"'))"
  say "baseline $1: $r"
  if echo "$r" | jq -e '.black_rows == null and .grey_rows != null' >/dev/null 2>&1 && [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 26 ] && echo "$1" | grep -q safari; then
    say "skipped: Safari's page is not in the picture on macOS 26 in this VM (only the overlay is), so its baseline cannot be measured; the same rows on 15 are checked"
    return
  fi
  if echo "$r" | jq -e '.diff_px != null and (.diff_px|fabs) <= 1' >/dev/null 2>&1; then ok "the grey text is on the baseline in $1 (rows: $(echo "$r" | jq -c '[.black_rows[1], .grey_rows[1]]'))"; else fail "the grey text is not on the baseline in $1" "$r"; fi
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
    sudo sqlite3 "$db" ".tables" ".schema access" "select service, client, client_type, auth_value, auth_reason, indirect_object_identifier from access where service in ('kTCCServiceAccessibility','kTCCServicePostEvent','kTCCServiceScreenCapture','kTCCServiceAppleEvents','kTCCServiceListenEvent') order by service, client" 2>&1 | head -n 400
  done
}

# grant SQLFILE SERVICE CLIENT [INDIRECT]: auth_value 2 = allowed, auth_reason 4 = set by the user, client_type 1 = a path. The statements are
# collected in a file per database and applied in one go.
grant() {
  local f="$1" service="$2" client="$3" indirect="${4:-UNUSED}" itype="NULL"
  [ "$indirect" != "UNUSED" ] && itype=0
  printf "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier_type, indirect_object_identifier, flags, last_modified) VALUES ('%s', '%s', 1, 2, 4, 1, %s, '%s', 0, CAST(strftime('%%s','now') AS INTEGER));\n" "$service" "$client" "$itype" "$indirect" >>"$f"
}

if [ "${GRAYLING_E2E_NO_TCC:-}" = "1" ]; then
  say "GRAYLING_E2E_NO_TCC=1: the permissions are not touched; grant Accessibility to $HARNESS and to osascript by hand"
else
  say "before:"
  dump_tcc >"$OUT/tcc-before.txt" 2>&1
  head -n 12 "$OUT/tcc-before.txt" | cut -c1-160
  # Whoever sends keystrokes for the test (osascript, the shells, the runner's parents) and the harness; and every client the databases already
  # know: the process the system calls *responsible* for an Apple event may be the runner's agent and not osascript (the first run was stopped
  # by a dialog: "hosted-compute-agent wants access to control TextEdit").
  PARENT_PATHS="$(ps -o comm= -p $PPID 2>/dev/null; ps -o comm= -p "$(ps -o ppid= -p $PPID | tr -d ' ')" 2>/dev/null)"
  CLIENTS=("$HARNESS" /usr/bin/osascript /bin/bash /bin/zsh /bin/sh /usr/bin/env /usr/bin/perl /usr/sbin/screencapture)
  while IFS= read -r p; do [ -n "$p" ] && CLIENTS+=("$p"); done <<<"$PARENT_PATHS"
  while IFS= read -r p; do [ -n "$p" ] && CLIENTS+=("$p"); done < <( (sudo sqlite3 "$TCC_SYS" "select distinct client from access where client_type=1"; sudo sqlite3 "$TCC_USER" "select distinct client from access where client_type=1") 2>/dev/null | sort -u)
  TARGETS=(com.apple.systemevents com.apple.TextEdit com.apple.Safari com.apple.finder com.google.Chrome com.apple.Notes com.apple.Terminal)
  for db in "$TCC_SYS" "$TCC_USER"; do
    f="$OUT/grant-$([ "$db" = "$TCC_SYS" ] && echo system || echo user).sql"
    : >"$f"
    for c in "${CLIENTS[@]}"; do
      grant "$f" kTCCServiceAccessibility "$c"
      grant "$f" kTCCServicePostEvent "$c"
      for t in "${TARGETS[@]}"; do grant "$f" kTCCServiceAppleEvents "$c" "$t"; done
    done
    # Pictures only: the shell and screencapture may capture the screen. The harness may not.
    for c in /usr/sbin/screencapture /bin/bash /bin/zsh /bin/sh /usr/bin/osascript; do grant "$f" kTCCServiceScreenCapture "$c"; done
    say "applying $(wc -l <"$f" | tr -d ' ') grants to $db"
    sudo sqlite3 "$db" <"$f" 2>&1 | head -n 5 | sed 's/^/        sqlite: /'
  done
  sudo killall tccd 2>/dev/null
  killall tccd 2>/dev/null
  sleep 1
  say "after:"
  dump_tcc >"$OUT/tcc-after.txt" 2>&1
  head -n 6 "$OUT/tcc-after.txt" | cut -c1-160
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
# Web content has its own switches (Safari showed a "sues" correction bubble over the typed "ques").
for k in WebAutomaticSpellingCorrectionEnabled WebContinuousSpellCheckingEnabled WebAutomaticTextReplacementEnabled WebAutomaticQuoteSubstitutionEnabled \
  WebAutomaticDashSubstitutionEnabled WebAutomaticLinkDetectionEnabled WebGrammarCheckingEnabled; do
  defaults write -g "$k" -bool false
  defaults write com.apple.Safari "$k" -bool false 2>/dev/null
done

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

start_dismisser
cleanup() {
  [ -n "${DISMISSER:-}" ] && { pkill -P "$DISMISSER" 2>/dev/null; kill "$DISMISSER" 2>/dev/null; }
  [ -n "${SERVER:-}" ] && kill "$SERVER" 2>/dev/null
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
say "== hotkeys"
for k in tab right escape ctrl+space; do
  if jq -e --arg k "$k" 'select(.kind=="armed") | select((.keys // "") | split(",") | index($k) != null)' "$LOG" >/dev/null 2>&1; then ok "RegisterEventHotKey accepted $k without modifiers (Ctrl for ctrl+space)"; fi
done
REFUSED="$(jq -c 'select(.kind=="hotkey_refused")' "$LOG" | head -n 4 | tr '\n' ' ')"
if [ -z "$REFUSED" ]; then ok "no hotkey was refused"; else fail "RegisterEventHotKey refused a key" "$REFUSED"; fi
jq -c 'select(.kind=="armed")' "$LOG" | head -n 3 | sed 's/^/        /'

say "== TextEdit"
osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
sleep 1
M0=$(mark)
with_timeout 30 open -a TextEdit
sleep 3
dismiss_dialogs
osa -e 'tell application "TextEdit"' -e 'activate' -e 'if (count of documents) = 0 then make new document' -e 'set text of front document to ""' -e 'end tell' >"$OUT/textedit-open.txt"
cat "$OUT/textedit-open.txt"
dismiss_dialogs
sleep 1
osa -e 'tell application "TextEdit" to activate' >/dev/null
if wait_for "$M0" '.kind=="focus" and .role=="AXTextArea"' 8; then
  ok "TextEdit's text area is seen as the focus (role AXTextArea)"
else
  fail "TextEdit's text area was not seen as the focus within 8 s" "front app: $(osa -e 'tell application "System Events" to get name of first process whose frontmost is true')"
fi
doc() { osa -e 'tell application "TextEdit" to get text of front document'; }
last_grey() { jq -c 'select(.kind=="grey_frame")' "$LOG" | tail -n 1; }

# -- completion: "ques" -> "questions"
M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
  ok "grey text shows after typing"
  sleep 0.7
  pic textedit-grey
  zoom textedit-grey
  baseline textedit-grey
  W="$(overlay_windows)"
  say "windows of the harness: $W"
  if echo "$W" | jq -e 'type=="array" and any(.[]; .layer==8 and .w>2)' >/dev/null 2>&1; then
    ok "an overlay panel (level 8) is on the screen"
  else
    say "skipped: no overlay panel was seen in the window list (JXA may not run here): $W"
  fi
  if wait_for "$M" '.kind=="tap_arm" and (.keys|index("Tab"))!=null' 4; then ok "Tab is armed while grey text shows"; else fail "Tab was not armed" "armed keys said: $(jq -c 'select(.kind=="armed")' "$LOG" | tail -n 2 | tr '\n' ' ')"; fi

  # -- typing the letters of the grey text shortens it, in place: its right end stays where it was, nothing is hidden meanwhile.
  F0="$(last_grey)"
  M2=$(mark)
  type_text "t"
  sleep 1
  F1="$(last_grey)"
  type_text "i"
  sleep 1
  F2="$(last_grey)"
  say "grey frames: $(echo "$F0" | jq -c .frame) $(echo "$F1" | jq -c .frame) $(echo "$F2" | jq -c .frame)"
  JUMP="$(jq -n --argjson a "${F0:-null}" --argjson b "${F1:-null}" --argjson c "${F2:-null}" '
    def e: (.frame[0] + .frame[2]);
    if ($a == null or $b == null or $c == null) then "missing frames"
    elif (($b|e) - ($a|e) | fabs) > 2.5 then "the right end moved from \($a|e) to \($b|e) after t"
    elif (($c|e) - ($b|e) | fabs) > 2.5 then "the right end moved from \($b|e) to \($c|e) after i"
    elif ($b.frame[2] >= $a.frame[2]) or ($c.frame[2] >= $b.frame[2]) then "the grey text did not get shorter"
    elif (($b.frame[1] - $a.frame[1]) | fabs) > 1 then "the grey text moved vertically" else "" end')"
  JUMP="${JUMP//\"/}"
  if [ -z "$JUMP" ]; then ok "typing the letters of the grey text shortened it with no jump"; else fail "typing the grey text's letters: $JUMP"; fi
  if [ "$(count_since "$M2" '.kind=="tap_show" and .yes==false')" = "0" ]; then ok "the grey text was never hidden while its letters were typed (no flicker)"; else fail "the grey text was hidden while its letters were typed"; fi
  pic textedit-shortened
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
  sleep 0.7
  pic textedit-chip
  zoom textedit-chip
  if wait_for "$M" '.kind=="shown" and .chip==true and .chip_target!=null' 2; then ok "the word's rectangle was found for the chip"; else fail "no rectangle for the typed word (the chip is drawn at the caret)" "$(jq -c 'select(.kind=="shown")' "$LOG" | tail -n 1)"; fi
  if [ "$(count_since "$M" '.kind=="shown" and .marks>=1')" != "0" ]; then ok "the word is underlined (a mark rectangle was found)"; else fail "no underline for the typed word"; fi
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

# -- a fix of a word before the caret: the caret is after two more words, and stays there
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
sleep 1.5
M=$(mark)
type_text "I definately think so "
if wait_for "$M" '.kind=="tap_show" and .chip==true' 8; then
  ok "the chip shows for a typo two words before the caret"
  sleep 0.5
  pic textedit-chip-before
  press 48
  sleep 1.5
  GOT="$(doc)"
  if [ "$GOT" = "I definitely think so " ]; then ok "the fix of a word before the caret went in, the text after it kept"; else fail "after the fix of an earlier word the document reads: '$GOT'" "wanted: 'I definitely think so '"; fi
  type_text "x"
  sleep 1
  GOT="$(doc)"
  if [ "$GOT" = "I definitely think so x" ]; then ok "the caret was still at the end of the text after the fix (the next letter went there)"; else fail "typing after the fix gave: '$GOT'" "wanted: 'I definitely think so x'"; fi
else
  fail "no chip for a typo before the caret" "the doc reads: $(doc)"
fi

# -- dark appearance: the grey text and the chip again
osa -e 'tell application "System Events" to tell appearance preferences to set dark mode to true' >/dev/null
sleep 2
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
osa -e 'tell application "TextEdit" to activate' >/dev/null
sleep 1.5
M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
  ok "grey text shows in the dark appearance"
  sleep 0.7
  pic textedit-grey-dark
  zoom textedit-grey-dark
else
  fail "no grey text in the dark appearance" "the doc reads: $(doc)"
  pic textedit-nothing-dark
fi
press 48
sleep 1.5
type_text " I definately "
if wait_for "$M" '.kind=="tap_show" and .chip==true' 8; then
  sleep 0.7
  pic textedit-chip-dark
  zoom textedit-chip-dark
  ok "the chip shows in the dark appearance"
else
  fail "no chip in the dark appearance"
fi
press 53
osa -e 'tell application "System Events" to tell appearance preferences to set dark mode to false' >/dev/null
sleep 2

# -- Tab with nothing showing goes to the program
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
osa -e 'tell application "TextEdit" to activate' >/dev/null
sleep 2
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

# Safari asks "Confirm the file to load" for a file:// page outside its sandbox: the pages are served on localhost instead.
python3 -m http.server 8765 --bind 127.0.0.1 --directory "$OUT/pages" >"$OUT/http.log" 2>&1 &
SERVER=$!
sleep 1
URL="http://127.0.0.1:8765"
safari_open() { # page
  osa -e 'on run argv' -e 'tell application "Safari"' -e 'activate' -e 'if (count of windows) = 0 then make new document' -e 'set URL of front document to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
  sleep 3
}
title() { osa -e 'tell application "Safari" to get name of front document'; }

with_timeout 30 open -a Safari
sleep 4
dismiss_dialogs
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
  zoom safari-textarea-grey
  baseline safari-textarea-grey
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
  zoom safari-editable-grey
  baseline safari-editable-grey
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
say "== Chrome"
CHROME="/Applications/Google Chrome.app"
if [ -d "$CHROME" ]; then
  mkdir -p "$OUT/chrome-profile"
  chrome_open() { # page
    osa -e 'on run argv' -e 'tell application "Google Chrome"' -e 'activate' -e 'if (count of windows) = 0 then make new window' -e 'set URL of active tab of front window to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
    sleep 3
  }
  ctitle() { osa -e 'tell application "Google Chrome" to get title of active tab of front window'; }
  M=$(mark)
  "$CHROME/Contents/MacOS/Google Chrome" --user-data-dir="$OUT/chrome-profile" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen --force-renderer-accessibility about:blank >"$OUT/chrome.log" 2>&1 &
  CPID=$!
  sleep 6
  dismiss_dialogs
  say "Chrome pid $CPID; accessibility switches: $(since "$M" | jq -c 'select(.kind=="enable")' | head -n 2 | tr '\n' ' ')"
  # Chrome builds its page tree some time after it is told (or after a client asks): load the page, and load it again until the harness sees
  # a text box of the page (not the address bar) with the focus.
  chrome_ready() { # page
    local i
    for i in 1 2 3 4; do
      M=$(mark)
      chrome_open "$1"
      if wait_for "$M" ".kind==\"focus\" and .pid==$CPID and .text_box!=\"other\" and .role!=\"AXTextField\"" 10 || wait_for "$M" ".kind==\"focus\" and .pid==$CPID and .text_box==\"secure\"" 1; then return 0; fi
      say "Chrome: no page text box seen after load $i (focus lines: $(since "$M" | jq -c 'select(.kind=="focus" and .pid=='"$CPID"') | [.role,.subrole,.text_box]' | tr '\n' ' '))"
    done
    return 1
  }
  chrome_ready textarea || say "note: Chrome never showed the page's textarea as the focus"
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
    ok "grey text shows in a Chrome textarea"
    sleep 0.7
    pic chrome-textarea-grey
    zoom chrome-textarea-grey
  baseline chrome-textarea-grey
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:Please let me know if you have any questions" ]; then ok "Tab took the word in the Chrome textarea"; else fail "the Chrome textarea reads: '$T'" "wanted 'v:Please let me know if you have any questions'"; fi
  else
    fail "no grey text in the Chrome textarea" "the page title says: $(ctitle)"
    pic chrome-textarea-nothing
  fi
  chrome_ready editable || say "note: Chrome never showed the contenteditable as the focus"
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
    ok "grey text shows in a Chrome contenteditable"
    sleep 0.7
    pic chrome-editable-grey
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:Please let me know if you have any questions" ]; then ok "Tab took the word in the Chrome contenteditable"; else fail "the Chrome contenteditable reads: '$T'" "wanted 'v:Please let me know if you have any questions'"; fi
  else
    fail "no grey text in the Chrome contenteditable" "the page title says: $(ctitle)"
    pic chrome-editable-nothing
  fi
  chrome_ready password
  M=$(mark)
  type_text "Please let me know if you have any ques"
  sleep 4
  N=$(count_since "$M" '.kind=="tap_show" and .yes==true')
  if [ "$N" = "0" ]; then ok "nothing shows in a Chrome password field"; else fail "$N suggestions showed in a Chrome password field"; fi
  say "chrome password focus: $(since "$M" | jq -c 'select(.kind=="focus")' | tail -n 1)"
  chrome_ready graybox
  M=$(mark)
  type_text "Please let me know if you have any ques"
  sleep 4
  N=$(count_since "$M" '.kind=="tap_show" and .yes==true')
  if [ "$N" = "0" ]; then ok "nothing shows in a Chrome grayling-box textarea"; else fail "$N suggestions showed in a Chrome grayling-box textarea"; fi
  osa -e 'tell application "Google Chrome" to quit' >/dev/null 2>&1
  # ---- Chrome as a person has it: no --force-renderer-accessibility. Its page content answers no rectangles, so the suggestion is a chip
  # anchored at the box (just under its bottom-left corner): it must show, Tab must insert, nothing may show in a password field.
  kill "$CPID" 2>/dev/null
  sleep 2
  say "== Chrome without --force-renderer-accessibility"
  mkdir -p "$OUT/chrome-profile2"
  M=$(mark)
  "$CHROME/Contents/MacOS/Google Chrome" --user-data-dir="$OUT/chrome-profile2" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen about:blank >"$OUT/chrome2.log" 2>&1 &
  CPID=$!
  sleep 6
  chrome_state() { # NAME: chrome://accessibility in a window of its own, a picture, and the window closed again
    osa -e 'tell application "Google Chrome"' -e 'make new window' -e 'set URL of active tab of front window to "chrome://accessibility"' -e 'end tell' >/dev/null
    sleep 3
    pic "$1"
    osa -e 'tell application "Google Chrome" to close front window' >/dev/null
    sleep 1
  }
  chrome_state chrome-accessibility-before
  chrome_ready textarea
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true and .caret==null' 10; then
    ok "a chip shows at the box in Chrome without the flag (textarea)"
    sleep 0.7
    pic chrome-plain-chip
    zoom chrome-plain-chip
    say "chip: $(jq -c 'select(.kind=="chip_frame")' "$LOG" | tail -n 1)"
    if jq -e 'select(.kind=="chip_frame" and .anchor=="box")' "$LOG" >/dev/null 2>&1; then ok "the chip is anchored at the box"; else fail "no chip anchored at the box"; fi
    if wait_for "$M" '.kind=="tap_arm" and (.keys|index("Tab"))!=null' 3; then ok "Tab is armed while the chip shows"; else fail "Tab was not armed for the chip at the box"; fi
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:Please let me know if you have any questions" ]; then ok "Tab inserted the word in Chrome without the flag (textarea)"; else fail "Chrome without the flag: the textarea reads '$T'" "wanted 'v:Please let me know if you have any questions'"; fi
  else
    fail "no chip in Chrome without the flag (textarea)" "$(since "$M" | jq -c 'select(.kind=="caret_none" or .kind=="tap_show")' | tail -n 3 | tr '\n' ' ')"
    pic chrome-plain-nothing
  fi
  chrome_ready editable
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true and .caret==null' 10; then
    ok "a chip shows at the box in Chrome without the flag (contenteditable)"
    sleep 0.7
    pic chrome-plain-chip-editable
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:Please let me know if you have any questions" ]; then ok "Tab inserted the word in Chrome without the flag (contenteditable)"; else fail "Chrome without the flag: the contenteditable reads '$T'" "wanted 'v:Please let me know if you have any questions'"; fi
  else
    fail "no chip in Chrome without the flag (contenteditable)" "$(since "$M" | jq -c 'select(.kind=="caret_none" or .kind=="tap_show")' | tail -n 3 | tr '\n' ' ')"
    pic chrome-plain-nothing-editable
  fi
  # A word typed wrong, whose rectangle there is none of: the chip of the fix, at the box.
  chrome_ready textarea
  M=$(mark)
  type_text "I definately "
  if wait_for "$M" '.kind=="tap_show" and .chip==true and .caret==null' 10; then
    ok "the typo chip shows at the box in Chrome without the flag"
    sleep 0.7
    pic chrome-plain-typo
    zoom chrome-plain-typo
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:I definitely " ]; then ok "Tab put the fix in Chrome without the flag"; else fail "Chrome without the flag: after the fix the textarea reads '$T'" "wanted 'v:I definitely '"; fi
  else
    fail "no typo chip in Chrome without the flag" "$(since "$M" | jq -c 'select(.kind=="tap_show")' | tail -n 2 | tr '\n' ' ')"
    pic chrome-plain-typo-nothing
  fi
  chrome_ready password
  M=$(mark)
  type_text "Please let me know if you have any ques"
  sleep 4
  N=$(count_since "$M" '.kind=="tap_show" and .yes==true')
  if [ "$N" = "0" ]; then ok "nothing shows in a Chrome password field without the flag"; else fail "$N things showed in a Chrome password field without the flag"; fi
  say "chrome (plain) password focus: $(since "$M" | jq -c 'select(.kind=="focus") | [.role,.subrole,.text_box]' | tail -n 2 | tr '\n' ' ')"

  # ---- Looking further: what turns the page's rectangles on? Experiments on a Chrome that has not been told (probe), each followed by a
  # new measure; Chrome's own page chrome://accessibility before and after.
  chrome_ready textarea
  type_text "Please let me know if you have any ques"
  sleep 1
  "$HARNESS" --probe-ax "$CPID" >"$OUT/chrome-probe.json" 2>"$OUT/chrome-probe.err"
  jq -c 'select(.kind=="probe") | {step, waited_ms, role, rect, rect_ok, markers, error, value_AXEnhancedUserInterface, value_AXManualAccessibility, nodes}' "$OUT/chrome-probe.json" | cut -c1-260
  chrome_state chrome-accessibility-after
  if jq -e 'select(.rect_ok==true)' "$OUT/chrome-probe.json" >/dev/null 2>&1; then
    say "Chrome gave a rectangle after: $(jq -r 'select(.rect_ok==true) | .step' "$OUT/chrome-probe.json" | head -n 1)"
  else
    say "Chrome gave no rectangle after any of the experiments"
  fi
  kill "$CPID" 2>/dev/null
else
  say "skipped: no Chrome on this image"
fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Notes (a native rich text view)"
M=$(mark)
with_timeout 30 open -a Notes
sleep 5
dismiss_dialogs
osa -e 'tell application "Notes" to activate' >/dev/null
sleep 1
say "Notes: Continue: $(click_named Notes Continue)"
sleep 2
dismiss_dialogs
osa -e 'tell application "Notes" to make new note' >"$OUT/notes-new.txt"
cat "$OUT/notes-new.txt"
osa -e 'tell application "Notes" to activate' >/dev/null
sleep 2
# "Turn On iCloud" sheet (a sheet of the window on macOS 15, another kind of window on 26): Cancel by name, else Escape.
say "Notes: Cancel: $(click_named Notes Cancel)"
sleep 1
pic notes-after-cancel
osa -e 'tell application "System Events" to keystroke "n" using command down' >/dev/null
sleep 2
pic notes-before
type_text "A title"
press 36
sleep 0.5
M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
  ok "grey text shows in Notes"
  sleep 0.7
  pic notes-grey
  zoom notes-grey
  baseline notes-grey
  press 48
  sleep 1.5
  NOTE="$(osa -e 'tell application "Notes" to get plaintext of note 1' | tr '\n' '|')"
  if echo "$NOTE" | grep -q "any questions"; then ok "Tab took the word in Notes ($NOTE)"; else fail "Tab in Notes: the note reads '$NOTE'"; fi
else
  fail "no grey text in Notes" "focus lines: $(since "$M" | jq -c 'select(.kind=="focus")' | tail -n 2 | tr '\n' ' ')"
  pic notes-nothing
fi
osa -e 'tell application "Notes" to quit' >/dev/null 2>&1

# ---------------------------------------------------------------------------------------------------------------------------------
say "== end"
kill "$HPID" 2>/dev/null
sleep 1
HPID=""
[ -s "$OUT/dialogs.log" ] && { say "dialogs dismissed:"; cat "$OUT/dialogs.log"; }
say "== times (ms, from the harness's log)"
jq -s '
  def stats: if length == 0 then null else sort | {n: length, median: .[(length/2|floor)], p95: .[((length*0.95)|floor)], max: .[length-1]} end;
  {
    read_ms: ([.[] | select(.kind=="read" and .path != "failed" and .ms != null) | .ms] | stats),
    keystroke_to_grey_ms: ([ reduce .[] as $l ({p: null, d: []};
        if ($l.kind=="event" and $l.event=="Changed") then .p = $l.t
        elif ($l.kind=="tap_show" and $l.yes == true and $l.grey == true and .p != null) then (if ($l.t - .p) < 1500 then .d += [$l.t - .p] else . end) | .p = null
        else . end) | .d[] ] | stats)
  }' "$LOG" 2>&1 | tee "$OUT/times.json"
say "kinds in the harness log:"
jq -r '.kind' "$LOG" 2>/dev/null | sort | uniq -c | sort -rn | head -n 30
say "$CHECKS checks, $FAILED failed"
[ "$FAILED" -eq 0 ]
