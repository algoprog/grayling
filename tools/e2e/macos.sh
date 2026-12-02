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
# E2E_SKIP=cost,firefox,probe leaves those phases out (a quicker run for work on the rest).
skip() { case ",${E2E_SKIP:-}," in *",$1,"*) return 0 ;; esac; return 1; }
RUN_SECONDS="${E2E_SECONDS:-3600}"
mkdir -p "$OUT/pics" "$OUT/data" "$OUT/pages"
LOG="$OUT/harness.log"
ERR="$OUT/harness.err"
: >"$LOG"
FAILED=0
CHECKS=0
HPID=""

source "$ROOT/tools/e2e/macos-lib.sh"
source "$ROOT/tools/e2e/macos-around.sh"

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
if ! (cd "$ROOT" && cargo build -p grayling-macos --example macos-harness 2>&1 | tail -n 5); then
  say "failed: the harness did not build"
  exit 1
fi
HARNESS="$OUT/harness"
cp "$ROOT/target/debug/examples/macos-harness" "$HARNESS" 2>/dev/null || cp "${CARGO_TARGET_DIR:-$ROOT/target}/debug/examples/macos-harness" "$HARNESS" || { say "failed: no harness binary"; exit 1; }
chmod +x "$HARNESS"
HARNESS="$(cd "$OUT" && pwd)/harness"
say "harness: $HARNESS"

# ---------------------------------------------------------------------------------------------------------------------------------
say "== permissions (TCC)"
if [ "${GRAYLING_E2E_NO_TCC:-}" = "1" ]; then
  say "GRAYLING_E2E_NO_TCC=1: the permissions are not touched; grant Accessibility to $HARNESS and to osascript by hand"
else
  setup_tcc "$HARNESS"
fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== start the harness"
prepare_defaults

GRAYLING_E2E=1 "$HARNESS" --seconds "$RUN_SECONDS" --data "$OUT/data" --ready "$OUT/ready" --no-caret-file "$OUT/no-caret" --no-around-file "$OUT/no-around" --fonts "$ROOT/apps/desktop/src-tauri/fonts" >"$LOG" 2>"$ERR" &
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

# ---------------------------------------------------------------------------------------------------------------------------------
say "== hotkeys"
for k in tab right escape ctrl+space; do
  if jq -e --arg k "$k" 'select(.kind=="armed") | select((.keys // "") | split(",") | index($k) != null)' "$LOG" >/dev/null 2>&1; then ok "RegisterEventHotKey accepted $k without modifiers (Ctrl for ctrl+space)"; fi
done
REFUSED="$(jq -c 'select(.kind=="hotkey_refused")' "$LOG" | head -n 4 | tr '\n' ' ')"
if [ -z "$REFUSED" ]; then ok "no hotkey was refused"; else fail "RegisterEventHotKey refused a key" "$REFUSED"; fi
jq -c 'select(.kind=="armed")' "$LOG" | head -n 3 | sed 's/^/        /'

# ---------------------------------------------------------------------------------------------------------------------------------
# Fonts: the grey text in the font, at the size and on the baseline of the page's text. A textarea and a contenteditable in "Slack-Lato" (an @font-face
# of Lato under another name, as Slack has it) and in Georgia, 15px/22px; a line and " how to m" are typed until "ake the" shows, a picture is taken and measured
# (tools/e2e/fontmetrics.py), and what the system read of the font is said. Safari, then Chrome at 100% and at 125% page zoom.
# E2E_ONLY=fonts runs this phase alone.
fonts_try() { # LABEL OPENER PAGE [TAG] [EXPECTED-FONT-REGEX] [EXPECTED-SIZE]
  local label="$1" opener="$2" pg="$3" tag="${4:-}" want="${5:-}" size="${6:-15}" name M fr gf got ms
  name="fonts-$label-$pg$tag"
  $opener "$pg"
  M=$(mark)
  # (A line of digits and words whose width tells the page's font from the other kinds and from the system's: "how to m" alone is too short to.)
  type_text "Call 555-0123 or 555-0199 before 10:30 on 21 May"
  type_text " how to m"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
    sleep 0.8
    pic "$name"
    zoom "$name"
    fr="$(since "$M" | jq -c 'select(.kind=="font_read")' | tail -n 1)"
    gf="$(since "$M" | jq -c 'select(.kind=="grey_frame")' | tail -n 1)"
    say "$name: font_read: $fr"
    say "$name: grey_frame: $gf"
    ms="$(since "$M" | jq -c 'select(.kind=="font_cost") | .ms' | tr '\n' ' ' | head -c 300)"
    say "$name: font_cost ms: $ms"
    say "$name: font_chosen: $(since "$M" | jq -c 'select(.kind=="font_chosen")' | tail -n 1)"
    say "$name: font_widths: $(since "$M" | jq -c 'select(.kind=="font_widths")' | tail -n 2 | tr '\n' ' ')"
    got="$(echo "$gf" | jq -r '.font')"
    if [ -n "$want" ]; then
      if echo "$got" | grep -Eqi "$want"; then ok "$name: the grey text is in $got"; else fail "$name: the grey text is in '$got', wanted $want" "$gf"; fi
    fi
    if echo "$gf" | jq -e --argjson s "$size" '(.font_size - $s) | fabs < 0.8' >/dev/null 2>&1; then ok "$name: size $(echo "$gf" | jq -r .font_size)"; else fail "$name: the size is $(echo "$gf" | jq -r .font_size), wanted $size" "$fr"; fi
    fontmetrics "$name"
  else
    fail "$name: no grey text" "$(since "$M" | jq -c 'select(.kind=="caret_none" or .kind=="font_read" or .kind=="tap_show")' | tail -n 3 | tr '\n' ' ')"
    pic "$name-nothing"
  fi
}
# Two lines typed into a contenteditable, the second only a few letters (the width of so little text says nothing about the font alone): the font of the
# grey text from the first letters. HOW is what is looked for: "named" (the font a web app's title leads to: the grey text is in $4 from the first letter of
# the line) or "width" (found by the width of the text across the two lines: a font_widths line of 2 lines that picked $4).
fonts_lines_try() { # LABEL OPENER PAGE EXPECTED-FONT-REGEX EXPECTED-SIZE LINE1 LINE2 HOW
  local label="$1" opener="$2" pg="$3" want="$4" size="$5" l1="$6" l2="$7" how="$8" name M fr gf got n
  name="fonts-$label-$pg"
  $opener "$pg"
  type_text "$l1"
  press 36
  sleep 0.6
  M=$(mark)
  type_text "$l2"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
    sleep 0.8
    pic "$name"
    zoom "$name"
    fr="$(since "$M" | jq -c 'select(.kind=="font_read")' | tail -n 1)"
    gf="$(since "$M" | jq -c 'select(.kind=="grey_frame")' | tail -n 1)"
    say "$name: font_read: $fr"
    say "$name: grey_frame: $gf"
    say "$name: font_chosen: $(since "$M" | jq -c 'select(.kind=="font_chosen")' | head -n 3 | tr '\n' ' ')"
    say "$name: font_widths: $(since "$M" | jq -c 'select(.kind=="font_widths")' | head -n 4 | tr '\n' ' ')"
    say "$name: font_lines: $(since "$M" | jq -c 'select(.kind=="font_lines")' | head -n 8 | tr '\n' ' ')"
    got="$(echo "$gf" | jq -r '.font')"
    if echo "$got" | grep -Eqi "$want"; then ok "$name: the grey text is in $got"; else fail "$name: the grey text is in '$got', wanted $want" "$gf"; fi
    if echo "$gf" | jq -e --argjson s "$size" '(.font_size - $s) | fabs < 0.8' >/dev/null 2>&1; then ok "$name: size $(echo "$gf" | jq -r .font_size)"; else fail "$name: the size is $(echo "$gf" | jq -r .font_size), wanted $size" "$fr"; fi
    if [ "$how" = "named" ]; then
      n="$(count_since "$M" ".kind==\"font_chosen\" and .how==\"named\" and (.resolved|test(\"$want\";\"i\"))")"
      if [ "${n:-0}" -gt 0 ]; then ok "$name: the font came from the window's title, not from the text's width"; else fail "$name: the font was not found by name" "$(since "$M" | jq -c 'select(.kind=="font_chosen")' | head -n 2 | tr '\n' ' ')"; fi
    else
      n="$(count_since "$M" ".kind==\"font_widths\" and .lines>=2")"
      if [ "${n:-0}" -gt 0 ]; then ok "$name: the width of the text across 2 lines was measured ($n times; picked: $(since "$M" | jq -r 'select(.kind=="font_widths" and .lines>=2) | .picked' | sort | uniq -c | tr '\n' ' '))"; else fail "$name: the width across the lines was not measured" "$(since "$M" | jq -c 'select(.kind=="font_widths")' | head -n 3 | tr '\n' ' ')"; fi
    fi
  else
    fail "$name: no grey text" "$(since "$M" | jq -c 'select(.kind=="caret_none" or .kind=="font_read" or .kind=="tap_show")' | tail -n 3 | tr '\n' ' ')"
    pic "$name-nothing"
  fi
}
fonts_phase() {
  say "== Fonts"
  local pg M i
  fonts_safari_open() { # page
    osa -e 'on run argv' -e 'tell application "Safari"' -e 'activate' -e 'if (count of windows) = 0 then make new document' -e 'set URL of front document to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
    sleep 3
    osa -e 'tell application "Safari" to activate' >/dev/null
    sleep 1
  }
  with_timeout 30 open -a Safari
  sleep 4
  dismiss_dialogs
  fonts_try Safari fonts_safari_open lato-ta "" 'Lato'
  fonts_try Safari fonts_safari_open lato-ce "" 'Lato'
  fonts_try Safari fonts_safari_open georgia-ta "" 'Georgia'
  fonts_try Safari fonts_safari_open georgia-ce "" 'Georgia'
  osa -e 'tell application "Safari" to quit' >/dev/null 2>&1
  local CH="/Applications/Google Chrome.app"
  if [ -d "$CH" ]; then
    mkdir -p "$OUT/chrome-profile-fonts"
    "$CH/Contents/MacOS/Google Chrome" --user-data-dir="$OUT/chrome-profile-fonts" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen --force-renderer-accessibility about:blank >"$OUT/chrome-fonts.log" 2>&1 &
    FCPID=$!
    sleep 6
    dismiss_dialogs
    fonts_chrome_open() { # page: loaded again until the harness sees a text box of the page with the focus
      for i in 1 2 3 4; do
        M=$(mark)
        osa -e 'on run argv' -e 'tell application "Google Chrome"' -e 'activate' -e 'if (count of windows) = 0 then make new window' -e 'set URL of active tab of front window to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
        sleep 3
        press 53
        if wait_for "$M" ".kind==\"focus\" and .pid==$FCPID and .text_box!=\"other\" and .role!=\"AXTextField\"" 10; then return 0; fi
      done
      say "note: Chrome never showed the page's text box as the focus"
    }
    for pg in lato-ta lato-ce georgia-ta georgia-ce; do
      # (Chrome names no family: the font is found from the width of the line's text.)
      fonts_try Chrome fonts_chrome_open "$pg" "" "${pg%%-*}" 15
    done
    # 125% page zoom (Cmd-+ twice: 110%, 125%): the size drawn is 15 x 1.25.
    fonts_chrome_open lato-ta
    osa -e 'tell application "System Events" to key code 24 using command down' >/dev/null
    sleep 0.5
    osa -e 'tell application "System Events" to key code 24 using command down' >/dev/null
    sleep 1
    fonts_try Chrome fonts_chrome_open lato-ta -z125 Lato 18.75
    fonts_try Chrome fonts_chrome_open georgia-ta -z125 Georgia 18.75
    osa -e 'tell application "System Events" to key code 29 using command down' >/dev/null
    sleep 1
    # Web apps by the window's title: Gmail's compose box in Arial from the first letter of a line ("Hi," then "m": 4 letters in all); a line of words and the first letters of one on the next, in Georgia.
    fonts_lines_try Chrome fonts_chrome_open gmail 'Arial' 13.333 'Hi,' 'm' named
    fonts_lines_try Chrome fonts_chrome_open lines-georgia 'Georgia|SystemUI|SFNS|SFPro|SF Pro' 15 'Please let me know if you have any' 'ques' width
    osa -e 'tell application "Google Chrome" to quit' >/dev/null 2>&1
    kill "$FCPID" 2>/dev/null
  else
    say "skipped: no Chrome on this image"
  fi
}

if [ "${E2E_ONLY:-}" = "fonts" ] || [ "${E2E_ONLY:-}" = "around" ]; then
  make_pages
  serve_pages
  if [ "${E2E_ONLY:-}" = "fonts" ]; then fonts_phase; else around_phase; fi
  say "== end"
  kill "$HPID" 2>/dev/null
  HPID=""
  say "$CHECKS checks, $FAILED failed"
  [ "$FAILED" -eq 0 ]
  exit $?
fi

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
if [ "$GOT" = "Please let me know if you have any questions " ]; then ok "Tab took the word and put a space after it: the document reads '…any questions '"; else fail "after Tab the document reads: '$GOT'" "wanted: 'Please let me know if you have any questions '"; fi
if wait_for "$M" '.kind=="hotkey" and .key=="tab"' 1; then ok "the Tab hotkey fired"; else fail "the Tab hotkey did not fire" "hotkey_refused: $(jq -c 'select(.kind=="hotkey_refused")' "$LOG" | tail -n 1)"; fi
pic textedit-after-tab

# -- the space Tab added is taken back when punctuation is typed next ('questions ,' becomes 'questions,'); Backspace then leaves 'questions'
M=$(mark)
type_text ","
sleep 2
GOT="$(doc)"
if [ "$GOT" = "Please let me know if you have any questions," ]; then ok "a comma typed after the space Tab added took it back: the document reads '…questions,'"; else fail "after the comma the document reads: '$GOT'" "wanted: 'Please let me know if you have any questions,'"; fi
press 51
sleep 1
GOT="$(doc)"
if [ "$GOT" = "Please let me know if you have any questions" ]; then ok "Backspace removed the comma (the text is '…questions' again)"; else fail "after Backspace the document reads: '$GOT'" "wanted: 'Please let me know if you have any questions'"; fi

# -- a word typed wrong: chip, Tab
M=$(mark)
type_slow " I definately "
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
type_slow "teh "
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
type_slow "I definately think so "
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

# -- the setting "Space after a word Tab takes" off: Tab puts in the word and nothing after it (the harness looks at desktop.json every second)
echo '{"space_after": false}' >"$OUT/data/desktop.json"
sleep 2.5
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
osa -e 'tell application "TextEdit" to activate' >/dev/null
sleep 1.5
M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
  press 48
  sleep 1.5
  GOT="$(doc)"
  if [ "$GOT" = "Please let me know if you have any questions" ]; then ok "with the setting off Tab puts in no space: the document reads '…questions'"; else fail "with the space setting off Tab gave: '$GOT'" "wanted: 'Please let me know if you have any questions'"; fi
else
  fail "no grey text with the space setting off" "the doc reads: $(doc)"
fi
rm -f "$OUT/data/desktop.json"
sleep 2.5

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
type_slow "I definately "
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

# -- a box whose caret cannot be found (the harness drops it while $OUT/no-caret exists): the suggestion is a chip at the box, just under its
# bottom-left corner, and Tab and the fix work as ever
touch "$OUT/no-caret"
osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
osa -e 'tell application "TextEdit" to activate' >/dev/null
sleep 1.5
M=$(mark)
type_text "Please let me know if you have any ques"
if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true and .caret==null and .bounds!=null' 8; then
  ok "with no caret the suggestion shows (as a chip at the box)"
  sleep 0.7
  pic textedit-box-chip
  zoom textedit-box-chip
  CF="$(jq -c 'select(.kind=="chip_frame" and .anchor=="box")' "$LOG" | tail -n 1)"
  say "chip at the box: $CF"
  if echo "$CF" | jq -e '.frame[1] > (.target[1] + .target[3] - 2)' >/dev/null 2>&1; then ok "the chip is just under the box's bottom edge (AX y grows downward)"; else fail "the chip is not under the box" "$CF"; fi
  if echo "$CF" | jq -e '(.frame[0] - .target[0]) | fabs < 2' >/dev/null 2>&1; then ok "the chip is at the box's left edge"; else fail "the chip is not at the box's left edge" "$CF"; fi
  if wait_for "$M" '.kind=="tap_arm" and (.keys|index("Tab"))!=null' 3; then ok "Tab is held while the chip at the box shows"; else fail "Tab is not held for the chip at the box"; fi
  press 48
  sleep 1.5
  GOT="$(doc)"
  if [ "$GOT" = "Please let me know if you have any questions " ]; then ok "Tab took the word (and put a space after it) from the chip at the box"; else fail "after Tab on the chip at the box the document reads: '$GOT'"; fi
else
  fail "with no caret nothing shows" "$(since "$M" | jq -c 'select(.kind=="tap_show")' | tail -n 2 | tr '\n' ' ')"
fi
# (A fix is shown once per word and place in a session: a word of its own for each place that shows it.)
M=$(mark)
type_slow "I seperate "
if wait_for "$M" '.kind=="tap_show" and .chip==true and .caret==null' 8; then
  ok "with no caret the typo chip shows at the box"
  sleep 0.7
  pic textedit-box-typo
  zoom textedit-box-typo
  press 48
  sleep 1.5
  GOT="$(doc)"
  if [ "$GOT" = "Please let me know if you have any questions I separate " ]; then ok "Tab put the fix in from the chip at the box"; else fail "after the fix from the chip at the box the document reads: '$GOT'"; fi
else
  fail "with no caret no typo chip" "$(since "$M" | jq -c 'select(.kind=="brain" or .kind=="tap_show")' | tail -n 6 | tr '\n' ' ')"
fi
rm -f "$OUT/no-caret"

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

# -- a screen reader runs (docs/accessibility.md): nothing shows and Tab stays Tab; with "Suggest while a screen reader is on" it shows, and is
# spoken. The sign is the preference that NSWorkspace's isVoiceOverEnabled reads (com.apple.universalaccess voiceOverOnOffKey); VoiceOver itself
# is not started (a runner has no one to hear it). Where the preference does not take, the script says so and tests what it can (docs/notes-macos.md).
say "-- a screen reader"
M=$(mark)
if wait_for "$M" '.kind=="voice_over"' 3 || jq -e 'select(.kind=="voice_over")' "$LOG" >/dev/null 2>&1; then ok "the app looks at VoiceOver (isVoiceOverEnabled) and says what it found"; else fail "no look at VoiceOver was reported"; fi
defaults write com.apple.universalaccess voiceOverOnOffKey -bool true 2>"$OUT/voiceover-write.txt"
if wait_for "$M" '.kind=="voice_over" and .running==true' 8; then
  ok "VoiceOver's sign (voiceOverOnOffKey) is seen by isVoiceOverEnabled"
  osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
  osa -e 'tell application "TextEdit" to activate' >/dev/null
  sleep 3
  M=$(mark)
  type_text "Please let me know if you have any ques"
  sleep 3
  if [ "$(count_since "$M" '.kind=="tap_show" and .yes==true')" = "0" ]; then ok "VoiceOver's sign is set: nothing shows"; else fail "something showed while VoiceOver's sign was set"; fi
  LASTARM="$(jq -c 'select(.kind=="tap_arm")' "$LOG" | tail -n 1)"
  if echo "$LASTARM" | jq -e '.keys|length==0' >/dev/null 2>&1; then ok "and no key is held"; else fail "a key is held while VoiceOver's sign is set" "$LASTARM"; fi
  press 48
  sleep 1
  GOT="$(doc)"
  if [ "$GOT" = "Please let me know if you have any ques$(printf '\t')" ]; then ok "and Tab stays Tab (the program got a tab character)"; else fail "with VoiceOver's sign set Tab gave: '$(printf '%s' "$GOT" | od -c | head -n 2 | tr '\n' ' ')'"; fi
  # The person allows suggestions with a screen reader (the harness looks at desktop.json every second).
  echo '{"with_screen_reader": true}' >"$OUT/data/desktop.json"
  sleep 2.5
  osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
  sleep 1
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then ok "VoiceOver's sign is set and the setting is on: grey text shows"; else fail "no grey text with VoiceOver's sign set and the setting on" "the doc reads: $(doc)"; fi
  if wait_for "$M" '.kind=="announce"' 4; then ok "and the suggestion is told to VoiceOver (an announcement was posted)"; else fail "no announcement was posted for the suggestion"; fi
  press 53
  rm -f "$OUT/data/desktop.json"
else
  say "skipped: the preference did not make isVoiceOverEnabled true on this computer ($(cat "$OUT/voiceover-write.txt" 2>/dev/null | head -c 200)); the harness only said: $(jq -c 'select(.kind=="voice_over")' "$LOG" | tail -n 1)"
  # What can be tested: with the setting on and no screen reader, nothing changes (it shows, and nothing is announced).
  echo '{"with_screen_reader": true}' >"$OUT/data/desktop.json"
  sleep 2.5
  osa -e 'tell application "TextEdit" to set text of front document to ""' >/dev/null
  sleep 1
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then ok "with the setting on and no screen reader, grey text shows as ever"; else fail "no grey text with the setting on"; fi
  sleep 2
  if [ "$(count_since "$M" '.kind=="announce"')" = "0" ]; then ok "and nothing is announced (no screen reader runs)"; else fail "an announcement was posted with no screen reader"; fi
  press 53
  rm -f "$OUT/data/desktop.json"
fi
M=$(mark)
defaults delete com.apple.universalaccess voiceOverOnOffKey >/dev/null 2>&1
# The sign is looked at once a second and the loop asks every 2 s: wait until the app saw it go, and a little more.
wait_for "$M" '.kind=="voice_over" and .running==false' 8 >/dev/null 2>&1
sleep 4

# ---------------------------------------------------------------------------------------------------------------------------------
# An input method that composes (Japanese, Chinese, Korean) is the input source: nothing may show, no key may be held and Tab stays the input
# method's. Its Roman mode, a plain layout and a layout with dead keys leave everything as it is.
say "== input methods (TextEdit)"
IMEJ="$(input_source list)"
ORIG_SOURCE="$(echo "$IMEJ" | jq -r '.current.id // empty')"
say "the input source now: $(echo "$IMEJ" | jq -c '.current')"
say "installed input sources of interest: $(echo "$IMEJ" | jq -c '[.installed[]? | select(.[0] | test("Kotoeri|SCIM|Korean|Hangul|Pinyin|USInternational|keylayout[.]US$"))]' | head -c 1800)"
KOTOERI=com.apple.inputmethod.Kotoeri.RomajiTyping
HIRA="$(echo "$IMEJ" | jq -r '[.installed[]? | .[0] | select(test("Kotoeri[.]RomajiTyping[.]Japanese$"))][0] // empty')"
ROMAN="$(echo "$IMEJ" | jq -r '[.installed[]? | .[0] | select(test("Kotoeri[.]RomajiTyping[.]Roman$"))][0] // empty')"
USINT="$(echo "$IMEJ" | jq -r '[.installed[]? | .[0] | select(test("USInternational-PC$"))][0] // empty')"
[ -n "$ORIG_SOURCE" ] || ORIG_SOURCE=com.apple.keylayout.US
say "Hiragana mode: ${HIRA:-none}; Roman mode: ${ROMAN:-none}; U.S. International: ${USINT:-none}; the source to go back to: $ORIG_SOURCE"
text_fresh() { # an empty document with TextEdit in front
  osa -e 'tell application "TextEdit"' -e 'activate' -e 'if (count of documents) = 0 then make new document' -e 'set text of front document to ""' -e 'end tell' >/dev/null
  sleep 1.5
}
if [ -n "$HIRA" ]; then
  text_fresh
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
    ok "input methods: with the plain layout grey text shows (the starting point)"
    M=$(mark)
    R="$(input_source enable "$KOTOERI")"; say "enable the Japanese input method: $(echo "$R" | jq -c '[.result, .current]')"
    R="$(input_source select "$HIRA")"; say "select Hiragana: $(echo "$R" | jq -c '[.result, .current]')"
    if echo "$R" | jq -e '.current.composes==true' >/dev/null 2>&1; then
      ok "Hiragana is the input source (kind $(echo "$R" | jq -r .current.kind), not ASCII-capable)"
      if wait_for "$M" '.kind=="input_source" and .composes==true' 5; then ok "the app saw the input source change (the notification)"; else fail "the app did not see the input source change" "$(since "$M" | jq -c 'select(.kind=="input_source")' | tail -n 2)"; fi
      if wait_for "$M" '.kind=="tap_show" and .yes==false' 5; then ok "the grey text went away when the composing input method was selected"; else fail "the grey text stayed after Hiragana was selected" "$(since "$M" | jq -c 'select(.kind=="tap_show")' | tail -n 2 | tr '\n' ' ')"; fi
      sleep 1.5
      LASTARM="$(jq -c 'select(.kind=="tap_arm")' "$LOG" | tail -n 1)"
      if echo "$LASTARM" | jq -e '.keys|length==0' >/dev/null 2>&1; then ok "no key is held while a composing input method is selected"; else fail "keys are held with Hiragana selected" "$LASTARM"; fi
      say "reads with Hiragana: $(marked_seen "$M")"
      M=$(mark)
      press 48
      sleep 1
      if [ "$(count_since "$M" '.kind=="hotkey"')" = "0" ]; then ok "Tab with Hiragana selected is not taken (no hotkey fired)"; else fail "a hotkey fired with Hiragana selected"; fi
      GOT="$(doc)"
      if echo "$GOT" | grep -q "questions"; then fail "Tab put a suggestion in with Hiragana selected: '$GOT'"; else ok "and the document has no completion"; fi
      # Typing with the input method: the box holds marked text (kana). Nothing may show; what the program publishes is measured.
      text_fresh
      M=$(mark)
      ime_ka
      sleep 2.5
      say "TextEdit, Hiragana, after 'ka': $(marked_seen "$M"); the document reads '$(doc)'"
      pic textedit-hiragana
      if [ "$(count_since "$M" '.kind=="tap_show" and .yes==true')" = "0" ]; then ok "nothing showed while typing with Hiragana"; else fail "something showed while typing with Hiragana"; fi
      press 36
      sleep 0.5
      # Its Roman mode is ASCII-capable: it shows again.
      if [ -n "$ROMAN" ]; then
        M=$(mark)
        R="$(input_source enable "$ROMAN")"
        say "select Roman: $(echo "$R" | jq -c '[.result, .current]')"
        wait_for "$M" '.kind=="input_source" and .composes==false' 5 >/dev/null
        text_fresh
        M=$(mark)
        type_text "Please let me know if you have any ques"
        if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then ok "with the Japanese input method's Roman mode grey text shows again"; else fail "nothing showed in the Roman mode" "$(since "$M" | jq -c 'select(.kind=="read")' | tail -n 1)"; fi
      else
        say "skipped: no Roman mode of the Japanese input method on this computer"
      fi
      M=$(mark)
      R="$(input_source select "$ORIG_SOURCE")"
      say "back to $ORIG_SOURCE: $(echo "$R" | jq -c '[.result, .current]')"
      wait_for "$M" '.kind=="input_source" and .composes==false' 5 >/dev/null
      text_fresh
      M=$(mark)
      type_text "Please let me know if you have any ques"
      if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then ok "after U.S. is selected again grey text shows"; else fail "nothing showed after the U.S. layout was selected again"; fi
    else
      say "skipped: Hiragana could not be made the input source here ($R)"
    fi
  else
    fail "input methods: no grey text to start with"
  fi
else
  say "skipped: this computer has no Japanese input method to select ($(echo "$IMEJ" | jq -c '.installed | length'))"
fi
input_source select "$ORIG_SOURCE" >/dev/null
# A layout with dead keys: ´ then e is é, and the layout does not count as composing.
if [ -n "$USINT" ]; then
  R="$(input_source enable "$USINT")"
  say "U.S. International: $(echo "$R" | jq -c '[.result, .current]')"
  if echo "$R" | jq -e '.current.kind=="layout"' >/dev/null 2>&1; then
    text_fresh
    M=$(mark)
    type_text "Please let me know if you have any ques"
    if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then ok "with U.S. International (dead keys) grey text shows"; else fail "nothing showed with U.S. International"; fi
    if [ "$(count_since "$M" '.kind=="read" and .method_composes==true')" = "0" ]; then ok "a layout with dead keys is not a composing input source"; else fail "the loop took U.S. International as composing"; fi
    press 53
    sleep 0.5
    text_fresh
    osa -e 'tell application "System Events"' -e 'keystroke "q"' -e 'keystroke "'"'"'"' -e 'delay 0.3' -e 'keystroke "e"' -e 'end tell' >/dev/null
    sleep 1
    GOT="$(doc)"
    if [ "$GOT" = "qé" ]; then ok "the dead key (acute, then e) gave é"; else say "the dead key gave '$GOT' (wanted qé; System Events may not send dead keys as a person's keyboard does)"; fi
    # The dead key left pending: the box holds the accent as marked text. A suggestion shown meanwhile would take the key that finishes it.
    text_fresh
    type_text "Please let me know if you have any ques"
    wait_for "$(mark)" '.kind=="tap_show" and .yes==true' 1 >/dev/null 2>&1
    M=$(mark)
    osa -e 'tell application "System Events" to keystroke "'"'"'"' >/dev/null
    sleep 2.5
    say "TextEdit, a pending dead key: $(marked_seen "$M"); the document reads '$(doc)'"
    pic textedit-dead-key
    osa -e 'tell application "System Events" to keystroke "e"' >/dev/null
    sleep 1
    say "TextEdit, after the letter: the document reads '$(doc)'"
  else
    say "skipped: U.S. International could not be made the input source ($R)"
  fi
  input_source select "$ORIG_SOURCE" >/dev/null
fi
# Press and hold: the accent menu of the key held (i) opens over the text of "quest" + i, which has a rest of the word ("ons") to suggest. The menu is a
# window of TextEdit at the dock level; Esc, Tab and the arrows are its own while it is open: nothing may show, no key may be held, and neither Esc nor
# Tab may be taken.
menu_windows() { # JSON of the windows that the hold printed, those of TextEdit above layer 0 and wider than 150 points
  jq -c '[.[]? | select(.[0]=="TextEdit" and .[1] > 0 and .[2] > 150)]' 2>/dev/null
}
for KEYNAME in Esc Tab; do
  text_fresh
  M=$(mark)
  type_text "Please let me know if you have any quest"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 8; then
    M=$(mark)
    hold_key 34 3 >"$OUT/hold.txt" &
    HOLD=$!
    sleep 2.3
    pic "textedit-accent-menu-$KEYNAME"
    wait "$HOLD"
    sleep 0.5
    MENU="$(menu_windows <"$OUT/hold.txt")"
    LASTSHOW="$(since "$M" | jq -c 'select(.kind=="tap_show") | [.yes,.chip]' | tail -n 1)"
    LASTARM="$(jq -c 'select(.kind=="tap_arm")' "$LOG" | tail -n 1)"
    say "accent menu ($KEYNAME): menu windows at the end of the hold: $MENU; the last show: ${LASTSHOW:-none}; the document reads '$(doc)'; held keys: $LASTARM; reads with the menu: $(count_since "$M" '.kind=="read" and .accent_menu==true')"
    if [ "$MENU" = "[]" ] || [ -z "$MENU" ]; then
      say "skipped: no accent menu was seen on the screen (press-and-hold is off here?)"
    else
      if [ "$(count_since "$M" '.kind=="read" and .accent_menu==true')" != "0" ]; then ok "the accent menu ($KEYNAME case) was seen as open"; else fail "the accent menu was not seen" "$MENU"; fi
      if [ "$LASTSHOW" = "[false,false]" ]; then ok "nothing shows while the accent menu is open"; else fail "grey text shows while the accent menu is open: $LASTSHOW"; fi
      if echo "$LASTARM" | jq -e '.keys|length==0' >/dev/null 2>&1; then ok "no key is held while the accent menu is open"; else fail "keys are held while the accent menu is open" "$LASTARM"; fi
    fi
    M=$(mark)
    if [ "$KEYNAME" = Esc ]; then press 53; else press 48; fi
    sleep 1
    pic "textedit-accent-after-$KEYNAME"
    say "after $KEYNAME: the windows of TextEdit above layer 0: $(windows_now | menu_windows); the document reads '$(doc)'"
    if [ "$(count_since "$M" '.kind=="hotkey"')" = "0" ]; then ok "$KEYNAME with the accent menu open was not taken"; else fail "$KEYNAME was taken while the accent menu was open"; fi
    press 53
  else
    say "accent menu ($KEYNAME): no grey text to start with"
  fi
done
osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Safari"
make_pages
serve_pages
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
  if [ "$T" = "v:Please let me know if you have any questions_" ]; then ok "Tab took the word in the Safari textarea"; else fail "the Safari textarea reads: '$T'" "wanted 'v:Please let me know if you have any questions_'"; fi
else
  fail "no grey text in the Safari textarea" "the page title says: $(title)"
  pic safari-textarea-nothing
fi

safari_open textarea
osa -e 'tell application "Safari" to activate' >/dev/null
sleep 1
ime_measure Safari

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
  if [ "$T" = "v:Please let me know if you have any questions_" ]; then ok "Tab took the word in the Safari contenteditable"; else fail "the Safari contenteditable reads: '$T'" "wanted 'v:Please let me know if you have any questions_'"; fi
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
      # The switch of Chrome's pages is put on only once the person has typed or clicked in it (not merely switched to it): a harmless Esc.
      press 53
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
    if [ "$T" = "v:Please let me know if you have any questions_" ]; then ok "Tab took the word in the Chrome textarea"; else fail "the Chrome textarea reads: '$T'" "wanted 'v:Please let me know if you have any questions_'"; fi
  else
    fail "no grey text in the Chrome textarea" "the page title says: $(ctitle)"
    pic chrome-textarea-nothing
  fi
  chrome_ready textarea
  ime_measure Chrome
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
    if [ "$T" = "v:Please let me know if you have any questions_" ]; then ok "Tab took the word in the Chrome contenteditable"; else fail "the Chrome contenteditable reads: '$T'" "wanted 'v:Please let me know if you have any questions_'"; fi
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
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
    ok "a suggestion shows in Chrome without the flag (textarea): $(since "$M" | jq -r 'select(.kind=="tap_show" and .yes==true and .grey==true) | if .caret==null then "a chip at the box" else "grey text at the caret" end' | head -n 1)"
    sleep 0.7
    pic chrome-plain-chip
    zoom chrome-plain-chip
    say "chip: $(jq -c 'select(.kind=="chip_frame")' "$LOG" | tail -n 1)"
    if wait_for "$M" '.kind=="tap_arm" and (.keys|index("Tab"))!=null' 3; then ok "Tab is armed while it shows"; else fail "Tab was not armed in Chrome without the flag"; fi
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:Please let me know if you have any questions_" ]; then ok "Tab inserted the word in Chrome without the flag (textarea)"; else fail "Chrome without the flag: the textarea reads '$T'" "wanted 'v:Please let me know if you have any questions_'"; fi
  else
    fail "no chip in Chrome without the flag (textarea)" "$(since "$M" | jq -c 'select(.kind=="caret_none" or .kind=="tap_show")' | tail -n 3 | tr '\n' ' ')"
    pic chrome-plain-nothing
  fi
  chrome_ready editable
  M=$(mark)
  type_text "Please let me know if you have any ques"
  if wait_for "$M" '.kind=="tap_show" and .yes==true and .grey==true' 10; then
    ok "a suggestion shows in Chrome without the flag (contenteditable)"
    sleep 0.7
    pic chrome-plain-chip-editable
    press 48
    sleep 2
    T="$(ctitle)"
    if [ "$T" = "v:Please let me know if you have any questions_" ]; then ok "Tab inserted the word in Chrome without the flag (contenteditable)"; else fail "Chrome without the flag: the contenteditable reads '$T'" "wanted 'v:Please let me know if you have any questions_'"; fi
  else
    fail "no chip in Chrome without the flag (contenteditable)" "$(since "$M" | jq -c 'select(.kind=="caret_none" or .kind=="tap_show")' | tail -n 3 | tr '\n' ' ')"
    pic chrome-plain-nothing-editable
  fi
  # A word typed wrong, whose rectangle there is none of: the chip of the fix, at the box.
  chrome_ready textarea
  M=$(mark)
  type_slow "I recieve "
  if wait_for "$M" '.kind=="tap_show" and .chip==true' 10; then
    ok "the typo chip shows in Chrome without the flag"
    sleep 0.7
    pic chrome-plain-typo
    zoom chrome-plain-typo
    press 48
    sleep 2
    T="$(ctitle)"
    # (The page shows a trailing space as _: a browser drops the trailing space of a title.)
    if [ "$T" = "v:I receive_" ]; then ok "Tab put the fix in Chrome without the flag"; else fail "Chrome without the flag: after the fix the textarea reads '$T'" "wanted 'v:I receive_'"; fi
  else
    fail "no typo chip in Chrome without the flag" "$(since "$M" | jq -c 'select(.kind=="brain" or .kind=="tap_show")' | tail -n 6 | tr '\n' ' ')"
    pic chrome-plain-typo-nothing
  fi
  chrome_ready password
  M=$(mark)
  type_text "Please let me know if you have any ques"
  sleep 4
  N=$(count_since "$M" '.kind=="tap_show" and .yes==true')
  if [ "$N" = "0" ]; then ok "nothing shows in a Chrome password field without the flag"; else fail "$N things showed in a Chrome password field without the flag"; fi
  say "chrome (plain) password focus: $(since "$M" | jq -c 'select(.kind=="focus") | [.role,.subrole,.text_box]' | tail -n 2 | tr '\n' ' ')"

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

fonts_phase

# ---------------------------------------------------------------------------------------------------------------------------------
say "== Autocomplete (aria-autocomplete) in Safari, Chrome and Firefox"
ac_values() { # BROWSER-LABEL MARK: what the focus lines since MARK said about the box
  since "$2" | jq -r 'select(.kind=="focus" and .text_box!="other") | "\(.role)/\(.subrole) autocomplete=\"\(.autocomplete)\" own=\(.own_suggestions)"' | tail -n 1
}
ac_phase() { # LABEL OPENER(page) COUNTED(yes|no) TRIGGER
  local label="$1" opener="$2" counted="$3" trigger="${4:-}" pg want got M2
  for pg in acinline acboth aclist acnone acinput; do
    M2=$(mark)
    $opener "$pg"
    [ -n "$trigger" ] && $trigger
    sleep 4
    got="$(ac_values "$label" "$M2")"
    say "$label $pg: ${got:-no focus line}"
    case "$pg" in
      acinline | acboth | acinput) want='own=true' ;;
      *) want='own=false' ;;
    esac
    if [ "$counted" = "yes" ]; then
      if echo "$got" | grep -q "$want"; then ok "$label reads $pg as $want ($got)"; else fail "$label: $pg gave '${got:-nothing}', wanted $want"; fi
    fi
  done
}
# Safari
with_timeout 30 open -a Safari
sleep 3
ac_phase Safari safari_open no
osa -e 'tell application "Safari" to quit' >/dev/null 2>&1
# Chrome (without the flag: the switch of its pages is put on after the first key)
if [ -d "$CHROME" ]; then
  mkdir -p "$OUT/chrome-profile5"
  "$CHROME/Contents/MacOS/Google Chrome" --user-data-dir="$OUT/chrome-profile5" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen about:blank >"$OUT/chrome5.log" 2>&1 &
  CPID=$!
  sleep 6
  chrome_ac_open() { chrome_open "$1"; press 53; sleep 1; press 53; }
  chrome_ac_open acnone; sleep 4   # (its first page only wakes the tree)
  ac_phase Chrome chrome_ac_open yes
  osa -e 'tell application "Google Chrome" to quit' >/dev/null 2>&1
  kill "$CPID" 2>/dev/null
fi
# Firefox (installed on the runner when it is quick; said, not counted)
FIREFOX="/Applications/Firefox.app"
skip firefox && FIREFOX=/nonexistent
if [ ! -d "$FIREFOX" ] && ! skip firefox; then
  say "installing Firefox (brew)"
  with_timeout 420 brew install --cask firefox >"$OUT/firefox-install.log" 2>&1
fi
if [ -d "$FIREFOX" ]; then
  mkdir -p "$OUT/ff-profile"
  cat >"$OUT/ff-profile/user.js" <<'FFEOF'
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage", "about:blank");
user_pref("startup.homepage_welcome_url", "about:blank");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.preonboarding.enabled", false);
user_pref("browser.startup.upgradeDialog.enabled", false);
user_pref("termsofuse.acceptedVersion", 999);
user_pref("termsofuse.bypassNotification", true);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("browser.tabs.warnOnClose", false);
user_pref("app.update.auto", false);
user_pref("app.update.enabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
FFEOF
  "$FIREFOX/Contents/MacOS/firefox" -profile "$OUT/ff-profile" -no-remote about:blank >"$OUT/firefox.log" 2>&1 &
  FFPID=$!
  sleep 12
  # A first-run "Welcome to Firefox" page, if the preferences did not keep it away: its default button is Continue.
  osa -e 'tell application "Firefox" to activate' >/dev/null
  press 36
  sleep 2
  ff_open() { osa -e 'tell application "Firefox" to activate' >/dev/null; osa -e 'tell application "System Events" to keystroke "l" using command down' >/dev/null; sleep 0.5; type_text "$URL/$1.html"; press 36; sleep 3; }
  ac_phase Firefox ff_open no
  # Does Firefox give the class list (grayling-box)?
  M2=$(mark)
  ff_open graybox
  sleep 2
  say "Firefox graybox: focus $(since "$M2" | jq -c 'select(.kind=="focus" and .text_box!="other") | [.role,.subrole,.text_box]' | tail -n 1); read: $(since "$M2" | jq -c 'select(.kind=="read" and .path!="failed") | [.path,.classes]' | tail -n 1); grayling_box seen: $(count_since "$M2" '.kind=="tap_read" and .grayling_box==true')"
  # What Firefox gives for a textarea that carries every kind of mark a page can: all attribute names and values of the focused element.
  page ffmarks '<textarea id="gbx-id" aria-label="gbx label" aria-description="gbx description" title="gbx title" placeholder="gbx placeholder" aria-roledescription="gbx roledescription" data-grayling-box="true" data-gbx="1" name="gbx-name" class="grayling-box gbx-class" lang="en" rows="4" autofocus></textarea>' gbx-id
  ff_open ffmarks
  command -v cliclick >/dev/null 2>&1 || with_timeout 120 brew install cliclick >"$OUT/cliclick.log" 2>&1
  cliclick "c:200,170" >/dev/null 2>&1
  sleep 2
  FFREAL="$(osa -e 'tell application "System Events" to get unix id of first process whose name is "Firefox"')"
  "$HARNESS" --dump-ax "${FFREAL:-$FFPID}" >"$OUT/firefox-dump.json" 2>&1
  say "Firefox walk: $(jq -c 'select(.kind=="dump_roles" or .kind=="dump_walk")' "$OUT/firefox-dump.json" | head -c 700)"
  say "Firefox dump ($(jq -r 'select(.kind=="dump") | .how' "$OUT/firefox-dump.json" 2>/dev/null)): $(jq -c 'select(.kind=="dump") | [.attributes | to_entries[] | {(.key): (.value | (.string // .bool // .number // .range // .rect // .element // .array // .other // .error))}] | add' "$OUT/firefox-dump.json" 2>/dev/null | head -c 5000)"
  say "Firefox attribute names: $(jq -r 'select(.kind=="dump") | .attributes | keys | join(",")' "$OUT/firefox-dump.json" 2>/dev/null | head -c 1200)"
  M2=$(mark)
  ff_open textarea
  type_text "Please let me know if you have any ques"
  FFGREY=no
  if wait_for "$M2" '.kind=="tap_show" and .yes==true and .grey==true' 8; then say "Firefox: grey text shows"; FFGREY=yes; pic firefox-grey; else say "Firefox: no grey text (focus lines: $(since "$M2" | jq -c 'select(.kind=="focus") | [.role,.subrole,.text_box]' | tail -n 2 | tr '\n' ' '))"; pic firefox-nothing; fi
  # A textarea with the id mark of grayling/web (`id="grayling-box-1"`) is left alone: Firefox has no class list, the id is what reaches us.
  page ffgbid '<textarea id="grayling-box-1" rows="4" autofocus></textarea>' grayling-box-1
  ff_open ffgbid
  M2=$(mark)
  type_text "Please let me know if you have any ques"
  sleep 4
  N=$(count_since "$M2" '.kind=="tap_show" and .yes==true')
  GB=$(count_since "$M2" '.kind=="tap_read" and .grayling_box==true')
  say "Firefox grayling-box id: suggestions shown $N; read as a grayling-box $GB times; focus $(since "$M2" | jq -c 'select(.kind=="focus" and .text_box!="other") | [.role,.text_box]' | tail -n 1)"
  if [ "$FFGREY" = "yes" ]; then
    if [ "$N" = "0" ] && [ "$GB" != "0" ]; then ok "a Firefox textarea with id grayling-box-1 is left alone (the id is read as the mark)"; else fail "Firefox grayling-box id: $N suggestions, $GB reads as a grayling-box"; fi
  else
    say "skipped: Firefox shows no grey text even in a plain textarea here, so the id check proves nothing"
  fi
  kill "$FFPID" 2>/dev/null
  osa -e 'tell application "Firefox" to quit' >/dev/null 2>&1
else
  say "skipped: Firefox did not install ($(tail -n 2 "$OUT/firefox-install.log" 2>/dev/null | tr '\n' ' '))"
fi

# ---------------------------------------------------------------------------------------------------------------------------------
say "== macOS's own predictions (NSAutomaticInlinePredictionEnabled)"
PJ="$("$HARNESS" --predictions get)"
say "$PJ"
if [ "$(echo "$PJ" | jq -r .available)" = "true" ]; then
  P0="$(echo "$PJ" | jq -r .state)"
  for want in false true false; do
    R="$("$HARNESS" --predictions "$([ "$want" = true ] && echo on || echo off)")"
    D="$(defaults read -g NSAutomaticInlinePredictionEnabled 2>&1)"
    if [ "$(echo "$R" | jq -r .state)" = "$want" ] && [ "$(echo "$R" | jq -r .set_ok)" = "true" ]; then ok "predictions::set($want) took: state $want, defaults read says $D"; else fail "predictions::set($want): $R (defaults: $D)"; fi
  done
  # The last value written is false: the same as what prepare_defaults wrote; the first value read was $P0.
  say "predictions before the round trip: $P0"
else
  say "skipped: no inline predictions on this macOS ($PJ)"
fi

if ! skip around; then around_phase; fi

# ---------------------------------------------------------------------------------------------------------------------------------
# Looking further, with nothing else asking: what turns the page's rectangles on in a Chrome that has not been told? The harness's loop is
# stopped (it would ask Chrome too, and start whatever Chrome starts on being asked); a new Chrome, its page chrome://accessibility, then the
# probe: first it only asks for the rectangle, once a second; then, if that never helps, sets and walks things one after the other.
if [ -d "$CHROME" ] && ! skip probe; then
  say "== Chrome probe (what turns the rectangles on)"
  kill "$HPID" 2>/dev/null
  sleep 1
  HPID=""
  osa -e 'tell application "Google Chrome" to quit' >/dev/null 2>&1
  sleep 2
  mkdir -p "$OUT/chrome-profile3"
  "$CHROME/Contents/MacOS/Google Chrome" --user-data-dir="$OUT/chrome-profile3" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen about:blank >"$OUT/chrome3.log" 2>&1 &
  CPID=$!
  sleep 6
  chrome_state chrome-accessibility-first
  chrome_open textarea
  sleep 3
  type_text "Please let me know if you have any ques"
  sleep 1
  "$HARNESS" --probe-ax "$CPID" >"$OUT/chrome-probe.json" 2>"$OUT/chrome-probe.err"
  jq -c 'select(.kind=="probe") | {step, waited_ms, role, rect_ok, markers, error, value_AXEnhancedUserInterface, value_AXManualAccessibility, nodes, rectangle_after_s}' "$OUT/chrome-probe.json" | cut -c1-240
  chrome_state chrome-accessibility-last
  if jq -e 'select(.rect_ok==true)' "$OUT/chrome-probe.json" >/dev/null 2>&1; then
    say "Chrome gave a rectangle: first at '$(jq -r 'select(.rect_ok==true) | .step + " (" + (.waited_ms|tostring) + " ms)"' "$OUT/chrome-probe.json" | head -n 1)'"
  else
    say "Chrome gave no rectangle after any of the experiments"
  fi
  kill "$CPID" 2>/dev/null
fi

# ---------------------------------------------------------------------------------------------------------------------------------
# What the switch costs Chrome. Five pages from the local server (one of them large), Chrome's processes' resident memory and CPU for 30 s idle
# and 30 s of typing: before the switch, with it on, and with it off again. The harness's loop is stopped (it would put the switch on itself).
if [ -d "$CHROME" ] && ! skip cost; then
  say "== Chrome: what the accessibility switch costs"
  python3 - "$OUT/pages" <<'PYEOF'
import sys, random
d = sys.argv[1]
random.seed(7)
words = "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua".split()
def para(n=60): return " ".join(random.choice(words) for _ in range(n))
open(d + "/article.html", "w").write("<!doctype html><meta charset=utf-8><title>article</title><body style='font:16px Georgia;max-width:40em;margin:2em auto'>" + "".join("<h2>Section %d</h2><p>%s</p><p><a href='#%d'>link %d</a> %s</p>" % (i, para(), i, i, para(30)) for i in range(120)))
open(d + "/table.html", "w").write("<!doctype html><meta charset=utf-8><title>table</title><table border=1>" + "".join("<tr>" + "".join("<td>%d,%d %s</td>" % (r, c, random.choice(words)) for c in range(8)) + "</tr>" for r in range(1500)) + "</table>")
open(d + "/big.html", "w").write("<!doctype html><meta charset=utf-8><title>big</title><body>" + "".join("<div class=row><h4>Item %d</h4><p>%s <a href='#i%d'>more</a> <span>%s</span> <b>%s</b></p></div>" % (i, para(40), i, para(10), para(6)) for i in range(14000)))
open(d + "/form.html", "w").write("<!doctype html><meta charset=utf-8><title>form</title><form>" + "".join("<label>Field %d <input name=f%d value='%s'></label><br>" % (i, i, para(3)) for i in range(500)) + "</form>")
PYEOF
  ls -la "$OUT/pages"/{article,table,big,form,textarea}.html | awk '{print $5, $9}'
  PROFILE="$OUT/chrome-profile4"
  mkdir -p "$PROFILE"
  "$CHROME/Contents/MacOS/Google Chrome" --user-data-dir="$PROFILE" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen "$URL/article.html" "$URL/table.html" "$URL/big.html" "$URL/form.html" "$URL/textarea.html" >"$OUT/chrome4.log" 2>&1 &
  CPID=$!
  sleep 25
  dismiss_dialogs
  osa -e 'tell application "Google Chrome" to activate' >/dev/null
  osa -e 'tell application "Google Chrome" to set active tab index of front window to 5' >/dev/null
  sleep 3
  chrome_pids() { pgrep -f "user-data-dir=$PROFILE" | tr '\n' ' '; }
  mem_mb() { ps -o rss= -p "$(chrome_pids | sed 's/ *$//; s/ /,/g')" 2>/dev/null | awk '{s+=$1} END{printf "%.0f", s/1024}'; }
  # cpu_stats SECONDS FILE: the sum over all of Chrome's processes per second, the first sample (the average since start) left out
  cpu_stats() {
    local a="" p
    for p in $(chrome_pids); do a="$a -pid $p"; done
    # shellcheck disable=SC2086
    top -l $(($1 + 1)) -s 1 -stats pid,cpu $a >"$2" 2>&1
    awk '/^PID/ {n++; next} n>1 && NF==2 && $1 ~ /^[0-9]+$/ {s[n]+=$2} END {for (i in s) {t+=s[i]; c++; if (s[i]>m) m=s[i]} if (c) printf "{\"mean\":%.1f,\"max\":%.1f,\"samples\":%d}", t/c, m, c; else printf "null"}' "$2"
  }
  typing_30s() { osa -e 'tell application "Google Chrome" to activate' >/dev/null; osa -e 'tell application "System Events"' -e 'repeat 100 times' -e 'keystroke "a"' -e 'delay 0.3' -e 'end repeat' -e 'end tell' >/dev/null & echo $!; }
  measure() { # LABEL: idle 30 s, then typing 30 s
    local l="$1" mi ci mt ct tp
    sleep 2
    mi="$(mem_mb)"
    ci="$(cpu_stats 30 "$OUT/top-chrome-$l-idle.txt")"
    tp="$(typing_30s)"
    ct="$(cpu_stats 30 "$OUT/top-chrome-$l-typing.txt")"
    mt="$(mem_mb)"
    wait "$tp" 2>/dev/null
    say "Chrome $l: $(chrome_pids | wc -w | tr -d ' ') processes; memory idle ${mi} MB, after typing ${mt} MB; CPU % idle $ci; typing $ct"
    jq -n --arg l "$l" --argjson mi "${mi:-0}" --argjson mt "${mt:-0}" --argjson ci "${ci:-null}" --argjson ct "${ct:-null}" --argjson n "$(chrome_pids | wc -w | tr -d ' ')" '{($l): {processes: $n, memory_idle_mb: $mi, memory_after_typing_mb: $mt, cpu_idle: $ci, cpu_typing: $ct}}' >>"$OUT/chrome-cost.ndjson"
  }
  : >"$OUT/chrome-cost.ndjson"
  say "state before: $("$HARNESS" --ax-switch "$CPID" --ax-switch-to off | head -c 200)"
  measure before
  say "switch on: $("$HARNESS" --ax-switch "$CPID" --ax-switch-to on | head -c 200)"
  sleep 10
  measure on
  chrome_state chrome-accessibility-cost-on
  say "switch off: $("$HARNESS" --ax-switch "$CPID" --ax-switch-to off | head -c 200)"
  sleep 10
  measure off
  chrome_state chrome-accessibility-cost-off
  jq -s 'add' "$OUT/chrome-cost.ndjson" >"$OUT/chrome-cost.json"
  cat "$OUT/chrome-cost.json"
  pic chrome-cost-pages
  kill "$CPID" 2>/dev/null
fi

# What macOS shows by itself when its inline predictions are on (a picture; the harness's loop is stopped, so nothing of Grayling's is on it).
say "== TextEdit with macOS's inline predictions on (a picture)"
if [ "$(jq -r .available <<<"$("$HARNESS" --predictions get)")" = "true" ]; then
  "$HARNESS" --predictions on >/dev/null
  osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
  sleep 1
  with_timeout 30 open -a TextEdit
  sleep 3
  osa -e 'tell application "TextEdit"' -e 'activate' -e 'if (count of documents) = 0 then make new document' -e 'set text of front document to ""' -e 'end tell' >/dev/null
  sleep 1
  type_text "Thank you for your message and I would like to say that it is a pleasure to meet you and I hope that we can talk tomorrow about the plans for the "
  sleep 4
  pic textedit-macos-predictions
  osa -e 'tell application "TextEdit" to quit saving no' >/dev/null 2>&1
  "$HARNESS" --predictions off >/dev/null
fi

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
