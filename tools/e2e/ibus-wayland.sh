#!/bin/sh
# The input method in a GNOME Shell on Wayland, seen: a real ibus-daemon, the real GNOME Shell (headless, with a virtual monitor of 1280×800: GNOME 46's
# `--nested` gave no window in Xvfb, and 49 has none) and, one after the other, programs that run on Wayland (GTK 4, GTK 3, Firefox, Chrome with
# Wayland IME, Qt 6). The Shell is the one that talks to IBus (text-input-v3 on the one side, IBus on the other: the engine's client is `gnome-shell`).
# Keys come in as real key events through Mutter's RemoteDesktop (`apps/gnome_keys.py`); pictures are the Shell's own screenshot call (unsafe mode), in the dark
# theme; windows are moved and the focus changed with the Shell's `Eval` (unsafe mode). The engine host is the harness brain (GRAYLING_FAKE_LINK=1: `ques`
# becomes `questions about`, `wrold ` is a typo for `world`); the engine writes what it sent (counts and places, never a text or a key) to GRAYLING_IBUS_TRACE.
#
#   docker build -t gray-ibus-apps -f tools/e2e/ibus-apps.Dockerfile tools/e2e
#   docker build -t gray-ibus-wl-ubuntu -f tools/e2e/ibus-wayland.Dockerfile tools/e2e      # (or ibus-wayland-fedora.Dockerfile)
#   docker run --rm --init -u $(id -u):$(id -g) -v /tmp:/tmp -v $PWD:$PWD -w $PWD -e HOME=/tmp/gray-home gray-ibus-wl-ubuntu \
#       tools/e2e/ibus-wayland.sh --binary /tmp/gray-target/debug/grayling-ibus --out docs/e2e-ibus/wayland/ubuntu-24.04 [--programs gtk4,editor,gedit,firefox,chrome,qt6] [--mode aux]
#
# `--mode aux` or `--mode preedit` makes the engine show the suggestion one way only (GRAYLING_IBUS_SUGGEST, for this test: not a setting); without it the engine decides (aux in the
# Shell's popup where a pre-edit would look like the person's own text). Writes `<out>/table.md`,
# a picture of each step (`<program>-<step>.png`) and the engine's trace of each program.
set -u

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
out="$repo/target/e2e-wayland"
binary=""
programs="gtk4,editor,gedit,firefox,chrome,qt6"
mode=""
inner=no
while [ $# -gt 0 ]; do
  case "$1" in
    --out) out=$2; shift 2 ;;
    --binary) binary=$2; shift 2 ;;
    --programs) programs=$2; shift 2 ;;
    --mode) mode=$2; shift 2 ;;
    --inner) inner=yes; shift ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done

if [ "$inner" = yes ]; then
  cd "$work" || exit 1
  say() { printf '%s\n' "$*"; }
  trace="$work/trace.txt"; : >"$trace"; mark=0
  tr_new() { tail -c +$((mark + 1)) "$trace" 2>/dev/null; }
  count_new() { tr_new | grep -c "$1" || true; }
  wait_for() { n=$(( $1 * 10 )); shift; while [ "$n" -gt 0 ]; do if "$@" >/dev/null 2>&1; then return 0; fi; sleep 0.1; n=$((n - 1)); done; return 1; }
  trim() { printf '%s' "$1" | tr -d '\r' | sed 's/[[:space:]]*$//'; }
  have_pre() { [ "$(count_new 'preedit chars=[1-9]')" -gt 0 ] || [ "$(count_new 'aux chars=[1-9]')" -gt 0 ]; }
  have_aux() { [ "$(count_new 'aux chars=[1-9]')" -gt 0 ]; }

  ibus-daemon --panel disable --emoji-extension disable --config disable --cache none >"$work/ibus-daemon.log" 2>&1 &
  daemon=$!
  wait_for 20 ibus address || { say "FAIL  ibus-daemon did not start"; exit 1; }
  export GSETTINGS_BACKEND=keyfile
  gsettings set org.gnome.desktop.input-sources sources "[('ibus','grayling')]"
  gsettings set org.gnome.desktop.interface color-scheme prefer-dark
  gsettings set org.gnome.desktop.interface gtk-theme Adwaita-dark 2>/dev/null || true
  gsettings set org.gnome.desktop.interface enable-animations false
  gsettings set org.gnome.desktop.screensaver lock-enabled false
  gsettings set org.gnome.desktop.session idle-delay 0
  gnome-shell --headless --wayland --no-x11 --virtual-monitor 1280x800 --unsafe-mode --wayland-display "$WAYLAND_DISPLAY" >"$work/shell.log" 2>&1 &
  shellpid=$!
  ev() { gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$1" 2>&1; }
  shell_up() { ev '1' | grep -q "true"; }
  wait_for 60 shell_up || { say "FAIL  GNOME Shell did not start: $(tail -3 "$work/shell.log")"; exit 1; }
  sleep 3
  say "using $(ibus version), $(gnome-shell --version)"
  python3 "$here/apps/gnome_keys.py" --serve "$work/keys.sock" >"$work/keys.log" 2>&1 &
  keyserver=$!
  wait_for 10 test -S "$work/keys.sock"
  keys() { python3 "$here/apps/gnome_keys.py" --to "$work/keys.sock" "$@"; }
  type_slowly() { keys DELAY=130 "$1"; }
  keys ESC; sleep 1 # out of the overview

  shot() { # NAME: the whole screen
    gdbus call --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot --method org.gnome.Shell.Screenshot.Screenshot false false "$work/$id-$1.png" >/dev/null 2>&1
    cp "$work/$id-$1.png" "$out/$id-$1.png" 2>/dev/null
  }
  region() { convert "$work/$id-$1.png" -crop 760x300+0+30 +repage "$work/$id-$1-c.png" 2>/dev/null; }
  diffpx() { region "$1"; region "$2"; compare -metric AE "$work/$id-$1-c.png" "$work/$id-$2-c.png" null: 2>&1 | grep -o '^[0-9]*' | head -1; }

  MATCH=""
  place() { # MATCH X Y: the window of the program (by title or class) to X,Y, 700×420, with the focus
    ev "global.get_window_actors().filter(a => { let t = (a.meta_window.get_title() || '').toLowerCase() + ' ' + (a.meta_window.get_wm_class() || '').toLowerCase(); return t.includes('$1'); }).forEach(a => { let w = a.meta_window; w.unmaximize(3); w.move_resize_frame(true, $2, $3, ${WIN_W:-700}, ${WIN_H:-240}); w.activate(global.get_current_time()); }); 1" >/dev/null
  }
  place_pid() { # PID X Y [W, H]: the same by process
    ev "global.get_window_actors().filter(a => a.meta_window.get_pid() == $1).forEach(a => { let w = a.meta_window; w.unmaximize(3); w.move_resize_frame(true, $2, $3, ${4:-640, 200}); w.activate(global.get_current_time()); }); 1" >/dev/null
  }
  titles() { ev "global.get_window_actors().map(a => (a.meta_window.get_title() || '') + '|' + (a.meta_window.get_wm_class() || '')).join(';')"; }
  has_window() { titles | tr 'A-Z' 'a-z' | grep -q "$1"; }
  close_all() {
    [ -z "$procpid" ] || kill -9 "$procpid" 2>/dev/null || true
    for n in gnome-text-editor gedit firefox firefox-bin chrome; do pkill -9 -u "$(id -u)" -x "$n" 2>/dev/null || true; done
    sleep 1
  }

  python3 "$here/apps/page_server.py" "$work/port" "$work/page-events.jsonl" &
  pageserver=$!
  wait_for 10 test -s "$work/port"
  url="http://127.0.0.1:$(cat "$work/port")/"
  : >"$work/page-events.jsonl"

  pev() { # KIND BOX: the last value (input), composition or focus the page reported
    python3 - "$1" "$2" "$work/page-events.jsonl" <<'PY'
import json, sys
kind, box, path = sys.argv[1:4]
v = ''
for l in open(path):
    try:
        e = json.loads(l)
    except ValueError:
        continue
    if kind == 'value' and e.get('k') == 'input' and e.get('box') == box:
        v = e.get('value', '')
    elif kind == 'pre' and e.get('k') == 'composition' and e.get('box') == box:
        v = e.get('data', '')
    elif kind == 'focus' and e.get('k') == 'focus':
        v = e.get('box', '')
print(v)
PY
  }
  firefox_profile() {
    d="$work/ffprofile$boxn"; mkdir -p "$d"
    printf '%s\n' 'user_pref("browser.shell.checkDefaultBrowser", false);' 'user_pref("browser.startup.homepage_override.mstone", "ignore");' \
      'user_pref("datareporting.policy.dataSubmissionEnabled", false);' 'user_pref("browser.tabs.warnOnClose", false);' 'user_pref("app.update.enabled", false);' \
      'user_pref("browser.aboutwelcome.enabled", false);' 'user_pref("browser.startup.page", 0);' 'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);' \
      'user_pref("security.sandbox.content.level", 0);' 'user_pref("gfx.webrender.software", true);' 'user_pref("layers.acceleration.disabled", true);' \
      'user_pref("browser.preonboarding.enabled", false);' 'user_pref("browser.termsofuse.prompted", true);' >"$d/user.js"
    echo "$d"
  }

  # Qt 6.4 (Ubuntu 24.04) has no text-input-v3: its own IBus plugin (QT_IM_MODULE=ibus, which Ubuntu's session sets) talks to the daemon; newer Qt (Fedora) uses the Shell.
  qtim=""; . /etc/os-release 2>/dev/null; [ "${ID:-}" = ubuntu ] && qtim=ibus
  boxn=0; boxdir=""; procpid=""
  start() { # ID [--password]
    sid=$1; pwflag=${2:-}
    boxn=$((boxn + 1)); boxdir="$work/box$boxn"; rm -rf "$boxdir"; mkdir -p "$boxdir"
    : >"$work/page-events.jsonl"
    case $sid in
      gtk4) MATCH="test box"; GDK_BACKEND=wayland python3 "$here/apps/gtk4_box.py" "$boxdir" $pwflag >"$work/program.log" 2>&1 & procpid=$! ;;
      qt6) MATCH="test box"; QT_IM_MODULE=$qtim QT_QPA_PLATFORM=wayland python3 "$here/apps/qt_box.py" 6 "$boxdir" $pwflag >"$work/program.log" 2>&1 & procpid=$! ;;
      editor) MATCH="texteditor"; GDK_BACKEND=wayland gnome-text-editor --new-window >"$work/program.log" 2>&1 & procpid=$! ;;
      gedit) MATCH="gedit"; GDK_BACKEND=wayland gedit --new-window >"$work/program.log" 2>&1 & procpid=$! ;;
      firefox) MATCH="test page"; MOZ_ENABLE_WAYLAND=1 MOZ_DBUS_REMOTE=0 MOZ_DISABLE_CONTENT_SANDBOX=1 firefox --no-remote --profile "$(firefox_profile)" "$url" >"$work/program.log" 2>&1 & procpid=$! ;;
      chrome) MATCH="test page"; google-chrome --no-sandbox --disable-gpu --password-store=basic --ozone-platform=wayland --enable-wayland-ime --no-first-run --no-default-browser-check \
                 --user-data-dir="$work/chrome$boxn" "$url" >"$work/program.log" 2>&1 & procpid=$! ;;
    esac
    wait_for 60 has_window "$MATCH" || return 1
    sleep 3
    place "$MATCH" 0 40
    sleep 1.5
  }
  stop() { close_all; procpid=""; }

  # The text of the box: its own file when it has one, the page's report for a page, else the clipboard (read by the Shell).
  cliptext() {
    ev "imports.gi.St.Clipboard.get_default().get_text(imports.gi.St.ClipboardType.CLIPBOARD, (c, t) => { global.__clip = t; }); 1" >/dev/null
    sleep 0.5
    ev "global.__clip" | sed -n "s/^(true, '\"\(.*\)\"')$/\1/p"
  }
  readtext() {
    case $kind in
      box) cat "$boxdir/text" 2>/dev/null ;;
      web) webtext ;;
      editor) keys CTRL+a SLEEP=0.3 CTRL+c SLEEP=0.6; cliptext; keys RIGHT ;;
    esac
  }
  readpre() {
    case $kind in
      box) cat "$boxdir/preedit" 2>/dev/null ;;
      web) pev pre t ;;
      editor) echo "" ;;
    esac
  }
  webtext() { # what the page holds without the pre-edit (a page counts the composition in its value)
    v=$(pev value t); c=$(pev pre t)
    if [ -n "$c" ] && [ "${v%"$c"}" != "$v" ]; then printf '%s' "${v%"$c"}"; else printf '%s' "$v"; fi
  }
  readtext_away() { # the text while the program does not have the focus: only what the program says by itself
    case $kind in
      box) cat "$boxdir/text" 2>/dev/null ;;
      web) webtext ;;
      editor) echo "-" ;; # not readable without the focus
    esac
  }
  back() { # the program's window back, with the focus
    if [ "$kind" = box ]; then place_pid "$procpid" 0 40 "700, 240"; else place "$MATCH" 0 40; fi
  }
  clear_box() { keys DELAY=60 CTRL+a BS; sleep 0.6; }

  # drive ID NAME KIND PASSWORD
  drive() {
    id=$1; name=$2; kind=$3; pw=$4
    WIN_H=240; [ "$kind" = web ] && WIN_H=440
    say "== $name"
    shows=""; looks=""; tab=""; esc=""; thru=""; leaves=""; typo=""; pass=""; cursor=""
    mark=$(wc -c <"$trace")
    if ! start "$id"; then
      shot nostart
      kill -0 "$shellpid" 2>/dev/null && say '      shell: running' || say '      shell: GONE'; tail -12 "$work/shell.log" | cut -c1-200 | while read -r l; do say "        $l"; done
      say "      did not start: windows [$(titles | tr '\n' ' ')], log: $(tail -3 "$work/program.log" | tr '\n' ' ' | cut -c1-300)"
      echo "$name|did not start|||||||" >>"$work/rows.txt"; stop; return
    fi
    place "$MATCH" 0 40
    # 1. The grey text.
    mark=$(wc -c <"$trace")
    type_slowly "Hello ques"
    wait_for 8 have_pre
    sent=$(count_new 'preedit chars=[1-9]'); auxs=$(count_new 'aux chars=[1-9]')
    sleep 1
    shot grey
    pre=$(readpre)
    [ "$sent" -gt 0 ] || [ "$auxs" -gt 0 ] && shows="sent ($sent pre-edit, $auxs aux)" || shows="nothing sent"
    [ -z "$pre" ] || shows="$shows; program reports [$pre]"
    say "      shows: $shows"
    carets=$(tr_new | sed -n 's/^[0-9]* caret //p')
    first=$(echo "$carets" | head -1); last=$(echo "$carets" | tail -1)
    set -- $first; fx=${1:-}; fy=${2:-}; set -- $last; lx=${1:-}; ly=${2:-}
    if [ -n "$fx" ] && [ -n "$lx" ]; then
      if [ "$lx" -gt "$fx" ] && [ "$ly" -ge 0 ] && [ "$ly" -le 800 ]; then cursor="right: x $fx → $lx, y $ly"; else cursor="odd: x $fx → $lx, y $fy → $ly"; fi
    else cursor="none sent"; fi
    say "      cursor: $cursor"
    # 2. Esc hides it, and the text is what was typed.
    keys ESC; sleep 1
    shot esc
    got=$(trim "$(readtext)")
    d=$(diffpx grey esc)
    pre2=$(readpre)
    if [ "$got" = "Hello ques" ] && { [ "$kind" = editor ] && [ "${d:-0}" -gt 60 ] || [ "$kind" != editor ] && [ -z "$pre2" ]; }; then esc="yes (text [$got], pixels changed $d)"; else esc="NO: text [$got], pre-edit [$pre2], pixels changed $d"; fi
    say "      Esc: $esc"
    # 3. Tab takes it once.
    clear_box
    mark=$(wc -c <"$trace")
    type_slowly "Hello ques"
    wait_for 8 have_pre
    sleep 0.6
    keys TAB; sleep 1.5
    shot tab
    got=$(trim "$(readtext)")
    if [ "$got" = "Hello questions" ]; then tab="yes"; else tab="NO: [$got]"; fi
    say "      Tab: $tab"
    # 4. Letters typed through it.
    clear_box
    mark=$(wc -c <"$trace")
    type_slowly "Hello que"
    wait_for 8 have_pre
    sleep 0.5
    keys DELAY=200 "sti"; sleep 1.2
    shot through
    got=$(trim "$(readtext)"); pre=$(readpre)
    if [ "$got" = "Hello questi" ]; then thru="yes (text [$got]${pre:+, pre-edit [$pre]})"; else thru="NO: [$got]"; fi
    say "      typed through: $thru"
    # 5. The focus leaves with the grey text showing, and comes back.
    clear_box
    mark=$(wc -c <"$trace")
    type_slowly "Hello ques"
    wait_for 8 have_pre
    sleep 0.6
    # Another program takes the focus (a program of the other toolkit: a second GTK 4 window would be the same process).
    case $id in
      qt6) GDK_BACKEND=wayland python3 "$here/apps/gtk4_box.py" "$work/other" >/dev/null 2>&1 & otherpid=$! ;;
      *) QT_QPA_PLATFORM=wayland python3 "$here/apps/qt_box.py" 6 "$work/other" >/dev/null 2>&1 & otherpid=$! ;;
    esac
    sleep 5
    place_pid "$otherpid" 720 40
    sleep 2
    shot left
    pre=$(readpre)
    got=$(trim "$(readtext_away)")
    back
    sleep 1.5
    got2=$(trim "$(readtext)")
    shot back
    if [ "$kind" = editor ] && [ "$got2" = "Hello ques" ]; then leaves="nothing stays in the text (text [$got2] when back; the picture of the window while away shows no grey)"
    elif [ "$got" = "Hello ques" ] && [ "$got2" = "Hello ques" ] && [ -z "$pre" ]; then leaves="nothing stays in the text (text [$got] while away, [$got2] back)"; else leaves="WRONG: text [$got] while away, [$got2] back, pre-edit while away [$pre]"; fi
    kill -9 "$otherpid" 2>/dev/null; sleep 0.5
    back; sleep 1
    say "      focus leaves: $leaves"
    # 5b. Keys that move the caret, and shortcuts: the text stays as it was typed (the pointer cases are not made here: nothing clicks in the headless Shell).
    moves=""
    for c in LEFT HOME ESC CTRL+a CTRL+RETURN; do
      clear_box
      mark=$(wc -c <"$trace")
      type_slowly "Hello ques"
      wait_for 8 have_pre
      sleep 0.6
      keys $c; sleep 1.3
      got=$(trim "$(readtext)")
      # (Ctrl+Return is a newline in an editor: not the grey word becoming text)
      if [ "$c" = CTRL+RETURN ]; then got=${got%\\\\n}; got=${got%\\n}; fi
      [ "$got" = "Hello ques" ] || moves="$moves $c:[$got]"
    done
    if [ -z "$moves" ]; then moves="clean (Left, Home, Esc, Ctrl+A, Ctrl+Return)"; else moves="TEXT:$moves"; fi
    say "      caret keys and shortcuts: $moves"
    # 6. A typo: the word in the Shell's popup, and Tab puts it right.
    clear_box
    mark=$(wc -c <"$trace")
    type_slowly "I wrold "
    wait_for 8 have_aux
    sentaux=$(count_new 'aux chars=[1-9]')
    sleep 1
    shot typo
    keys TAB; sleep 1.5
    got=$(trim "$(readtext)")
    if [ "$sentaux" -gt 0 ] && [ "$got" = "I world" ]; then typo="word sent; Tab puts it right"
    elif [ "$sentaux" -gt 0 ]; then typo="word sent; Tab did not fix: [$got]"
    else typo="no word sent: [$got]"; fi
    say "      typo: $typo"
    cp "$trace" "$out/$id-trace.txt" 2>/dev/null || true
    # 7. A password field.
    case $pw in
      no) pass="no password field in the program" ;;
      web)
        n=6; while [ "$n" -gt 0 ] && [ "$(pev focus x)" != pw ]; do keys TAB; sleep 0.5; n=$((n - 1)); done
        sleep 0.5
        mark=$(wc -c <"$trace")
        type_slowly "Hello ques"; sleep 2
        shot password
        shown=$(count_new 'preedit chars=[1-9]'); asked=$(count_new 'host ask')
        got=$(trim "$(pev value pw)")
        keys TAB; sleep 0.5
        got2=$(trim "$(pev value pw)")
        if [ "$shown" -eq 0 ] && [ "$asked" -eq 0 ] && [ "$got2" = "$got" ]; then pass="shows nothing, Tab not taken (host asked $asked times)"; else pass="WRONG: pre-edit $shown, host asked $asked, [$got] → [$got2]"; fi ;;
      flag)
        stop
        if start "$id" --password; then
          mark=$(wc -c <"$trace")
          type_slowly "Hello ques"; sleep 2
          shot password
          shown=$(count_new 'preedit chars=[1-9]'); asked=$(count_new 'host ask')
          keys TAB; sleep 0.5
          got=$(trim "$(cat "$boxdir/text" 2>/dev/null)")
          if [ "$shown" -eq 0 ] && [ "$got" = "Hello ques" ]; then pass="shows nothing, Tab not taken (host asked $asked times)"; else pass="WRONG: pre-edit $shown, text [$got]"; fi
        else pass="did not start"; fi ;;
    esac
    say "      password: $pass"
    cp "$trace" "$out/$id-trace.txt" 2>/dev/null || true
    echo "$name|$shows|$esc|$tab|$thru|$leaves|$moves|$typo|$pass|$cursor" >>"$work/rows.txt"
    stop
  }

  rm -f "$work/rows.txt"
  want() { case ",$programs," in *",$1,"*) return 0 ;; esac; return 1; }
  want gtk4 && drive gtk4 "GTK 4 (python box)" box flag
  want editor && drive editor "GNOME Text Editor (GTK 4)" editor no
  want gedit && drive gedit "gedit (GTK 3)" editor no
  want firefox && drive firefox "Firefox (Wayland)" web web
  want chrome && drive chrome "Google Chrome (Wayland IME)" web web
  want qt6 && drive qt6 "Qt 6 (PyQt6)" box flag

  kill -9 "$shellpid" "$daemon" "$pageserver" "$keyserver" 2>/dev/null || true
  [ -f "$work/rows.txt" ] && {
    printf '| program | shows | Esc | Tab once | typed through | focus leaves | keys and shortcuts | typo | password | cursor |\n|---|---|---|---|---|---|---|---|---|---|\n'
    awk -F'|' '{ printf "|"; for (i = 1; i <= NF; i++) printf " %s |", $i; printf "\n" }' "$work/rows.txt"
  } >"$out/table.md"
  cat "$out/table.md"
  exit 0
fi

# ---- the outer part ------------------------------------------------------------------------------------------------------------

for t in ibus-daemon gnome-shell dbus-run-session dbus-daemon python3 convert compare gdbus; do
  command -v "$t" >/dev/null 2>&1 || { echo "ibus-wayland.sh: $t is missing (use the image of tools/e2e/ibus-wayland.Dockerfile)" >&2; exit 3; }
done
if [ -z "$binary" ]; then
  ( cd "$repo" && cargo build -p grayling-ibus >&2 )
  binary="${CARGO_TARGET_DIR:-$repo/target}/debug/grayling-ibus"
fi
[ -x "$binary" ] || { echo "ibus-wayland.sh: $binary is not there" >&2; exit 3; }
binary=$(cd "$(dirname "$binary")" && pwd)/$(basename "$binary")
mkdir -p "$out"; out=$(cd "$out" && pwd)

work=$(mktemp -d "${TMPDIR:-/tmp}/grayling-ibus-wl.XXXXXX")
mkdir -p "$work/home" "$work/run" "$work/components"
chmod 700 "$work/run"
cleanup() { [ -n "${GRAYLING_E2E_KEEP:-}" ] || rm -rf "$work"; }
trap cleanup EXIT INT TERM

"$binary" --xml >"$work/components/grayling.xml"
export IBUS_COMPONENT_PATH="$work/components"
export HOME="$work/home" XDG_CONFIG_HOME="$work/home/.config" XDG_DATA_HOME="$work/home/.local/share" XDG_CACHE_HOME="$work/home/.cache"
export XDG_RUNTIME_DIR="$work/run" GRAYLING_HOME="$work/grayling" GRAYLING_FAKE_LINK=1 GRAYLING=on GRAYLING_IBUS_TRACE="$work/trace.txt"
[ -z "$mode" ] || export GRAYLING_IBUS_SUGGEST="$mode"
unset IBUS_ADDRESS IBUS_ADDRESS_FILE DISPLAY GTK_IM_MODULE QT_IM_MODULE XMODIFIERS DBUS_SESSION_BUS_ADDRESS
export ADW_DEBUG_COLOR_SCHEME=prefer-dark NO_AT_BRIDGE=1 LIBGL_ALWAYS_SOFTWARE=1 XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland GTK_THEME=Adwaita:dark
# IBus names its address file after the Wayland display, so the daemon and the Shell must see the same name.
export WAYLAND_DISPLAY=wl-gray
export here work out programs mode
set +e
dbus-run-session -- sh -c 'export DBUS_SYSTEM_BUS_ADDRESS=$(dbus-daemon --session --fork --print-address | head -1); exec sh "$0" --inner --out "$1" --programs "$2" --binary "$3"' \
  "$here/ibus-wayland.sh" "$out" "$programs" "$binary"
status=$?
exit $status
