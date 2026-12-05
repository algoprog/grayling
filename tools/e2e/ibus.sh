#!/bin/sh
# End to end test of grayling-ibus: a real ibus-daemon, a real GTK 3 text box (with its IBus input module), Xvfb, xdotool typing, pictures.
# No root is needed and nothing outside a temporary folder (and the pictures) is touched.
#
#   tools/e2e/ibus.sh [--out DIR] [--binary PATH] [--root DIR]
#
#   --out DIR      where the pictures and logs go (default: target/e2e-ibus under the repository)
#   --binary PATH  the grayling-ibus to test (default: built with cargo, debug)
#   --root DIR     where the IBus pieces are unpacked when this computer has none (default: /tmp/grayling-ibus-root)
#
# What it needs: ibus-daemon, the GTK 3 input module of IBus (ibus-gtk3), python3-gi with GTK 3, Xvfb, xdotool, xwd, dbus-run-session,
# setxkbmap. On GitHub's Ubuntu: `apt-get install ibus ibus-gtk3 gir1.2-gtk-3.0 python3-gi xvfb xdotool x11-apps dbus-x11 x11-xkb-utils`.
# Where something is missing and apt-get is there, the packages are downloaded (no root: `apt-get download`) and unpacked with `dpkg -x` in
# --root, and run from there with LD_LIBRARY_PATH; the daemon's compiled-in paths (/usr/libexec/ibus-x11 for --xim, the component folder) are
# then missing, which this script copes with: it names its component folder itself and leaves --xim out when ibus-x11 is not found.
#
# The engine host is replaced by the small brain of the harness (GRAYLING_FAKE_LINK=1): `ques` becomes `questions about`, `tomor` becomes
# `tomorrow at`, `definately ` is a typo for `definitely`, and after `questions` comes `about` (with Tab's space after the word or without).
# It corrects whole sentences as well (`i will definately recieve teh message. ` becomes `I will definitely receive the message. `; `improve` rewrites
# `very good` as `great`). The engine's trace (GRAYLING_IBUS_TRACE: counts and places, never a text) says what it sent to the panel and asked of the host.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out="$repo/target/e2e-ibus"
binary=""
root="${GRAYLING_IBUS_ROOT:-/tmp/grayling-ibus-root}"
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out=$2; shift 2 ;;
    --binary) binary=$2; shift 2 ;;
    --root) root=$2; shift 2 ;;
    --inner) shift; inner=yes ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done
inner="${inner:-no}"

# ---- the pieces ------------------------------------------------------------------------------------------------------------------

fetch_root() {
  command -v apt-get >/dev/null 2>&1 || { echo "ibus.sh: missing tools and no apt-get to get them" >&2; exit 3; }
  echo "unpacking IBus and friends in $root (apt-get download + dpkg -x, no root)"
  mkdir -p "$root" "$root.debs"
  (
    cd "$root.debs"
    apt-get download ibus libibus-1.0-5 gir1.2-ibus-1.0 ibus-gtk3 gir1.2-gtk-3.0 gir1.2-gdkpixbuf-2.0 gir1.2-pango-1.0 gir1.2-atk-1.0 \
      gir1.2-harfbuzz-0.0 gir1.2-freedesktop xdotool libxdo3 libxtst6 x11-apps libdbusmenu-glib4 libdbusmenu-gtk3-4 libnotify4 >/dev/null
    for d in ./*.deb; do dpkg -x "$d" "$root"; done
  )
}

use_root() {
  lib="$root/usr/lib/x86_64-linux-gnu"
  [ -d "$lib" ] || lib="$root/usr/lib/aarch64-linux-gnu"
  export LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
  export GI_TYPELIB_PATH="$lib/girepository-1.0${GI_TYPELIB_PATH:+:$GI_TYPELIB_PATH}"
  export PATH="$root/usr/bin:$root/usr/libexec:$PATH"
  export GTK_PATH="$lib/gtk-3.0/3.0.0"
  immodule="$lib/gtk-3.0/3.0.0/immodules/im-ibus.so"
}

pick_python() {
  for p in /usr/bin/python3 python3; do
    if "$p" -c "import gi; gi.require_version('Gtk', '3.0'); from gi.repository import Gtk" >/dev/null 2>&1; then
      echo "$p"
      return 0
    fi
  done
  return 1
}

complete_set() {
  command -v ibus-daemon >/dev/null 2>&1 && command -v xdotool >/dev/null 2>&1 && command -v xwd >/dev/null 2>&1 &&
    command -v Xvfb >/dev/null 2>&1 && command -v dbus-run-session >/dev/null 2>&1 && command -v setxkbmap >/dev/null 2>&1 &&
    pick_python >/dev/null 2>&1 && return 0
  return 1
}

# ---- the test, run inside Xvfb and a private D-Bus session -------------------------------------------------------------------------

if [ "$inner" = yes ]; then
  # Everything below runs under dbus-run-session, with the environment the outer part made.
  fails=0
  say() { printf '%s\n' "$*"; }
  check() { # name, expected, actual
    if [ "$2" = "$3" ]; then say "PASS  $1"; else say "FAIL  $1: expected [$2] got [$3]"; fails=$((fails + 1)); fi
  }
  box_text() { cat "$boxdir/text" 2>/dev/null || true; }
  box_pre() { cat "$boxdir/preedit" 2>/dev/null || true; }
  wait_for() { # seconds, command... : retries until the command succeeds
    n=$(( $1 * 10 )); shift
    while [ "$n" -gt 0 ]; do
      if "$@" >/dev/null 2>&1; then return 0; fi
      sleep 0.1; n=$((n - 1))
    done
    return 1
  }
  pre_is() { [ "$(box_pre)" = "$1" ]; }
  text_is() { [ "$(box_text)" = "$1" ]; }
  start_box() { # flags: a fresh text box with the focus
    [ -z "${boxpid:-}" ] || { kill -9 "$boxpid" 2>/dev/null || true; wait "$boxpid" 2>/dev/null || true; }
    boxdir="$work/box$((boxn += 1))"; rm -rf "$boxdir"; mkdir -p "$boxdir"
    "$py" "$here/gtk_box.py" "$boxdir" "$@" >"$work/box.log" 2>&1 &
    boxpid=$!
    wait_for 15 test -f "$boxdir/ready" || { say "FAIL  the box did not start: $(tail -3 "$work/box.log")"; exit 1; }
    # the window as the screen shows it (a window id found a moment too early may be gone by the time it is used: BadWindow, and the keys go nowhere)
    wait_for 15 sh -c 'xdotool search --onlyvisible --name "Grayling test box" | grep -q .' || true
    wid=$(xdotool search --onlyvisible --name "Grayling test box" | tail -1)
    n=0
    until xdotool windowmove "$wid" 0 0 2>/dev/null && xdotool windowfocus "$wid" 2>/dev/null; do
      n=$((n + 1)); [ "$n" -lt 20 ] || break
      sleep 0.2
      wid=$(xdotool search --onlyvisible --name "Grayling test box" | tail -1)
    done
    sleep 0.4
  }
  shot() { # name: a picture of the window and what is under it
    geo=$(xdotool getwindowgeometry --shell "$wid" 2>/dev/null || true)
    w=$(echo "$geo" | sed -n 's/^WIDTH=//p'); h=$(echo "$geo" | sed -n 's/^HEIGHT=//p')
    xwd -root -display "$DISPLAY" >"$work/shot.xwd"
    "$py" "$here/xwd2png.py" "$out/$1.png" 0 0 "${w:-360}" "${h:-100}" <"$work/shot.xwd"
    say "      picture: $out/$1.png"
  }
  type_slowly() { xdotool type --delay 130 "$1"; }

  trace="$work/trace.txt"
  trace_has() { tail -c +$((tmark + 1)) "$trace" 2>/dev/null | grep -q "$1"; }   # since `tmark`
  trace_count() { tail -c +$((tmark + 1)) "$trace" 2>/dev/null | grep -c "$1" || true; }
  boxn=0; boxpid=""
  mkdir -p "$out"

  # The daemon, with nothing but our engine in its registry.
  panel=disable
  for p in "$(command -v ibus-ui-gtk3 2>/dev/null || true)" /usr/libexec/ibus-ui-gtk3 "$root/usr/libexec/ibus-ui-gtk3"; do
    [ -n "$p" ] && [ -x "$p" ] && { panel=$p; break; }
  done
  xim=""
  [ -x /usr/libexec/ibus-x11 ] && xim="--xim"
  # shellcheck disable=SC2086
  ibus-daemon $xim --panel "$panel" --emoji-extension disable --config disable --cache none >"$work/ibus-daemon.log" 2>&1 &
  daemon=$!
  wait_for 20 ibus address || { say "FAIL  ibus-daemon did not start"; tail -5 "$work/ibus-daemon.log"; exit 1; }
  ibus_version=$(ibus version 2>/dev/null || echo unknown)
  say "using $ibus_version, panel: $panel, xim: ${xim:-no}"

  # The person's layout (US here, with a few dead keys typed by keysym below). The engine must leave it as it is.
  setxkbmap -display "$DISPLAY" -layout us
  layout_before=$(setxkbmap -display "$DISPLAY" -query | sed -n 's/^layout: *//p;s/^variant: *//p' | tr '\n' ' ')
  # `ibus engine NAME` answers before the engine has started (and says failure then): ask, then wait for it to be the one.
  engine_is_grayling() { [ "$(ibus engine 2>/dev/null)" = grayling ]; }
  ibus engine grayling >/dev/null 2>&1 || true
  wait_for 20 engine_is_grayling || { say "FAIL  the engine cannot be activated"; tail -8 "$work/ibus-daemon.log"; exit 1; }
  check "the engine is active" grayling "$(ibus engine)"

  # 1. Grey text, then Tab takes the word.
  start_box
  layout_after=$(setxkbmap -display "$DISPLAY" -query | sed -n 's/^layout: *//p;s/^variant: *//p' | tr '\n' ' ')
  check "the person's layout is kept" "$layout_before" "$layout_after"
  type_slowly "Hello ques"
  if wait_for 6 pre_is "tions about"; then say "PASS  grey text shows: the pre-edit is [tions about]"; else say "FAIL  no grey text: [$(box_pre)] after [$(box_text)]"; fails=$((fails + 1)); fi
  check "what is typed is in the box, the grey text is not" "Hello ques" "$(box_text)"
  sleep 0.5
  shot 01-grey-text
  xdotool key Tab
  wait_for 4 text_is "Hello questions " || true
  check "Tab takes the word, with a space after it as a phone's keyboard puts one" "Hello questions " "$(box_text)"
  # The word after it ("about", without the space it begins with) is now the suggestion: Tab again takes that.
  check "the next word is what is grey after Tab" "about" "$(box_pre)"
  shot 02-after-tab

  # 1b. The space after the word: the comma typed next takes it back ('questions ,' becomes 'questions,'); Backspace right after the space removes the space only;
  # a letter typed next stays after it; with "Space after a word Tab takes" off in desktop.json (looked at every second) there is no space.
  for what in comma period letter backspace; do
    start_box
    type_slowly "Hello ques"
    wait_for 6 pre_is "tions about" || true
    xdotool key Tab
    wait_for 4 text_is "Hello questions " || true
    case $what in
      comma) xdotool type --delay 150 ","; want="Hello questions," ;;
      period) xdotool type --delay 150 "."; want="Hello questions." ;;
      letter) xdotool type --delay 150 "x"; want="Hello questions x" ;;
      backspace) xdotool key BackSpace; want="Hello questions" ;;
    esac
    wait_for 6 text_is "$want" || true
    check "the space Tab added: $what typed next gives [$want]" "$want" "$(box_text)"
  done
  printf '{"space_after": false}' >"$work/grayling/desktop.json"
  sleep 1.8
  start_box
  type_slowly "Hello ques"
  wait_for 6 pre_is "tions about" || true
  xdotool key Tab
  wait_for 4 text_is "Hello questions" || true
  check "with the setting off Tab puts in no space" "Hello questions" "$(box_text)"
  check "and the next word keeps its space" " about" "$(box_pre)"
  rm -f "$work/grayling/desktop.json"
  sleep 1.8

  # 2. Letters that continue the grey text, typed through.
  start_box
  type_slowly "Hello ques"
  wait_for 6 pre_is "tions about" || true
  xdotool type --delay 150 "tio"
  # (what is checked is waited for in the box's own report: the program's text lags behind the keys on a slow computer, and the grey text is cut at once)
  wait_for 6 pre_is "ns about" || true
  wait_for 6 text_is "Hello questio" || true
  check "typed-through letters shorten the grey text" "ns about" "$(box_pre)"
  check "and are in the box" "Hello questio" "$(box_text)"
  xdotool type --delay 150 "x"
  wait_for 6 pre_is "" || true
  wait_for 6 text_is "Hello questiox" || true
  check "a letter that does not continue it hides it" "" "$(box_pre)"
  check "and is typed" "Hello questiox" "$(box_text)"

  # 2b. A burst of keys, 8, 4 and 0 ms apart (more than a hundred a second): what shows is cut or hidden at once, an answer made for text from before a key
  # is dropped, and Tab takes a word only when it fits the text as it is. After the burst the word shows and Tab puts it in once; at no moment is a
  # letter twice or a pre-edit over text it does not belong to (check_events.py reads the box's own log of every change).
  for d in 8 4 0; do
    for round in 1 2 3; do
      start_box
      xdotool type --delay "$d" "Hello ques"
      # the box's own report of the text first: on a slow computer it is behind the keys, and a grey text over older text must not end this wait
      wait_for 10 text_is "Hello ques" || true
      wait_for 6 pre_is "tions about" || true
      check "burst at $d ms ($round): the text is what was typed" "Hello ques" "$(box_text)"
      check "burst at $d ms ($round): the grey text shows after it" "tions about" "$(box_pre)"
      xdotool key Tab
      wait_for 4 text_is "Hello questions " || true
      check "burst at $d ms ($round): Tab puts the word in once" "Hello questions " "$(box_text)"
      check "burst at $d ms ($round): nothing doubled or stale in any moment" ok "$("$py" "$here/check_events.py" "$boxdir/events.log" "Hello ques" questions 2>&1)"
    done
  done

  # 3. Esc hides it, and the text is untouched.
  start_box
  type_slowly "see you tomor"
  wait_for 6 pre_is "row at" || true
  check "a second suggestion shows" "row at" "$(box_pre)"
  shot 03-before-escape
  xdotool key Escape
  wait_for 4 pre_is "" || true
  check "Esc hides the grey text" "" "$(box_pre)"
  check "Esc leaves the text" "see you tomor" "$(box_text)"

  # 3b. The grey word never becomes text by itself: whatever moves the focus or the caret leaves what was typed as it was (read from the program after a second).
  for what in click left home focus ctrl_a ctrl_return; do
    start_box
    type_slowly "Hello ques"
    wait_for 6 pre_is "tions about" || true
    case $what in
      click) xdotool mousemove --window "$wid" 60 47; sleep 0.2; xdotool click 1 ;;
      left) xdotool key Left ;;
      home) xdotool key Home ;;
      focus) # another window (a box of its own) takes the focus, and the first one has it back
        "$py" "$here/gtk_box.py" "$work/other-box" >/dev/null 2>&1 &
        otherpid=$!
        wait_for 15 test -f "$work/other-box/ready" || true
        sleep 1; xdotool windowfocus "$(xdotool search --pid "$otherpid" | tail -1)"; sleep 1
        xdotool windowfocus "$wid"; kill -9 "$otherpid" 2>/dev/null || true; rm -rf "$work/other-box" ;;
      ctrl_a) xdotool key ctrl+a ;;
      ctrl_return) xdotool key ctrl+Return ;;
    esac
    sleep 1.2
    check "the grey word does not become text ($what)" "Hello ques" "$(box_text)"
  done

  # 4. Tab with nothing showing is the program's: a text view types a tab.
  start_box --textview
  type_slowly "nothing"
  sleep 0.6
  check "no grey text for text the brain does not know" "" "$(box_pre)"
  xdotool key Tab
  wait_for 4 text_is "$(printf 'nothing\t')" || true
  check "Tab with nothing showing types a tab" "$(printf 'nothing\t')" "$(box_text)"

  # 5. A typo: the chip, and Tab puts the right word in place of the wrong one.
  start_box
  type_slowly "I definately "
  sleep 1.2
  for w in $(xdotool search --onlyvisible --name "" 2>/dev/null); do say "      window $w: $(xdotool getwindowname "$w" 2>/dev/null) $(xdotool getwindowgeometry --shell "$w" 2>/dev/null | tr '\n' ' ')"; done
  say "      panel running: $(pgrep -f ibus-ui-gtk3 | head -1)"
  shot 04-typo-chip
  xdotool key Tab
  wait_for 5 text_is "I definitely " || true
  check "Tab fixes the typo (the right characters are replaced)" "I definitely " "$(box_text)"

  # 5b. Whole sentences (a preview, off when installed): with the setting on, a finished sentence is corrected, one chip shows the corrected sentence
  # with its changes marked (the panel's auxiliary text with styled stretches: the trace says how many), Tab replaces the sentence and keeps what
  # followed it, Esc dismisses it for good, and "Improve" on its shortcut (Super+Shift+G) rewrites the sentence just written.
  sentence="i will definately recieve teh message."
  fixed="I will definitely receive the message."
  # Off by default: the same sentence shows no chip and asks the host for nothing.
  tmark=$(wc -c <"$trace")
  start_box
  type_slowly "$sentence "
  sleep 1.2
  check "whole sentences are off when installed: nothing is asked of the host" 0 "$(trace_count 'host correct')"
  # (Its two typos the words' own check knows are one set, the typos alone: the chip with two marked and nothing of the engine's changes.)
  check "and the chip is that of the typos alone, with no change of the engine's in it" 0 "$(trace_count 'marked=4')"
  check "(the two typos are marked)" 1 "$(trace_count 'marked=2')"
  printf '{"fix_sentences": true}' >"$work/grayling/desktop.json"
  sleep 1.8
  # On: the chip, with the 4 changed stretches marked; the text is untouched until Tab.
  tmark=$(wc -c <"$trace")
  start_box
  type_slowly "$sentence "
  # (The harness brain corrects `i` and `recieve` and leaves `definately` and `teh` to the words' own check: the 4 marks are one set of both.)
  if wait_for 8 trace_has 'aux chars=[0-9]* marked=4'; then say "PASS  the corrected sentence is on the chip, with its 4 changes marked (the engine's two and the two typos it left)"; else say "FAIL  no chip for the sentence: $(tail -c 600 "$trace" | tr '\n' ' ')"; fails=$((fails + 1)); fi
  check "the sentence was asked about once" 1 "$(trace_count 'host correct')"
  check "what was typed is in the box until Tab" "$sentence " "$(box_text)"
  shot 05-sentence-chip
  xdotool key Tab
  wait_for 5 text_is "$fixed " || true
  check "one Tab fixes the grammar slip and the three typos, and keeps the space after the sentence" "$fixed " "$(box_text)"
  # Esc: the sentence is left as it was, the chip goes, and Tab is the program's again (a text view types a tab). (A sentence without a word that the
  # harness brain also knows as a typo, so that no chip of a single word is there to take the place of the sentence's.)
  esc="i will recieve the message."
  start_box --textview
  tmark=$(wc -c <"$trace")
  type_slowly "$esc "
  if wait_for 8 trace_has 'aux chars=[0-9]* marked=2'; then say "PASS  the chip shows for a sentence in a text view as well"; else say "FAIL  no chip for the sentence in a text view"; fails=$((fails + 1)); fi
  tmark=$(wc -c <"$trace")
  xdotool key Escape
  if wait_for 4 trace_has 'aux hidden'; then say "PASS  Esc hides the chip"; else say "FAIL  Esc did not hide the chip"; fails=$((fails + 1)); fi
  check "and leaves the sentence" "$esc " "$(box_text)"
  xdotool key Tab
  wait_for 4 text_is "$(printf '%s \t' "$esc")" || true
  check "and Tab is the program's again" "$(printf '%s \t' "$esc")" "$(box_text)"
  # Several typos alone take one Tab as well: with whole sentences off, a finished sentence with two words typed wrong is one chip with both fixes
  # (nothing is asked of the host), one Tab puts both right and Esc dismisses both (no chip of a single word comes back).
  printf '{"fix_sentences": false}' >"$work/grayling/desktop.json"
  sleep 1.8
  typos="I definately wrote teh message."
  tmark=$(wc -c <"$trace")
  start_box
  type_slowly "$typos "
  if wait_for 8 trace_has 'aux chars=[0-9]* marked=2'; then say "PASS  two typos in a finished sentence are one chip with both marked, with whole sentences off"; else say "FAIL  no chip for two typos in a sentence: $(tail -c 600 "$trace" | tr '\n' ' ')"; fails=$((fails + 1)); fi
  check "and nothing was asked of the host" 0 "$(trace_count 'host correct')"
  xdotool key Tab
  wait_for 5 text_is "I definitely wrote the message. " || true
  check "one Tab puts both typos right" "I definitely wrote the message. " "$(box_text)"
  start_box --textview
  tmark=$(wc -c <"$trace")
  type_slowly "$typos "
  wait_for 8 trace_has 'aux chars=[0-9]* marked=2' || true
  tmark=$(wc -c <"$trace")
  xdotool key Escape
  if wait_for 4 trace_has 'aux hidden'; then say "PASS  Esc hides the chip of the two typos"; else say "FAIL  Esc did not hide the chip of the two typos"; fails=$((fails + 1)); fi
  sleep 1.2
  check "and no chip of a single word comes back" 0 "$(trace_count 'aux chars=')"
  check "and the text is as typed" "$typos " "$(box_text)"
  printf '{"fix_sentences": true}' >"$work/grayling/desktop.json"
  sleep 1.8
  # Improve: asked for, on its shortcut, for the sentence just written.
  start_box
  type_slowly "That was a very good day. "
  sleep 0.8
  tmark=$(wc -c <"$trace")
  xdotool key super+shift+g
  # (a rewrite is shown whole, with none of it marked: the chip's text only)
  if wait_for 8 trace_has 'aux chars=[0-9]*$'; then say "PASS  Improve shows the rewrite on the chip"; else say "FAIL  no chip after the shortcut: $(tail -c 600 "$trace" | tr '\n' ' ')"; fails=$((fails + 1)); fi
  check "the shortcut is not typed" "That was a very good day. " "$(box_text)"
  xdotool key Tab
  wait_for 5 text_is "That was a great day. " || true
  check "Tab puts the rewrite in" "That was a great day. " "$(box_text)"
  # A password box: nothing is asked, nothing shows.
  tmark=$(wc -c <"$trace")
  start_box --password
  type_slowly "$sentence "
  sleep 1.2
  check "a password box: the sentence is not sent to the host" 0 "$(trace_count 'host correct')"
  check "a password box: no chip" 0 "$(trace_count 'marked=')"
  check "a password box: Tab is not taken" "$sentence " "$(box_text)"
  xdotool key Tab
  sleep 0.3
  check "a password box: Tab leaves the sentence as typed" "$sentence " "$(box_text)"
  # Off again: nothing, and the shortcut is the program's.
  rm -f "$work/grayling/desktop.json"
  sleep 1.8
  tmark=$(wc -c <"$trace")
  start_box
  type_slowly "$sentence "
  sleep 1.2
  check "with the setting off again: no chip" 0 "$(trace_count 'marked=')"
  check "and nothing asked" 0 "$(trace_count 'host correct')"

  # 6. Dead keys and Compose keep working.
  start_box
  xdotool key dead_acute
  xdotool key e
  wait_for 3 text_is "é" || true
  check "dead_acute then e is é" "é" "$(box_text)"
  xdotool key Multi_key
  xdotool key apostrophe
  xdotool key a
  wait_for 3 text_is "éá" || true
  check "Compose ' a is á" "éá" "$(box_text)"
  xdotool key dead_diaeresis
  xdotool key u
  wait_for 3 text_is "éáü" || true
  check "dead_diaeresis then u is ü" "éáü" "$(box_text)"
  xdotool key Multi_key
  xdotool key o
  xdotool key e
  wait_for 3 text_is "éáüœ" || true
  check "Compose o e is œ" "éáüœ" "$(box_text)"
  # Dead keys while grey text shows: the grey text steps aside and the accented letter is typed.
  start_box
  type_slowly "Hello ques"
  wait_for 6 pre_is "tions about" || true
  xdotool key dead_acute
  xdotool key e
  wait_for 4 text_is "Hello quesé" || true
  check "a dead key while grey text shows" "Hello quesé" "$(box_text)"
  check "and the grey text is gone" "" "$(box_pre)"

  # 7. Boxes that are left alone.
  start_box --password
  type_slowly "Hello ques"
  sleep 1
  check "a password box shows nothing" "" "$(box_pre)"
  check "and holds what was typed" "Hello ques" "$(box_text)"
  xdotool key Tab
  sleep 0.3
  check "and Tab is not taken there" "Hello ques" "$(box_text)"
  start_box --pin
  type_slowly "Hello ques"
  sleep 1
  check "a PIN box shows nothing" "" "$(box_pre)"

  # 8. Focus moves: nothing is left grey and nothing is committed.
  start_box
  type_slowly "Hello ques"
  wait_for 6 pre_is "tions about" || true
  xdotool key alt+Tab 2>/dev/null || true
  kill -9 "$boxpid" 2>/dev/null || true; wait "$boxpid" 2>/dev/null || true; boxpid=""
  sleep 0.3
  check "the engine is still there after a box goes" grayling "$(ibus engine)"
  start_box
  type_slowly "tomor"
  wait_for 6 pre_is "row at" || true
  check "a fresh box gets suggestions again" "row at" "$(box_pre)"

  # 9. A screen reader runs (the accessibility bus says so, as Orca does): nothing shows and Tab stays Tab (docs/accessibility.md). The bus is a
  # fake one, a small program that owns org.a11y.Bus on this session bus and flips ScreenReaderEnabled when told. With "Suggest while a screen
  # reader is on" set, the grey text shows as before.
  mkdir -p "$work/a11y"
  "$py" "$here/a11y_bus.py" "$work/a11y" >"$work/a11y-bus.log" 2>&1 &
  a11ypid=$!
  if wait_for 10 test -f "$work/a11y/ready"; then
    printf 1 >"$work/a11y/set"
    sleep 1.2
    start_box
    type_slowly "Hello ques"
    sleep 1.2
    check "a screen reader runs: no grey text" "" "$(box_pre)"
    check "and what was typed is in the box" "Hello ques" "$(box_text)"
    start_box --textview
    type_slowly "Hello ques"
    sleep 0.8
    xdotool key Tab
    wait_for 4 text_is "$(printf 'Hello ques\t')" || true
    check "a screen reader runs: Tab stays Tab" "$(printf 'Hello ques\t')" "$(box_text)"
    # The person allows suggestions with a screen reader (the settings file is looked at every second).
    printf '{"with_screen_reader": true}' >"$work/grayling/desktop.json"
    sleep 1.8
    start_box
    type_slowly "Hello ques"
    if wait_for 6 pre_is "tions about"; then say "PASS  a screen reader runs and the setting is on: the grey text shows"; else say "FAIL  no grey text with the setting on: [$(box_pre)]"; fails=$((fails + 1)); fi
    # And the screen reader goes: as before, the setting off again.
    rm -f "$work/grayling/desktop.json"
    printf 0 >"$work/a11y/set"
    sleep 1.8
    start_box
    type_slowly "Hello ques"
    if wait_for 6 pre_is "tions about"; then say "PASS  the screen reader is gone: the grey text shows"; else say "FAIL  no grey text after the screen reader went: [$(box_pre)]"; fails=$((fails + 1)); fi
  else
    say "FAIL  the fake accessibility bus did not start: $(tail -3 "$work/a11y-bus.log")"
    fails=$((fails + 1))
  fi
  kill -9 "$a11ypid" 2>/dev/null || true

  [ -z "$boxpid" ] || kill -9 "$boxpid" 2>/dev/null || true
  kill -9 "$daemon" 2>/dev/null || true
  cp "$work/ibus-daemon.log" "$out/ibus-daemon.log" 2>/dev/null || true
  [ -z "${GRAYLING_E2E_TRACE:-}" ] || cp "$trace" "$out/engine-trace.txt" 2>/dev/null || true
  if [ "$fails" -eq 0 ]; then say "ALL PASSED"; exit 0; else say "$fails FAILED"; exit 1; fi
fi

# ---- the outer part: tools, binary, display, session ------------------------------------------------------------------------------

if ! complete_set; then
  [ -d "$root/usr/bin" ] || fetch_root
  use_root
fi
complete_set || { echo "ibus.sh: still missing tools (ibus-daemon, xdotool, xwd, Xvfb, dbus-run-session, setxkbmap, python3-gi with GTK 3)" >&2; exit 3; }
py=$(pick_python)

if [ -z "$binary" ]; then
  ( cd "$repo" && cargo build -p grayling-ibus >&2 )
  binary="${CARGO_TARGET_DIR:-$repo/target}/debug/grayling-ibus"
fi
[ -x "$binary" ] || { echo "ibus.sh: $binary is not there" >&2; exit 3; }
binary=$(cd "$(dirname "$binary")" && pwd)/$(basename "$binary")

work=$(mktemp -d "${TMPDIR:-/tmp}/grayling-ibus-e2e.XXXXXX")
mkdir -p "$work/home" "$work/run" "$work/components" "$out"
chmod 700 "$work/run"
xpid=""
cleanup() {
  [ -z "$xpid" ] || kill -9 "$xpid" 2>/dev/null || true
  [ -n "${GRAYLING_E2E_KEEP:-}" ] || rm -rf "$work"
}
trap cleanup EXIT INT TERM

# The component file: our program, with the harness brain.
"$binary" --xml >"$work/components/grayling.xml"
export IBUS_COMPONENT_PATH="$work/components"

# A home of its own: nothing of the real ~/.config, ~/.local/share/grayling or the engine host is touched.
export HOME="$work/home" XDG_CONFIG_HOME="$work/home/.config" XDG_DATA_HOME="$work/home/.local/share" XDG_CACHE_HOME="$work/home/.cache"
export XDG_RUNTIME_DIR="$work/run" GRAYLING_HOME="$work/grayling" GRAYLING_FAKE_LINK=1 GRAYLING=on
export GRAYLING_IBUS_TRACE="$work/trace.txt"
unset IBUS_ADDRESS IBUS_ADDRESS_FILE WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export GTK_IM_MODULE=ibus QT_IM_MODULE=ibus XMODIFIERS=@im=ibus
# Dark, as the pictures of apps are (the Adwaita theme is built into GTK).
export GTK_THEME=Adwaita:dark NO_AT_BRIDGE=1 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11
# GSettings in memory (nothing of the real dconf is read or written); the schemas of the unpacked IBus are compiled in the work folder.
export GSETTINGS_BACKEND=memory
if [ -d "$root/usr/share/glib-2.0/schemas" ] && command -v glib-compile-schemas >/dev/null 2>&1; then
  mkdir -p "$work/schemas"
  cp "$root"/usr/share/glib-2.0/schemas/*.xml "$work/schemas/" 2>/dev/null || true
  glib-compile-schemas "$work/schemas" 2>/dev/null || true
  export GSETTINGS_SCHEMA_DIR="$work/schemas${GSETTINGS_SCHEMA_DIR:+:$GSETTINGS_SCHEMA_DIR}"
fi
if [ -n "${immodule:-}" ]; then
  # The IBus module of the unpacked GTK: a cache file of its own names it.
  cat >"$work/immodules.cache" <<EOF
"$immodule"
"ibus" "IBus (Intelligent Input Bus)" "ibus" "/usr/share/locale" "ja:ko:zh"

EOF
  export GTK_IM_MODULE_FILE="$work/immodules.cache"
fi

# The display: Xvfb picks a free number.
Xvfb -displayfd 5 -screen 0 1024x600x24 -nolisten tcp 5>"$work/display" >"$work/xvfb.log" 2>&1 &
xpid=$!
n=50; while [ ! -s "$work/display" ] && [ $n -gt 0 ]; do sleep 0.1; n=$((n - 1)); done
[ -s "$work/display" ] || { echo "ibus.sh: Xvfb did not start" >&2; exit 3; }
export DISPLAY=":$(cat "$work/display")"

export here work out root py
GRAYLING_IBUS_VERSION="${GRAYLING_IBUS_VERSION:-}"
[ -n "$GRAYLING_IBUS_VERSION" ] || unset GRAYLING_IBUS_VERSION
set +e
dbus-run-session -- sh "$here/ibus.sh" --inner --out "$out" --root "$root" --binary "$binary"
status=$?
set -e
cp "$work/box.log" "$out/gtk-box.log" 2>/dev/null || true
exit $status
