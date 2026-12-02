#!/bin/bash
# Shared by tools/e2e/macos.sh (the harness) and tools/e2e/macos-app.sh (the packed app): what both do the same way on GitHub's Macs. Functions only;
# the caller sets OUT, LOG (the JSON lines of reports), ERR, FAILED, CHECKS and ROOT first.

TCC_SYS="/Library/Application Support/com.apple.TCC/TCC.db"
TCC_USER="$HOME/Library/Application Support/com.apple.TCC/TCC.db"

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
  jq -c 'select(.kind=="read" or .kind=="tap_read")' "$LOG" 2>/dev/null | tail -n 2 | cut -c1-600 | sed 's/^/        /'
  jq -c 'select(.kind=="around")' "$LOG" 2>/dev/null | tail -n 2 | sed 's/^/        /'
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

type_text() { # a key at a time, 25 ms apart: a whole string at once arrives in one or two bursts that the loop reads as a paste (never asked about)
  osa -e 'on run argv' -e 'tell application "System Events"' -e 'repeat with c in characters of (item 1 of argv)' -e 'keystroke c' -e 'delay 0.025' -e 'end repeat' -e 'end tell' -e 'end run' -- "$1" >/dev/null
}
# type_slow TEXT: one key at a time, 60 ms apart (as a person types: the loop reads the box at most every 8 ms, and text that grows by several letters
# between two reads counts as pasted, which is never checked for a typo).
type_slow() {
  osa -e 'on run argv' -e 'tell application "System Events"' -e 'repeat with c in characters of (item 1 of argv)' -e 'keystroke c' -e 'delay 0.06' -e 'end repeat' -e 'end tell' -e 'end run' -- "$1" >/dev/null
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
    -e 'try' \
    -e 'click button "Open" of window 1 of p' \
    -e 'set b to "Open"' \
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
  sc="$(jq -r 'select(.kind=="harness") | .scale // 1' "$LOG" | head -n 1)"; sc="${sc:-1}"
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
  sc="$(jq -r 'select(.kind=="harness") | .scale // 1' "$LOG" | head -n 1)"; sc="${sc:-1}"
  [ -s "$OUT/pics/$1.png" ] && [ -n "$f" ] || { say "skipped: no picture or frame for the baseline of $1"; return; }
  r="$("$OUT/venv/bin/python" "$ROOT/tools/e2e/baseline.py" "$OUT/pics/$1.png" "$sc" $(echo "$f" | jq -r '.caret | "\(.[0]) \(.[1]) \(.[3])"'))"
  say "baseline $1: $r"
  if echo "$r" | jq -e '.black_rows == null and .grey_rows != null' >/dev/null 2>&1 && [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 26 ] && echo "$1" | grep -qi safari; then
    say "skipped: Safari's page is not in the picture on macOS 26 in this VM (only the overlay is), so its baseline cannot be measured; the same rows on 15 are checked"
    return
  fi
  if echo "$r" | jq -e '.diff_px != null and (.diff_px|fabs) <= 1' >/dev/null 2>&1; then ok "the grey text is on the baseline in $1 (rows: $(echo "$r" | jq -c '[.black_rows[1], .grey_rows[1]]'))"; else fail "the grey text is not on the baseline in $1" "$r"; fi
}


# fontmetrics NAME: the grey "ake the" against the typed "how to m" (tools/e2e/fontmetrics.py): the x-height and the baseline of the typed "m" and the grey
# "a", and the ascenders of the typed "h" and the grey "k", in rows of the picture. Checked: baseline and x-height within one device pixel (light appearance).
fontmetrics() {
  local f sc r size
  if [ ! -x "$OUT/venv/bin/python" ]; then
    python3 -m venv "$OUT/venv" >/dev/null 2>&1 && "$OUT/venv/bin/pip" install --quiet pillow >"$OUT/venv.log" 2>&1
  fi
  if ! "$OUT/venv/bin/python" -c 'import PIL' 2>/dev/null; then say "skipped: no PIL for the font measure of $1"; return; fi
  f="$(jq -c 'select(.kind=="grey_frame")' "$LOG" | tail -n 1)"
  sc="$(jq -r 'select(.kind=="harness") | .scale // 1' "$LOG" | head -n 1)"; sc="${sc:-1}"
  [ -s "$OUT/pics/$1.png" ] && [ -n "$f" ] || { say "skipped: no picture or frame for the font measure of $1"; return; }
  size="$(echo "$f" | jq -r '.font_size')"
  r="$("$OUT/venv/bin/python" "$ROOT/tools/e2e/fontmetrics.py" "$OUT/pics/$1.png" "$sc" $(echo "$f" | jq -r '.caret | "\(.[0]) \(.[1]) \(.[3])"') "$size")"
  say "fontmetrics $1: $r"
  if [ "$(sw_vers -productVersion | cut -d. -f1)" -ge 26 ] && echo "$1" | grep -qi safari; then
    say "skipped: Safari's page is not in the picture on macOS 26 in this VM, so its letters cannot be measured"
    return
  fi
  if echo "$r" | jq -e '.baseline_diff_px != null and (.baseline_diff_px|fabs) <= 1 and (.xheight_diff_px|fabs) <= 1' >/dev/null 2>&1; then
    ok "the grey text has the size and the baseline of the typed text in $1 (baseline $(echo "$r" | jq -r .baseline_diff_px), x-height $(echo "$r" | jq -r .xheight_diff_px), ascender $(echo "$r" | jq -r .ascender_diff_px) rows)"
  else
    fail "the grey text is not of the typed text's size and baseline in $1" "$r"
  fi
}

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

# setup_tcc CLIENT...: the permissions of the test. Accessibility and posting of events for the given clients (paths) and for everything that sends
# the keystrokes; Automation for them; Screen Recording (pictures only) for the shell and screencapture. Input Monitoring is never granted.
setup_tcc() {
  local extra=("$@")
  say "before:"
  dump_tcc >"$OUT/tcc-before.txt" 2>&1
  head -n 12 "$OUT/tcc-before.txt" | cut -c1-160
  # Whoever sends keystrokes for the test (osascript, the shells, the runner's parents) and the harness; and every client the databases already
  # know: the process the system calls *responsible* for an Apple event may be the runner's agent and not osascript (the first run was stopped
  # by a dialog: "hosted-compute-agent wants access to control TextEdit").
  PARENT_PATHS="$(ps -o comm= -p $PPID 2>/dev/null; ps -o comm= -p "$(ps -o ppid= -p $PPID | tr -d ' ')" 2>/dev/null)"
  CLIENTS=("${extra[@]}" /usr/bin/osascript /bin/bash /bin/zsh /bin/sh /usr/bin/env /usr/bin/perl /usr/sbin/screencapture)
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
}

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
    JSON.stringify(l.filter(function(w){return w.kCGWindowOwnerPID == ${OVERLAY_PID:-$HPID};}).map(function(w){return {layer:w.kCGWindowLayer, w:w.kCGWindowBounds.Width, h:w.kCGWindowBounds.Height, x:w.kCGWindowBounds.X, y:w.kCGWindowBounds.Y};}))"
}


# The keyboard input source, through the harness (Text Input Sources): input_source get|list|select|enable [ID] prints one JSON line.
input_source() {
  with_timeout 25 "$HARNESS" --input-source "$1" ${2:+--input-source-id "$2"} 2>/dev/null
}
# "ka" as key codes (k, a), so that an input method gets them as key presses. (On the runners the Japanese input method does not compose
# what is typed to it: the document read "ka" with System Events' `keystroke` and with key codes alike.)
ime_ka() {
  osa -e 'tell application "System Events"' -e 'key code 40' -e 'delay 0.15' -e 'key code 0' -e 'end tell' >/dev/null
}
# The marked text a program publishes: the lengths of AXTextInputMarkedRange in the reads since MARK ("-1": no value), and whether the loop
# took the box as composing.
marked_seen() { # MARK
  since "$1" | jq -r 'select(.kind=="read" and .path!="failed") | "marked=\(.marked) composing=\(.composing)"' | sort | uniq -c | tr '\n' ' '
}
# A pending dead key (U.S. International: the acute accent, before the letter that takes it) is marked text in the box, as an input method's
# composition is: what the program publishes for it is measured and said. The key is finished with a letter; the source goes back.
ime_measure() { # LABEL
  [ -n "${USINT:-}" ] || return 0
  input_source select "$USINT" >/dev/null
  sleep 1.5
  local m
  m=$(mark)
  osa -e 'tell application "System Events" to keystroke "'"'"'"' >/dev/null
  sleep 2.5
  say "$1, a pending dead key: $(marked_seen "$m")"
  osa -e 'tell application "System Events" to keystroke "e"' >/dev/null
  sleep 1
  say "$1, after the letter: $(marked_seen "$m" | head -c 300)"
  # And a key held: the accent menu of a web box (a window of the browser at the dock level, as in TextEdit?).
  m=$(mark)
  local h
  h="$(hold_key 34 2.5)"
  say "$1, a key held 2.5 s: windows at the dock level (not the Dock's): $(echo "$h" | jq -c '[.[]? | select(.[1]==20 and .[0]!="Dock")]' 2>/dev/null); reads that saw an accent menu: $(count_since "$m" '.kind=="read" and .accent_menu==true')"
  press 53
  sleep 0.5
  input_source select "${ORIG_SOURCE:-com.apple.keylayout.US}" >/dev/null
  sleep 2
}

# windows_now: the windows on the screen as [[owner, layer, width, height]…].
windows_now() {
  osa -l JavaScript -e "ObjC.import('CoreGraphics'); ObjC.import('Foundation');
    var l = ObjC.deepUnwrap(ObjC.castRefToObject(\$.CGWindowListCopyWindowInfo(\$.kCGWindowListOptionOnScreenOnly, 0)));
    JSON.stringify(l.map(function(w){return [w.kCGWindowOwnerName, w.kCGWindowLayer, Math.round(w.kCGWindowBounds.Width), Math.round(w.kCGWindowBounds.Height)];}))"
}
# hold_key KEYCODE SECONDS: a key held down with auto-repeat (as the keyboard sends it; press-and-hold shows the accent menu), then let go.
# Prints the windows on the screen at the end of the hold as [[owner, layer, width, height]…].
hold_key() {
  with_timeout 30 osascript -l JavaScript -e "ObjC.import('CoreGraphics'); ObjC.import('Foundation');
    function ev(down, rep) { var e = \$.CGEventCreateKeyboardEvent(null, $1, down); if (rep) \$.CGEventSetIntegerValueField(e, 8, 1); \$.CGEventPost(0, e); }
    ev(true, false);
    var t0 = Date.now();
    while (Date.now() - t0 < $2 * 1000) { \$.NSThread.sleepForTimeInterval(0.04); ev(true, true); }
    var l = ObjC.deepUnwrap(ObjC.castRefToObject(\$.CGWindowListCopyWindowInfo(\$.kCGWindowListOptionOnScreenOnly, 0)));
    var out = JSON.stringify(l.map(function(w){return [w.kCGWindowOwnerName, w.kCGWindowLayer, Math.round(w.kCGWindowBounds.Width), Math.round(w.kCGWindowBounds.Height)];}));
    ev(false, false); out" 2>&1
}

# What the person's programs must not do to the test: correction, completion, quotes (TextEdit, the system, web content).
prepare_defaults() {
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

}

# The test pages (a textarea, a contenteditable, a password field and a `grayling-box` textarea) in $OUT/pages; each puts the box's value in the
# page title on every input event, so that the test reads it back without asking the browser for JavaScript.
make_pages() {
cat >"$OUT/pages/common.js" <<'EOF'
function wire(id) {
  var el = document.getElementById(id);
  // (A browser drops the trailing space of a title: a text that ends in a space (or the no-break space an editable puts there) ends in _ here, so that the space Tab adds after a word can be seen.)
  function show() { document.title = 'v:' + (el.value !== undefined ? el.value : el.innerText).replace(/[ \u00a0]$/, '_'); }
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
page acinline '<textarea id="ac" aria-autocomplete="inline" rows="4" autofocus></textarea>' ac
page acboth '<textarea id="ac" aria-autocomplete="both" rows="4" autofocus></textarea>' ac
page aclist '<textarea id="ac" aria-autocomplete="list" rows="4" autofocus></textarea>' ac
page acnone '<textarea id="ac" rows="4" autofocus></textarea>' ac
page acinput '<input id="ac" type="text" aria-autocomplete="inline" autofocus>' ac

# The fonts pages (macos.sh, "Fonts"): a textarea and a contenteditable in a web font that is Lato under another name (as Slack's "Slack-Lato"), and in
# Georgia, each in 15px/22px.
cp "$ROOT/apps/desktop/src-tauri/fonts/Lato-Regular.ttf" "$OUT/pages/Lato-Regular.ttf"
fontpage() { # name, element html, id, font family
  cat >"$OUT/pages/$1.html" <<FONTEOF
<!doctype html><meta charset="utf-8"><title>$1</title>
<style>@font-face{font-family:"Slack-Lato";src:url("Lato-Regular.ttf")}
body{margin:30px;font:16px Helvetica} textarea,div.ce{display:block;width:520px;margin:10px 0;padding:6px;font:15px/22px $4} div.ce{border:1px solid #888;min-height:60px}</style>
$2
<script src="common.js"></script>
<script>wire('$3');</script>
FONTEOF
}
# The web apps pages (macos.sh, "Fonts"): a page titled as Gmail's inbox is, whose compose box is a contenteditable in Arial at 13.333px (Gmail's own: Arial,
# Helvetica,sans-serif); and a contenteditable in Georgia for two short lines. Their titles stay as they are (they are what is looked at).
cat >"$OUT/pages/gmail.html" <<'GMAILEOF'
<!doctype html><meta charset="utf-8"><title>Inbox - me@example.com - Gmail</title>
<style>body{margin:30px;font:16px Helvetica} div.ce{display:block;width:520px;min-height:120px;margin:10px 0;border:1px solid #888;padding:6px;font:13.333px Arial,Helvetica,sans-serif}</style>
<div id="ce" class="ce" contenteditable="true" role="textbox" aria-multiline="true" autofocus></div>
<script>document.getElementById('ce').focus();</script>
GMAILEOF
cat >"$OUT/pages/lines-georgia.html" <<'LINESEOF'
<!doctype html><meta charset="utf-8"><title>Notes</title>
<style>body{margin:30px;font:16px Helvetica} div.ce{display:block;width:520px;min-height:120px;margin:10px 0;border:1px solid #888;padding:6px;font:15px/22px Georgia,serif}</style>
<div id="ce" class="ce" contenteditable="true" role="textbox" aria-multiline="true" autofocus></div>
<script>document.getElementById('ce').focus();</script>
LINESEOF
fontpage lato-ta '<textarea id="ta" rows="4" autofocus></textarea>' ta '"Slack-Lato", sans-serif'
fontpage lato-ce '<div id="ce" class="ce" contenteditable="true" autofocus></div>' ce '"Slack-Lato", sans-serif'
fontpage georgia-ta '<textarea id="ta" rows="4" autofocus></textarea>' ta 'Georgia, serif'
fontpage georgia-ce '<div id="ce" class="ce" contenteditable="true" autofocus></div>' ce 'Georgia, serif'

}

# The pages of the text around the box (macos.sh, "Around"): text above a box, each with the sentence that ends it known to the test. The
# focus goes to the box by a script of the page (they do not use common.js, which puts the box's value in the title: the title is what the private
# window rule looks at).
AROUND_CHAT_1="Hi everyone, the plan for Saturday is to meet near the old harbour at nine in the morning so that we can walk along the coast before it gets too hot, and then have lunch together at the little fish place."
AROUND_CHAT_2="Maria said she would bring the folding chairs and a large umbrella, because the forecast shows a little rain in the afternoon, and Tom promised to carry the speaker and the picnic blankets."
AROUND_CHAT_3="Does anyone know whether the ferry still runs on Saturdays, or should we plan to take the bus that leaves from the main square at eight thirty and arrives about forty minutes later?"
AROUND_CHAT_4="Meet at the station at half past six, and bring the tickets for everyone."
AROUND_FORM_Q="What would you change first in your daily routine, and why?"
AROUND_MAIL_SUBJECT="Re: Quarterly planning meeting"
AROUND_MAIL_QUOTE="On Monday Alex wrote: I have moved the planning meeting to next week because the budget figures are not final yet. Could you send me the updated numbers before Thursday noon?"
AROUND_SECRET_INTRO="Create your account for the garden club"
AROUND_SECRET_VALUE="hunter2-correct-horse"
AROUND_NATIVE_Q="What should we call the new project this year?"

make_around_pages() {
apage() { # name, title, body html, id of the box that has the focus
  cat >"$OUT/pages/$1.html" <<APAGEEOF
<!doctype html><meta charset="utf-8"><title>$2</title>
<style>body{font:16px Helvetica;margin:30px;max-width:580px} .msg{margin:6px 0;padding:6px;background:#eee} textarea,input,div.ce{display:block;width:520px;margin:10px 0;font:16px Helvetica;padding:6px} div.ce{border:1px solid #888;min-height:60px}</style>
$3
<script>document.getElementById('$4').focus();</script>
APAGEEOF
}
apage around-chat "Chat" "<h3>Hiking group</h3><div class=msg>$AROUND_CHAT_1</div><div class=msg>$AROUND_CHAT_2</div><div class=msg>$AROUND_CHAT_3</div><div class=msg>$AROUND_CHAT_4</div><div id=ce class=ce contenteditable=true role=textbox aria-multiline=true></div>" ce
# A page with more elements than a read looks at: 40 messages, 250 empty blocks, the last message, the composer. Its words reach the box only by text markers.
BIG=""
for i in $(seq 1 40); do BIG="$BIG<div class=msg>Message $i of the long conversation: nobody remembers who suggested the first plan, but the whole group agreed on it after a short talk.</div>"; done
for i in $(seq 1 250); do BIG="$BIG<div><span></span></div>"; done
apage around-big "Chat" "$BIG<div class=msg>$AROUND_CHAT_4</div><div id=ce class=ce contenteditable=true role=textbox aria-multiline=true></div>" ce
apage around-form "Application" "<h2>Application</h2><label for=q>$AROUND_FORM_Q</label><textarea id=q rows=4></textarea>" q
apage around-mail "Mail" "<input id=subject type=text value=\"$AROUND_MAIL_SUBJECT\"><blockquote>$AROUND_MAIL_QUOTE</blockquote><div id=ce class=ce contenteditable=true role=textbox aria-multiline=true></div>" ce
apage around-secret "Sign up" "<p>$AROUND_SECRET_INTRO</p><label for=pw>Password</label><input id=pw type=password value=\"$AROUND_SECRET_VALUE\"><textarea id=ta rows=4></textarea>" ta
apage around-private "Notes - Private Browsing" "<h2>Application</h2><label for=q>$AROUND_FORM_Q</label><textarea id=q rows=4></textarea>" q
}

# tail_hash TEXT: what the harness says of the text around (`around_tail`): FNV-1a of the last 40 characters, white space as single spaces.
tail_hash() {
  python3 -c 'import re, sys
t = re.sub(r"\s+", " ", sys.argv[1]).strip()[-40:]
h = 0xcbf29ce484222325
for b in t.encode():
    h = ((h ^ b) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
print("%016x" % h)' "$1"
}

# cpu_seconds PID: the CPU time a process has used so far.
cpu_seconds() {
  ps -o time= -p "$1" 2>/dev/null | awk -F: '{ if (NF == 3) print $1 * 3600 + $2 * 60 + $3; else print $1 * 60 + $2 }'
}

# Safari asks "Confirm the file to load" for a file:// page outside its sandbox: the pages are served on localhost instead.
serve_pages() {
  python3 -m http.server 8765 --bind 127.0.0.1 --directory "$OUT/pages" >"$OUT/http.log" 2>&1 &
  SERVER=$!
  sleep 1
  URL="http://127.0.0.1:8765"
}

# grant_bundle FILE SERVICE BUNDLE-ID CSREQ-HEX: a row for a program by its bundle identifier, with the code requirement of its signature.
grant_bundle() {
  local f="$1" service="$2" bundle="$3" csreq="${4:-}" blob="NULL"
  [ -n "$csreq" ] && blob="X'$csreq'"
  printf "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, indirect_object_identifier_type, indirect_object_identifier, flags, last_modified) VALUES ('%s', '%s', 0, 2, 4, 1, %s, NULL, 'UNUSED', 0, CAST(strftime('%%s','now') AS INTEGER));\n" "$service" "$bundle" "$blob" >>"$f"
}
