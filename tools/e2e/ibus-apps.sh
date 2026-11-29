#!/bin/sh
# Which programs the input method works in: a real ibus-daemon (IBus 1.5.29) and, one after the other, a program of each toolkit that talks to IBus, in the image of
# tools/e2e/ibus-apps.Dockerfile (Xvfb, openbox, xdotool, the programs). For each: grey text shows, Tab takes it once, a typo's word shows (and Tab puts it
# right), a password field shows nothing, the cursor's place is right. The engine host is the harness brain (GRAYLING_FAKE_LINK=1: `ques` becomes
# `questions about`, `wrold ` is a typo for `world`); the engine writes what it sent and was told (counts and places, never a text or a key) to
# GRAYLING_IBUS_TRACE, which is how "shows" is told next to the pictures (the pixels that Esc changes, and the program's own report of its pre-edit).
#
#   docker build -t gray-ibus-apps -f tools/e2e/ibus-apps.Dockerfile tools/e2e
#   docker run --rm --init -u $(id -u):$(id -g) -v /tmp:/tmp -v $PWD:$PWD -w $PWD -e HOME=/tmp/gray-home gray-ibus-apps \
#       tools/e2e/ibus-apps.sh --binary /tmp/gray-target/debug/grayling-ibus --out /tmp/gray-apps-out [--programs gtk3,gtk4,qt5,qt6,firefox,chrome,electron,writer,writer-x11,mousepad,gedit]
#
# The Electron row needs the binary of `npm i electron` (GRAYLING_ELECTRON, else /tmp/gray-electron/node_modules/electron/dist/electron; a folder with `npm init -y && npm i electron`).
#
# Writes `<out>/apps.md` (the table), a picture of each program with the grey text showing and with a typo's word, and the engine's trace of each.
set -u

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out="$repo/target/e2e-apps"
binary=""
programs="gtk3,gtk4,qt5,qt6,firefox,chrome,electron,writer,writer-x11,mousepad,gedit"
inner=no
leaves=yes
suggest=""
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out=$2; shift 2 ;;
    --binary) binary=$2; shift 2 ;;
    --programs) programs=$2; shift 2 ;;
    --leaves) leaves=$2; shift 2 ;;
    --suggest) suggest=$2; shift 2 ;;
    --inner) inner=yes; shift ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done

# ---- inside Xvfb and the private session ------------------------------------------------------------------------------------------

if [ "$inner" = yes ]; then
  say() { printf '%s\n' "$*"; }
  trace="$work/trace.txt"
  : >"$trace"
  mark=0
  tr_new() { tail -c +$((mark + 1)) "$trace" 2>/dev/null; }
  count_new() { tr_new | grep -c "$1" || true; }
  wait_for() { # seconds, command...
    n=$(( $1 * 10 )); shift
    while [ "$n" -gt 0 ]; do
      if "$@" >/dev/null 2>&1; then return 0; fi
      sleep 0.1; n=$((n - 1))
    done
    return 1
  }
  have_pre() { [ "$(count_new 'preedit chars=')" -gt 0 ]; }
  have_aux() { [ "$(count_new 'aux chars=')" -gt 0 ]; }
  shot() { xwd -root -display "$DISPLAY" >"$1"; }
  type_slowly() { xdotool type --delay 130 -- "$1"; }

  # The daemon: only our engine, the panel when there is one, XIM when ibus-x11 is there.
  panel=disable
  [ -x /usr/libexec/ibus-ui-gtk3 ] && panel=/usr/libexec/ibus-ui-gtk3
  xim=""
  [ -x /usr/libexec/ibus-x11 ] && xim="--xim"
  # The panel (ibus-ui-gtk3) draws the popup (the auxiliary text) near the cursor; it aborts at start when the engines it is to preload are not in GSettings, so they are set there (the
  # backend is a file of the private home) and the daemon takes the in-memory configuration.
  gsettings set org.freedesktop.ibus.general preload-engines "['xkb:us::eng', 'grayling']" 2>/dev/null || true
  conf=disable; [ -x /usr/libexec/ibus-memconf ] && conf=/usr/libexec/ibus-memconf
  # shellcheck disable=SC2086
  ibus-daemon $xim --panel disable --emoji-extension disable --config "$conf" --cache none >"$work/ibus-daemon.log" 2>&1 &
  daemon=$!
  wait_for 20 ibus address || { say "FAIL  ibus-daemon did not start"; exit 1; }
  panelpid=""
  if [ "$panel" != disable ]; then "$panel" >"$work/panel.log" 2>&1 & panelpid=$!; sleep 2; fi
  setxkbmap -display "$DISPLAY" -layout us
  ibus engine grayling >/dev/null 2>&1 || true
  engine_is() { [ "$(ibus engine 2>/dev/null)" = grayling ]; }
  wait_for 20 engine_is || { say "FAIL  the engine cannot be activated"; exit 1; }
  say "using $(ibus version), panel: $panel, xim: ${xim:-no}"

  python3 "$here/apps/page_server.py" "$work/port" "$work/page-events.jsonl" &
  pageserver=$!
  wait_for 10 test -s "$work/port"
  url="http://127.0.0.1:$(cat "$work/port")/"
  : >"$work/page-events.jsonl"

  mkdir -p "$out"
  rm -f "$work/rows.txt"

  boxn=0
  boxdir=""
  procpid=""
  wid=""
  ww=400; wh=200
  stop_program() {
    [ -z "$procpid" ] || { kill -9 "$procpid" 2>/dev/null || true; wait "$procpid" 2>/dev/null || true; }
    procpid=""
    pkill -9 -u "$(id -u)" -f "oosplash|soffice.bin" 2>/dev/null || true
    sleep 0.5
  }
  # launch PATTERN COMMAND...: the program with the focus; its window in $wid, its size in $ww and $wh.
  launch() {
    pattern=$1; shift
    stop_program
    "$@" >"$work/program.log" 2>&1 &
    procpid=$!
    wid=""
    n=1200
    while [ "$n" -gt 0 ] && [ -z "$wid" ]; do
      wid=$(xdotool search --onlyvisible --name "$pattern" 2>/dev/null | tail -1)
      [ -n "$wid" ] || wid=$(xdotool search --onlyvisible --class "${LCLASS:-$pattern}" 2>/dev/null | tail -1)
      [ -n "$wid" ] && break
      [ $((n % 50)) -eq 0 ] && echo "$((1200 - n)) tries: windows: $(for w in $(xdotool search --onlyvisible --name '' 2>/dev/null); do xdotool getwindowname "$w" 2>/dev/null; done | tr '\n' ';')" >>"$work/launch.log"
      sleep 0.2; n=$((n - 1))
    done
    [ -n "$wid" ] || { say "      (no window named $pattern: $(tail -2 "$work/program.log" | tr '\n' ' '); launch log: $(tail -3 "$work/launch.log" 2>/dev/null | tr '\n' ' '))"; return 1; }
    sleep 3
    xdotool windowmove "$wid" 0 0 2>/dev/null || true
    xdotool windowactivate --sync "$wid" 2>/dev/null || true
    xdotool windowfocus "$wid" 2>/dev/null || true
    geo=$(xdotool getwindowgeometry --shell "$wid" 2>/dev/null)
    ww=$(echo "$geo" | sed -n 's/^WIDTH=//p'); wh=$(echo "$geo" | sed -n 's/^HEIGHT=//p')
    return 0
  }
  click_in() { # a click in the text area: x and y in the window
    xdotool mousemove "$1" "$2"
    sleep 0.2
    xdotool click 1
    sleep 0.5
  }
  # The text of the box: its own file when it has one, else what the page reported, else the clipboard.
  readback() {
    if [ -f "$boxdir/text" ]; then cat "$boxdir/text"; return; fi
    if [ "$kind" = web ]; then web_value "$webbox"; return; fi
    xdotool key ctrl+a; sleep 0.2; xdotool key ctrl+c; sleep 0.7
    xclip -selection clipboard -o 2>/dev/null
    xdotool key ctrl+End; sleep 0.2
  }
  web_value() { # the last value the page reported for a box
    python3 - "$1" "$work/page-events.jsonl" <<'PY'
import json, sys
v = ''
for l in open(sys.argv[2]):
    try:
        e = json.loads(l)
    except ValueError:
        continue
    if e.get('box') == sys.argv[1] and 'value' in e and e.get('k') == 'input':
        v = e['value']
print(v)
PY
  }
  web_focus() { # the box the page said last got the focus
    python3 - "$work/page-events.jsonl" <<'PY'
import json, sys
v = ''
for l in open(sys.argv[1]):
    try:
        e = json.loads(l)
    except ValueError:
        continue
    if e.get('k') == 'focus':
        v = e.get('box', '')
print(v)
PY
  }
  focus_pw() { # Tab on until the page's password input has the focus
    n=6
    while [ "$n" -gt 0 ] && [ "$(web_focus)" != pw ]; do xdotool key Tab; sleep 0.5; n=$((n - 1)); done
    [ "$(web_focus)" = pw ]
  }
  web_pre() { # the last composition the page reported for a box
    python3 - "$1" "$work/page-events.jsonl" <<'PY'
import json, sys
v = ''
for l in open(sys.argv[2]):
    try:
        e = json.loads(l)
    except ValueError:
        continue
    if e.get('k') == 'composition' and e.get('box') == sys.argv[1]:
        v = e.get('data', '')
print(v)
PY
  }
  trim() { printf '%s' "$1" | tr -d '\r' | sed 's/[[:space:]]*$//'; }

  # start ID [password]: the program, as a fresh one.
  firefox_profile() {
    d="$work/ffprofile$boxn"; mkdir -p "$d"
    printf '%s\n' 'user_pref("browser.shell.checkDefaultBrowser", false);' 'user_pref("browser.startup.homepage_override.mstone", "ignore");' \
      'user_pref("datareporting.policy.dataSubmissionEnabled", false);' 'user_pref("browser.tabs.warnOnClose", false);' 'user_pref("app.update.enabled", false);' \
      'user_pref("browser.aboutwelcome.enabled", false);' 'user_pref("browser.startup.page", 0);' 'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);' \
      'user_pref("security.sandbox.content.level", 0);' 'user_pref("gfx.webrender.software", true);' 'user_pref("layers.acceleration.disabled", true);' \
      'user_pref("browser.preonboarding.enabled", false);' 'user_pref("browser.termsofuse.prompted", true);' >"$d/user.js"
    echo "$d"
  }
  office_profile() {
    d="$work/lo$boxn/user"; mkdir -p "$d"
    cat >"$d/registrymodifications.xcu" <<'XCU'
<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="ShowTipOfTheDay" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="FirstRun" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/AutoFunction/Completion"><prop oor:name="Enable" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/AutoFunction/Format/Option"><prop oor:name="UseReplacementTable" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/AutoFunction/Format/Option"><prop oor:name="CapitalizeStartSentence" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/AutoFunction/Format/Option"><prop oor:name="TwoCapitalsAtStart" oor:op="fuse"><value>false</value></prop></item>
</oor:items>
XCU
    echo "$work/lo$boxn"
  }
  start() {
    id=$1; pwflag=${2:-}
    boxn=$((boxn + 1)); boxdir="$work/box$boxn"; rm -rf "$boxdir"; mkdir -p "$boxdir"
    twoflag=""; [ -z "$pwflag" ] && twoflag=--two
    case $id in
      gtk3) launch "Grayling test box" python3 "$here/gtk_box.py" "$boxdir" $pwflag $twoflag ;;
      gtk4) launch "Grayling test box" python3 "$here/apps/gtk4_box.py" "$boxdir" $pwflag $twoflag ;;
      qt5) launch "Grayling test box" env QT_QPA_PLATFORM=xcb python3 "$here/apps/qt_box.py" 5 "$boxdir" $pwflag $twoflag ;;
      qt6) launch "Grayling test box" env QT_QPA_PLATFORM=xcb python3 "$here/apps/qt_box.py" 6 "$boxdir" $pwflag $twoflag ;;
      firefox) LCLASS=firefox launch "Grayling test page" env MOZ_ENABLE_WAYLAND=0 MOZ_DBUS_REMOTE=0 MOZ_DISABLE_CONTENT_SANDBOX=1 \
                 firefox --no-remote --kiosk --profile "$(firefox_profile)" "$url" ;;
      chrome4) LCLASS=graychrome launch "Grayling test page" google-chrome --gtk-version=4 --no-sandbox --disable-gpu --no-first-run --no-default-browser-check \
                 --user-data-dir="$work/chrome$boxn" --class=graychrome "$url" ;;
      chrome) LCLASS=graychrome launch "Grayling test page" google-chrome --no-sandbox --disable-gpu --no-first-run --no-default-browser-check \
                 --user-data-dir="$work/chrome$boxn" --class=graychrome "$url" ;;
      electron) LCLASS=electron launch "Grayling test page" "${GRAYLING_ELECTRON:-/tmp/gray-electron/node_modules/electron/dist/electron}" --no-sandbox \
                 --user-data-dir="$work/electron$boxn" "$here/electron-app" "$url" ;;
      writer) LCLASS=libreoffice-writer launch "LibreOffice Writer" env SAL_USE_VCLPLUGIN=gtk3 soffice --writer --norestore --nologo \
                 "-env:UserInstallation=file://$(office_profile)" ;;
      writer-x11) LCLASS=libreoffice-writer launch "LibreOffice Writer" env SAL_USE_VCLPLUGIN=gen soffice --writer --norestore --nologo \
                 "-env:UserInstallation=file://$(office_profile)" ;;
      mousepad) launch "Mousepad" mousepad ;;
      gedit) launch "gedit" gedit ;;
    esac
  }

  # drive ID NAME KIND PASSWORD: KIND box (own text and pre-edit files), web (the page's reports) or office (clipboard and pictures only);
  # PASSWORD: flag (the program started again with --password), web (the page's password input, by Tab) or no.
  drive() {
    id=$1; name=$2; kind=$3; pw=$4
    say "== $name"
    grey=""; tab=""; typo=""; pass=""; cursor=""; webbox=t
    : >"$work/page-events.jsonl"
    if [ "$leaves" = only ]; then
      if start "$id"; then
        [ "$kind" = web ] && sleep 3
        leaves "$id" "$name" "$kind"
      else echo "$name|did not start" >>"$work/leave-rows.txt"; fi
      return
    fi
    if ! start "$id"; then
      echo "$name|did not start|||||" >>"$work/rows.txt"
      return
    fi
    mark=$(wc -c <"$trace")
    pmark=$mark
    case $kind in
      web) sleep 3 ;;
      *) click_in $((ww / 2)) $((wh / 3)) ;;
    esac
    type_slowly "Hello ques"
    wait_for 8 have_pre
    sent=$(( $(count_new 'preedit chars=') + $(count_new 'aux chars=') ))
    sleep 0.8
    shot "$work/a.xwd"
    pre=""
    [ -f "$boxdir/preedit" ] && pre=$(cat "$boxdir/preedit")
    [ "$kind" = web ] && pre=$(web_pre t)
    python3 "$here/xwd2png.py" "$out/$id-grey.png" 0 0 "$ww" "$wh" <"$work/a.xwd"
    # The popup of the input method is a window of its own near the cursor, outside the program's: a picture of the whole screen when it is what shows.
    [ "$suggest" = preedit ] || python3 "$here/xwd2png.py" "$out/$id-screen.png" 0 0 1280 800 <"$work/a.xwd"
    xdotool key Escape; sleep 0.8
    shot "$work/b.xwd"
    diff=$(python3 "$here/xwd_diff.py" "$work/a.xwd" "$work/b.xwd" 0 0 "$ww" "$wh")
    if [ "$sent" -gt 0 ]; then
      if [ "$diff" -gt 120 ] || [ -n "$pre" ]; then grey="shows"; else grey="sent, not seen (diff $diff)"; fi
    else
      grey="nothing sent"
    fi
    [ -z "$pre" ] || grey="$grey [$pre]"
    say "      grey: $grey (pre-edit signals sent: $sent, pixels Esc changed: $diff)"
    # The cursor: where the program said it was while typing.
    carets=$(tr_new | sed -n 's/^[0-9]* caret //p')
    first=$(echo "$carets" | head -1); last=$(echo "$carets" | tail -1)
    set -- $first; fx=${1:-}; fy=${2:-}
    set -- $last; lx=${1:-}; ly=${2:-}
    if [ -n "$fx" ] && [ -n "$lx" ]; then
      if [ "$lx" -gt "$fx" ] && [ "$ly" -ge 0 ] && [ "$ly" -le "$wh" ] && [ "$lx" -le "$ww" ]; then
        cursor="right: x $fx → $lx, y $ly in a window of $ww×$wh"
      else
        cursor="odd: x $fx → $lx, y $fy → $ly in a window of $ww×$wh"
      fi
    else
      cursor="none sent"
    fi
    say "      cursor: $cursor"
    # Tab takes it once: the grey text again (the box emptied and the word typed again: Esc dismissed it for that text), then Tab.
    xdotool key ctrl+a; sleep 0.2; xdotool key BackSpace; sleep 0.6
    mark=$(wc -c <"$trace")
    type_slowly "Hello ques"
    wait_for 8 have_pre
    sleep 0.5
    xdotool key Tab
    sleep 1.5
    got=$(trim "$(readback)")
    if [ "$got" = "Hello questions" ]; then tab="yes"; else tab="no: [$got]"; fi
    say "      Tab: $tab"
    # A typo.
    xdotool key ctrl+a; sleep 0.2; xdotool key BackSpace; sleep 0.6
    mark=$(wc -c <"$trace")
    type_slowly "I wrold "
    wait_for 8 have_aux
    sentaux=$(count_new 'aux chars=')
    sleep 0.8
    shot "$work/c.xwd"
    python3 "$here/xwd2png.py" "$out/$id-typo.png" 0 0 "$ww" "$wh" <"$work/c.xwd"
    xdotool key Tab; sleep 1.5
    got=$(trim "$(readback)")
    blind=$(tr_new | grep -c 'blind=true' || true)
    if [ "$blind" -gt 0 ] && [ "$sentaux" -eq 0 ] && [ "$got" = "I wrold" ]; then typo="no fix offered (the program tells no text), the word and Tab left alone"
    elif [ "$sentaux" -eq 0 ] && [ "$got" = "I wrold" ] && case $id in writer*) true ;; *) false ;; esac; then typo="no fix offered (Writer deletes one character too many); suggestions stay"
    elif [ "$sentaux" -gt 0 ] && [ "$got" = "I world" ]; then typo="word sent; Tab puts it right"
    elif [ "$got" = "I world" ]; then typo="put right, no word sent"
    elif [ "$sentaux" -gt 0 ]; then typo="word sent; Tab did not fix: [$got]"
    else typo="no: [$got]"; fi
    say "      typo: $typo"
    cp "$trace" "$out/$id-trace.txt" 2>/dev/null || true
    # A password field.
    case $pw in
      no) pass="no password field in the program" ;;
      web)
        xdotool key ctrl+a; xdotool key BackSpace; sleep 0.3
        pmark=$(wc -c <"$trace")
        focus_pw || say "      (the password input did not get the focus)"
        sleep 0.5
        webbox=pw
        mark=$(wc -c <"$trace")
        kp0=$(tail -c +$((pmark + 1)) "$trace" | grep -o 'keys_passed=[0-9]*' | tail -1 | tr -dc 0-9)
        type_slowly "Hello ques"
        sleep 2
        shown=$(count_new 'preedit chars=')
        kp1=$(tr_new | grep -o 'keys_passed=[0-9]*' | tail -1 | tr -dc 0-9)
        asked=$(count_new 'host ask')
        # Keys that reached the engine: how far its count of passed keys grew (a context without IBus: not one) and what it asked the host.
        reached=$(( ${kp1:-${kp0:-0}} - ${kp0:-0} + asked ))
        purpose=$(tail -c +$((pmark + 1)) "$trace" | grep -c 'content purpose=8' || true)
        got=$(trim "$(web_value pw)")
        xdotool key Tab; sleep 0.5
        got2=$(trim "$(web_value pw)")
        if [ "$shown" -eq 0 ] && [ "$got2" = "$got" ]; then pass="shows nothing, Tab not taken (purpose password sent: $purpose; keys that reached the engine: $reached)"; else pass="WRONG: pre-edit $shown, [$got] → [$got2]"; fi
        # Chromium (and Electron) take a context without IBus for a password input: not one key may reach the engine.
        case $id in chrome*|electron) [ "$reached" -eq 0 ] || pass="WRONG: $reached keys reached the engine in a password input" ;; esac ;;
      flag)
        pmark=$(wc -c <"$trace")
        if start "$id" --password; then
          click_in $((ww / 2)) $((wh / 2))
          mark=$(wc -c <"$trace")
          type_slowly "Hello ques"
          sleep 2
          shown=$(count_new 'preedit chars=')
          purpose=$(tail -c +$((pmark + 1)) "$trace" | grep -c 'content purpose=8' || true)
          xdotool key Tab; sleep 0.5
          got=$(trim "$(cat "$boxdir/text" 2>/dev/null)")
          if [ "$shown" -eq 0 ] && [ "$got" = "Hello ques" ]; then pass="shows nothing, Tab not taken (purpose password sent: $purpose)"; else pass="WRONG: pre-edit $shown, text [$got]"; fi
        else
          pass="did not start"
        fi ;;
    esac
    say "      password: $pass"
    cp "$trace" "$out/$id-trace.txt" 2>/dev/null || true
    echo "$name|$grey|$tab|$typo|$pass|$cursor" >>"$work/rows.txt"
    if [ "$leaves" = yes ] && [ -n "$wid" ]; then
      : >"$work/page-events.jsonl"
      if start "$id" >/dev/null 2>&1; then
        [ "$kind" = web ] && sleep 3
        leaves "$id" "$name" "$kind"
      fi
    fi
  }


  # ---- the grey word must never become text: what moves the focus or the caret while it shows --------------------------------------
  # page_text BOX: the page's text without the composition (the page counts the composition in its value), and the composition, as two lines.
  page_text() {
    python3 - "$1" "$work/page-events.jsonl" <<'PY'
import json, sys
box, path = sys.argv[1:3]
value, comp = '', ''
for l in open(path):
    try:
        e = json.loads(l)
    except ValueError:
        continue
    if e.get('box') != box:
        continue
    if e.get('k') == 'composition':
        comp = e.get('data', '')
    if 'value' in e:
        value = e['value']
        if e.get('k') == 'input' and e.get('data') is None and not comp:
            pass
if comp and value.endswith(comp):
    value = value[: -len(comp)]
print(value)
print(comp)
PY
  }
  # page_point BOX FX FY: a point of a box of the page on the screen (the browser's frame is estimated from what the page says: see apps/page.html).
  page_point() {
    python3 - "$1" "$2" "$3" "$work/page-events.jsonl" <<'PY'
import json, sys
box, fx, fy, path = sys.argv[1], float(sys.argv[2]), float(sys.argv[3]), sys.argv[4]
lay = None
for l in open(path):
    try:
        e = json.loads(l)
    except ValueError:
        continue
    if e.get('k') == 'layout':
        lay = e
l, t, w, h = lay['boxes'][box]
if lay.get('mx') is not None:
    x0, y0 = lay['mx'], lay['my']
else:
    border = (lay['ow'] - lay['iw']) / 2
    x0, y0 = lay['sx'] + border, lay['sy'] + (lay['oh'] - lay['ih']) - border
print(int(x0 + l + w * fx), int(y0 + t + h * fy))
PY
  }
  win_focus() { xdotool windowactivate --sync "$wid" 2>/dev/null; xdotool windowfocus "$wid" 2>/dev/null; sleep 0.5; }
  # click_box N FX FY: a click in box N (1 or 2) at that fraction of its width and height (a program with one box: its window's middle).
  click_box() {
    n=$1; fx=${2:-0.5}; fy=${3:-0.5}
    case $kind in
      web)
        b=t; [ "$n" = 2 ] && b=line
        set -- $(page_point "$b" "$fx" "$fy"); xdotool mousemove "$1" "$2"; sleep 0.2; xdotool click 1 ;;
      box)
        if [ -s "$boxdir/layout" ]; then
          set -- $(cat "$boxdir/layout")
          if [ "$n" = 2 ]; then x=$3; y=$4; h=${6:-30}; else x=$1; y=$2; h=${5:-30}; fi
          # a click in the text: near the left and on the first line (a text edit has its first line at the top)
          [ "$fx" = 0.5 ] || { x=$(( x * 2 * 15 / 100 + 5 )); y=$(( y - h / 2 + 14 )); }
        else x=$((ww / 2)); y=$((wh / 2)); fi
        xdotool mousemove --window "$wid" "$x" "$y"; sleep 0.2; xdotool click 1 ;;
      *) xdotool mousemove --window "$wid" $((ww / 2)) $((wh / 3)); sleep 0.2; xdotool click 1 ;;
    esac
    sleep 0.6
  }
  cur_text() {
    case $kind in
      box) cat "$boxdir/text" 2>/dev/null ;;
      web) page_text t | sed -n 1p ;;
      *) win_focus; readback ;;
    esac
  }
  cur_pre() {
    case $kind in
      box) cat "$boxdir/preedit" 2>/dev/null ;;
      web) page_text t | sed -n 2p ;;
      *) echo "" ;;
    esac
  }
  # arm: the box has the focus and holds "Hello ques" with the grey word showing.
  arm() {
    win_focus
    click_box 1
    xdotool key ctrl+a; sleep 0.2; xdotool key BackSpace; sleep 0.6
    mark=$(wc -c <"$trace")
    type_slowly "Hello ques"
    wait_for 8 have_pre
    sleep 0.7
    armed=$(( $(count_new 'preedit chars=[1-9]') + $(count_new 'aux chars=[1-9]') ))
    [ "$armed" -gt 0 ]
  }
  # verdict: after a second, the text must be what was typed; a grey word still drawn is told too.
  # popup_up: the panel's popup (a window of ibus-ui-gtk3 that is more than a dot) is on the screen.
  popup_up() {
    for w in $(xdotool search --onlyvisible --class ibus-ui-gtk3 2>/dev/null); do
      g=$(xdotool getwindowgeometry --shell "$w" 2>/dev/null)
      gw=$(echo "$g" | sed -n 's/^WIDTH=//p'); gh=$(echo "$g" | sed -n 's/^HEIGHT=//p')
      [ "${gw:-0}" -gt 40 ] && [ "${gh:-0}" -gt 15 ] && return 0
    done
    return 1
  }
  verdict() {
    sleep 1.3
    t=$(trim "$(cur_text)")
    p=$(cur_pre)
    extra=""
    [ -z "$p" ] || extra=" (grey drawn on)"
    popup_up && extra="$extra (popup up)"
    if [ "$t" = "Hello ques" ]; then echo "clean$extra"; else echo "TEXT [$t]$extra"; fi
  }
  note() { # CASE RESULT
    say "      $1: $2"
    LROW="$LROW|$2"
  }
  one() { # CASE: arm, run the action given as the other arguments, tell
    c=$1; shift
    if ! arm; then note "$c" "no grey word to leave"; return; fi
    "$@"
    note "$c" "$(verdict)"
  }
  do_other_window() { xdotool windowactivate --sync "$clockwid" 2>/dev/null; xdotool windowfocus "$clockwid" 2>/dev/null; sleep 0.8; }
  do_tab() { xdotool key ctrl+t; sleep 1.5; xdotool key ctrl+w; sleep 1.2; }
  do_switch() { ibus engine xkb:us::eng >/dev/null 2>&1; sleep 1; }
  # (a save dialog of a program with no page to report takes the focus: it is closed before the text is read, which is the program's own then)
  do_ctrl_s() { xdotool key ctrl+s; sleep 1.2; case $kind in box|web) ;; *) xdotool key Escape; sleep 0.8; win_focus ;; esac; }
  do_kill_engine() { epid=$(pgrep -u "$(id -u)" -f "grayling-ibus --ibus" | head -1); [ -z "$epid" ] || kill -9 "$epid"; sleep 1; }
  leaves() {
    id=$1; name=$2; kind=$3
    say "== $name: what moves the focus or the caret while the grey word shows"
    LROW="$name"
    [ "$kind" = web ] && say "      the page's box on the screen: $(page_point t 0.5 0.5 2>&1 | tail -1); layout: $(grep '"layout"' "$work/page-events.jsonl" | tail -1 | cut -c1-260)"
    xclock -geometry 120x120+900+500 >/dev/null 2>&1 &
    clockpid=$!
    sleep 1
    clockwid=$(xdotool search --onlyvisible --class xclock 2>/dev/null | tail -1)
    # (a) the window loses the focus
    one "a window loses the focus" do_other_window
    win_focus
    # (b) another box of the window is clicked
    if [ "$kind" = box ] && [ -s "$boxdir/layout" ] || [ "$kind" = web ]; then one "b another box clicked" click_box 2; else note "b another box clicked" "n/a (one box)"; fi
    # (c) a click elsewhere in the same text
    one "c click in the text" click_box 1 0.1 0.5
    # (d) arrow, Home, Escape
    one "d Left" xdotool key Left
    one "d Home" xdotool key Home
    one "d Escape" xdotool key Escape
    # (e) the tab switched and back
    case $id in firefox|chrome) one "e tab switched" do_tab ;; *) note "e tab switched" "n/a (no tabs)" ;; esac
    # (f) the input source switched
    one "f input source switched" do_switch
    ibus engine grayling >/dev/null 2>&1; wait_for 20 engine_is; sleep 1
    # (h) shortcuts
    one "h Ctrl+S" do_ctrl_s
    xdotool key Escape; sleep 0.5; xdotool key Escape; sleep 0.5; win_focus
    one "h Ctrl+A" xdotool key ctrl+a
    one "h Ctrl+Return" xdotool key ctrl+Return
    # (g) the engine killed
    one "g engine killed" do_kill_engine
    ibus engine grayling >/dev/null 2>&1; wait_for 20 engine_is; sleep 1
    # (e) the window closed
    case $kind in
      box|web)
        if arm; then
          xdotool windowquit "$wid" 2>/dev/null || xdotool windowclose "$wid" 2>/dev/null
          sleep 2
          t=$(trim "$(cur_text)"); if [ "$t" = "Hello ques" ]; then note "e window closed" "clean"; else note "e window closed" "TEXT [$t]"; fi
        else note "e window closed" "no grey word to leave"; fi ;;
      *) note "e window closed" "n/a (a save dialog)" ;;
    esac
    kill -9 "$clockpid" 2>/dev/null || true
    echo "$LROW" >>"$work/leave-rows.txt"
  }

  # cost: the engine's memory at rest and its CPU while a person types in a GTK 3 box (a key every 60 ms or so for 60 s: xdotool --delay 120 gives about 60 ms a key, words and spaces).
  cost() {
    say "== cost"
    start gtk3 || return
    click_in $((ww / 2)) $((wh / 3))
    sleep 3
    pid=$(pgrep -u "$(id -u)" -f "grayling-ibus --ibus" | head -1)
    [ -n "$pid" ] || { say "      (the engine is not running)"; return; }
    rss=$(awk '/VmRSS/ {print int($2/1024)}' "/proc/$pid/status")
    pss=$(awk '/^Pss:/ {print int($2/1024)}' "/proc/$pid/smaps_rollup")
    threads=$(awk '/Threads/ {print $2}' "/proc/$pid/status")
    say "      at rest: RSS $rss MB, PSS $pss MB, $threads threads"
    t0=$(awk '{print $14 + $15}' "/proc/$pid/stat")
    for t in /proc/$pid/task/*; do echo "$(cat "$t/comm") $(awk '{print $14 + $15}' "$t/stat")"; done >"$work/threads0.txt"
    start_ms=$(date +%s%N)
    words="the quick brown fox jumps over the lazy dog and then it was quite a long day for questions about tomorrow"
    n=0
    while [ $(( $(date +%s%N) - start_ms )) -lt 60000000000 ]; do
      xdotool type --delay 120 -- "$words "
      n=$((n + 1))
      xdotool key ctrl+a; xdotool key BackSpace
    done
    t1=$(awk '{print $14 + $15}' "/proc/$pid/stat")
    for t in /proc/$pid/task/*; do echo "$(cat "$t/comm") $(awk '{print $14 + $15}' "$t/stat")"; done >"$work/threads1.txt"
    paste -d' ' "$work/threads0.txt" "$work/threads1.txt" | awk '{ printf "      thread %-22s %d ticks\n", $1, $4 - $2 }' | while read -r l; do say "$l"; done
    el=$(( ($(date +%s%N) - start_ms) / 1000000 ))
    hz=$(getconf CLK_TCK)
    cpu=$(awk -v d=$((t1 - t0)) -v hz="$hz" -v ms="$el" 'BEGIN { printf "%.2f", d / hz / (ms / 1000) * 100 }')
    rss2=$(awk '/VmRSS/ {print int($2/1024)}' "/proc/$pid/status")
    keys=$(( n * ${#words} ))
    say "      typing: $keys keys in $((el / 1000)) s, one every $((el / keys)) ms: CPU $cpu % of one core ($((t1 - t0)) ticks), RSS after $rss2 MB"
    printf 'at rest: RSS %s MB, PSS %s MB, %s threads\ntyping: %s keys in %s s (one every ~60 ms): CPU %s %% of one core, RSS after %s MB\n' "$rss" "$pss" "$threads" "$keys" "$((el / 1000))" "$cpu" "$rss2" >"$out/cost.txt"
  }

  want() { case ",$programs," in *",$1,"*) return 0 ;; esac; return 1; }
  want gtk3 && drive gtk3 "GTK 3 (3.24)" box flag
  want gtk4 && drive gtk4 "GTK 4" box flag
  want qt5 && drive qt5 "Qt 5 (PyQt5)" box flag
  want qt6 && drive qt6 "Qt 6 (PyQt6)" box flag
  want firefox && drive firefox "Firefox" web web
  want chrome && drive chrome "Google Chrome (X11)" web web
  want electron && drive electron "Electron (npm electron, Chromium inside)" web web
  want chrome4 && drive chrome4 "Google Chrome (X11, --gtk-version=4)" web web
  want writer && drive writer "LibreOffice Writer (GTK 3 plugin)" office no
  want writer-x11 && drive writer-x11 "LibreOffice Writer (X11 plugin, XIM)" office no
  want mousepad && drive mousepad "Mousepad (Xfce, GTK 3)" office no
  want gedit && drive gedit "gedit (GTK 3)" office no
  want cost && cost

  stop_program
  kill -9 "$daemon" "$pageserver" $panelpid 2>/dev/null || true
  [ -f "$work/rows.txt" ] && {
    printf '| program | grey text | Tab takes it once | a typo | password | cursor |\n|---|---|---|---|---|---|\n'
    awk -F'|' '{ printf "|"; for (i = 1; i <= NF; i++) printf " %s |", $i; printf "\n" }' "$work/rows.txt"
  } >"$out/apps.md"
  cat "$out/apps.md"
  [ -f "$work/leave-rows.txt" ] && {
    printf '| program | a focus away | b other box | c click in text | d Left | d Home | d Escape | e tab | f source switched | h Ctrl+S | h Ctrl+A | h Ctrl+Return | g engine killed | e window closed |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n'
    awk -F'|' '{ printf "|"; for (i = 1; i <= NF; i++) printf " %s |", $i; printf "\n" }' "$work/leave-rows.txt"
  } >"$out/leave.md" && cat "$out/leave.md"
  exit 0
fi

# ---- the outer part: display, session, environment ---------------------------------------------------------------------------------

for t in ibus-daemon xdotool xwd Xvfb dbus-run-session setxkbmap xclip python3 openbox; do
  command -v "$t" >/dev/null 2>&1 || { echo "ibus-apps.sh: $t is missing (use the image of tools/e2e/ibus-apps.Dockerfile)" >&2; exit 3; }
done
if [ -z "$binary" ]; then
  ( cd "$repo" && cargo build -p grayling-ibus >&2 )
  binary="${CARGO_TARGET_DIR:-$repo/target}/debug/grayling-ibus"
fi
[ -x "$binary" ] || { echo "ibus-apps.sh: $binary is not there" >&2; exit 3; }
binary=$(cd "$(dirname "$binary")" && pwd)/$(basename "$binary")

work=$(mktemp -d "${TMPDIR:-/tmp}/grayling-ibus-apps.XXXXXX")
mkdir -p "$work/home" "$work/run" "$work/components" "$out"
chmod 700 "$work/run"
xpid=""; wmpid=""
cleanup() {
  [ -z "$wmpid" ] || kill -9 "$wmpid" 2>/dev/null || true
  [ -z "$xpid" ] || kill -9 "$xpid" 2>/dev/null || true
  [ -n "${GRAYLING_E2E_KEEP:-}" ] || rm -rf "$work"
}
trap cleanup EXIT INT TERM

"$binary" --xml >"$work/components/grayling.xml"
export IBUS_COMPONENT_PATH="$work/components:/usr/share/ibus/component"
export HOME="$work/home" XDG_CONFIG_HOME="$work/home/.config" XDG_DATA_HOME="$work/home/.local/share" XDG_CACHE_HOME="$work/home/.cache"
export XDG_RUNTIME_DIR="$work/run" GRAYLING_HOME="$work/grayling" GRAYLING_FAKE_LINK=1 GRAYLING=on GRAYLING_IBUS_TRACE="$work/trace.txt"
[ -z "$suggest" ] || export GRAYLING_IBUS_SUGGEST="$suggest"
unset IBUS_ADDRESS IBUS_ADDRESS_FILE WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export GTK_IM_MODULE=ibus QT_IM_MODULE=ibus XMODIFIERS=@im=ibus
export GTK_THEME=Adwaita:dark NO_AT_BRIDGE=1 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 GSETTINGS_BACKEND=keyfile

Xvfb -displayfd 5 -screen 0 1280x800x24 -nolisten tcp 5>"$work/display" >"$work/xvfb.log" 2>&1 &
xpid=$!
n=50; while [ ! -s "$work/display" ] && [ $n -gt 0 ]; do sleep 0.1; n=$((n - 1)); done
[ -s "$work/display" ] || { echo "ibus-apps.sh: Xvfb did not start" >&2; exit 3; }
export DISPLAY=":$(cat "$work/display")"
openbox >"$work/openbox.log" 2>&1 &
wmpid=$!
sleep 1

export here work out programs leaves suggest
set +e
dbus-run-session -- sh "$here/ibus-apps.sh" --inner --out "$out" --programs "$programs" --binary "$binary" --leaves "$leaves" --suggest "$suggest"
status=$?
set -e
exit $status
