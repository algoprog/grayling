#!/bin/bash
# The "Around" phase of tools/e2e/macos.sh: the text before the box (functions only; sourced by macos.sh after macos-lib.sh, which sets up
# the helpers and the pages it uses; the caller sets OUT, LOG, HPID, URL and the rest first).

# The text around the box (docs/notes-macos.md, "The text around the box"): pages with text above a box, in Chrome and in Safari, and a native dialog
# with a question above its field. For each, the last `tap_read` of the box says the length of the around text and a hash of its last 40 characters
# (white space as single spaces), checked against the page's own last sentence; the password field's value is never in it; a private window and
# the programs of the list that comes with the app get none. Then what it costs: the read's median and p95 and the harness's CPU while typing, with the
# reading off (the file --no-around-file) and on. E2E_ONLY=around runs this phase alone.
around_last() { # MARK: the last read of a box (not a secure one) since MARK
  since "$1" | jq -c 'select(.kind=="tap_read" and .box==true and .secure==false)' | tail -n 1
}
around_check() { # LABEL MARK EXPECTED-LAST-TEXT|none [MUST-CONTAIN] [MUST-NOT-CONTAIN (an extended regex)] [EXACT-WORDS]
  local label="$1" m="$2" want="$3" has="${4:-}" hasnt="${5:-}" words="${6:-}" r len tail got n
  r="$(around_last "$m")"
  if [ -z "$r" ]; then fail "$label: the harness read no box" "no tap_read of a box since the page was opened"; return; fi
  len="$(jq -r '.around // "null"' <<<"$r")"
  tail="$(jq -r '.around_tail // "null"' <<<"$r")"
  got="$(jq -r '.text_around // ""' <<<"$r")"
  if [ "$want" = "none" ]; then
    if [ "$len" = "null" ]; then ok "$label: no text around is read (as it must be)"; else fail "$label: a text around was read where none may be (length $len)" "$(jq -c '{around, around_tail}' <<<"$r")"; fi
    return
  fi
  if [ "$len" = "null" ]; then
    fail "$label: no text around was read" "$(since "$m" | jq -c 'select(.kind=="around")' | tail -n 2 | tr '\n' ' ')"
    return
  fi
  if [ "$tail" = "$(tail_hash "$want")" ]; then
    ok "$label: the text around ends with the page's last sentence (length $len, hash $tail, path $(since "$m" | jq -r 'select(.kind=="around") | "\(.path), markers: \(.markers)"' | tail -n 1))"
  else
    fail "$label: the text around does not end with the page's last sentence (length $len)" "got '$(printf '%s' "$got" | tail -c 120 | tr '\n' '|')' wanted the end of '$want'"
  fi
  if [ -n "$has" ]; then
    if printf '%s' "$got" | grep -qF -- "$has"; then ok "$label: the text around has '$has'"; else fail "$label: the text around lacks '$has'" "got '$(printf '%s' "$got" | head -c 200 | tr '\n' '|')'"; fi
  fi
  if [ -n "$hasnt" ]; then
    if printf '%s' "$got" | grep -qE -- "$hasnt"; then fail "$label: the text around has what it must never have ($hasnt)" "length $len"; else ok "$label: the text around has nothing of the password field"; fi
  fi
  if [ -n "$words" ]; then
    n="$(printf '%s' "$got" | wc -w | tr -d ' ')"
    if [ "$n" = "$words" ]; then ok "$label: the text around is $n whole words"; else fail "$label: the text around has $n words, not $words" "length $len"; fi
  fi
}
around_open_chrome() { # PAGE
  local i M
  for i in 1 2 3 4; do
    M=$(mark)
    osa -e 'on run argv' -e 'tell application "Google Chrome"' -e 'activate' -e 'if (count of windows) = 0 then make new window' -e 'set URL of active tab of front window to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
    sleep 3
    press 53
    if wait_for "$M" ".kind==\"focus\" and .pid==$ACPID and .text_box!=\"other\" and .role!=\"AXTextField\"" 10; then return 0; fi
  done
  say "note: Chrome never showed the page's text box as the focus"
}
around_open_safari() { # PAGE
  osa -e 'on run argv' -e 'tell application "Safari"' -e 'activate' -e 'if (count of windows) = 0 then make new document' -e 'set URL of front document to (item 1 of argv)' -e 'end tell' -e 'end run' -- "$URL/$1.html" >/dev/null
  sleep 3
  osa -e 'tell application "Safari" to activate' >/dev/null
  sleep 1
}
around_try() { # LABEL OPENER PAGE EXPECTED|none [MUST-CONTAIN] [MUST-NOT-CONTAIN] [EXACT-WORDS]
  local label="$1" opener="$2" pg="$3" M
  $opener "$pg"
  M=$(mark)
  # (A few letters: the loop reads the box, and the text around goes with the read; the first read of a box is the one that fetches it.)
  type_slow "Hello"
  sleep 2
  type_slow " ok"
  sleep 1.5
  around_check "$label $pg" "$M" "${@:4}"
}
around_stats() { # MARK: the read's median and p95 (ms) and how many reads were given up
  since "$1" | jq -s '[.[] | select(.kind=="around") | .ms] as $m | ([.[] | select(.kind=="around" and .given_up==true)] | length) as $g
    | if ($m | length) == 0 then null else ($m | sort) as $s | {reads: ($s|length), median_ms: $s[(($s|length)/2|floor)], p95_ms: $s[((($s|length)*0.95)|floor)], max_ms: $s[-1], given_up: $g} end'
}
around_cost() { # LABEL OPENER PAGE: the harness's CPU while typing 200 letters, with the reading off, on, off and on
  local label="$1" opener="$2" pg="$3" i c0 c1 M line="the quick brown fox jumps over the lazy dog and keeps on running through the quiet green field until the evening comes and the sun goes down slowly behind the hills"
  $opener "$pg"
  sleep 1
  for i in off on off on; do
    if [ "$i" = off ]; then : >"$OUT/no-around"; else rm -f "$OUT/no-around"; fi
    sleep 1
    M=$(mark)
    c0="$(cpu_seconds "$HPID")"
    type_slow "$line"
    c1="$(cpu_seconds "$HPID")"
    say "cost $label: reading $i: harness CPU $(awk -v a="$c0" -v b="$c1" 'BEGIN { printf "%.2f", b - a }') s while typing ${#line} letters; read ms $(since "$M" | jq -s '[.[] | select(.kind=="tap_read" and .box==true) | .ms] | sort | if length == 0 then "none" else "median \(.[(length/2|floor)]) p95 \(.[((length*0.95)|floor)]) (n=\(length))" end' -r); around reads $(around_stats "$M" | jq -c . )"
  done
  rm -f "$OUT/no-around"
}
# A program the person leaves out (Settings → Programs: `left_out` in desktop.json, which the loop reads again by itself) gets no read of the text around
# at all: the loop says `wanted` false for it after its first box, and the first read of a focus has none. Counted by the reads the harness reports
# (`around_reads`, since the program began), not only by the result.
around_left_out() { # LABEL OPENER PAGE BUNDLE-ID
  local label="$1" opener="$2" pg="$3" bundle="$4" M first last n
  printf '{"left_out": ["%s"]}\n' "$bundle" >"$OUT/data/desktop.json"
  sleep 1.5
  $opener "$pg"
  M=$(mark)
  type_slow "Hello"
  sleep 2
  type_slow " ok"
  sleep 3.5
  type_slow " again"
  sleep 1
  rm -f "$OUT/data/desktop.json"
  first="$(since "$M" | jq -c 'select(.kind=="tap_read" and .box==true)' | head -n 1)"
  last="$(since "$M" | jq -c 'select(.kind=="tap_read" and .box==true)' | tail -n 1)"
  n="$(since "$M" | jq -c 'select(.kind=="tap_read" and .box==true)' | wc -l | tr -d ' ')"
  if [ -z "$first" ] || [ "$n" -lt 3 ]; then fail "$label: the harness read the box only $n times" "the program must be read for the test to mean anything"; return; fi
  if [ "$(since "$M" | jq -c 'select(.kind=="tap_read" and .box==true and .around != null)' | wc -l | tr -d ' ')" != 0 ]; then
    fail "$label: a left-out program got a text around" "$(jq -c '{around, around_reads}' <<<"$last")"
  elif [ "$(jq -r .around_reads <<<"$first")" != "$(jq -r .around_reads <<<"$last")" ]; then
    fail "$label: reads of the text around were made in a left-out program ($(jq -r .around_reads <<<"$first") -> $(jq -r .around_reads <<<"$last") over $n reads)"
  else
    ok "$label: a left-out program is not read for the text around (0 reads of it over $n reads of the box, the counter stayed at $(jq -r .around_reads <<<"$last"))"
  fi
  sleep 1.5
}
around_phase() {
  say "== Around: the text before the box"
  make_around_pages
  local M ACPID CH="/Applications/Google Chrome.app" w AM
  # Safari, then Chrome.
  with_timeout 30 open -a Safari
  sleep 4
  dismiss_dialogs
  around_try Safari around_open_safari around-chat "$AROUND_CHAT_4" "" "" 100
  around_try Safari around_open_safari around-big "$AROUND_CHAT_4" "" "" 100
  around_try Safari around_open_safari around-form "$AROUND_FORM_Q"
  around_try Safari around_open_safari around-mail "$AROUND_MAIL_QUOTE" "$AROUND_MAIL_SUBJECT"
  around_try Safari around_open_safari around-secret "$AROUND_SECRET_INTRO Password" "" "hunter2|(•|●)(•|●)"
  around_try Safari around_open_safari around-private none
  around_left_out "Safari left out" around_open_safari around-form com.apple.Safari
  # And read again once the person lets it back in.
  around_try Safari around_open_safari around-form "$AROUND_FORM_Q"
  osa -e 'tell application "Safari" to quit' >/dev/null 2>&1
  sleep 1
  if [ -d "$CH" ]; then
    mkdir -p "$OUT/chrome-profile-around"
    "$CH/Contents/MacOS/Google Chrome" --user-data-dir="$OUT/chrome-profile-around" --no-first-run --no-default-browser-check --disable-search-engine-choice-screen --force-renderer-accessibility about:blank >"$OUT/chrome-around.log" 2>&1 &
    ACPID=$!
    sleep 6
    dismiss_dialogs
    around_try Chrome around_open_chrome around-chat "$AROUND_CHAT_4" "" "" 100
    around_try Chrome around_open_chrome around-big "$AROUND_CHAT_4" "" "" 100
    around_try Chrome around_open_chrome around-form "$AROUND_FORM_Q"
    around_try Chrome around_open_chrome around-mail "$AROUND_MAIL_QUOTE" "$AROUND_MAIL_SUBJECT"
    around_try Chrome around_open_chrome around-secret "$AROUND_SECRET_INTRO Password" "" "hunter2|(•|●)(•|●)"
    around_try Chrome around_open_chrome around-private none
    if ! skip cost; then around_cost Chrome around_open_chrome around-chat; fi
    osa -e 'tell application "Google Chrome" to quit' >/dev/null 2>&1
    kill "$ACPID" 2>/dev/null
  else
    say "skipped: no Chrome on this image"
  fi
  # A native dialog: a question above its field (Finder shows it, so that the dialog has an owner that is a program with windows).
  M=$(mark)
  ( with_timeout 90 osascript -e 'tell application "Finder"' -e 'activate' -e "display dialog \"$AROUND_NATIVE_Q\" default answer \"\" buttons {\"OK\"} default button \"OK\"" -e 'end tell' >"$OUT/native-dialog.txt" 2>&1 ) &
  AM=$!
  if wait_for "$M" '.kind=="focus" and .text_box=="text" and .role=="AXTextField"' 15; then
    sleep 1
    type_slow "Atlas"
    sleep 2
    type_slow " one"
    sleep 1.5
    around_check "a native dialog (AppKit)" "$M" "$AROUND_NATIVE_Q"
  else
    fail "the native dialog's field was never the focus" "$(cat "$OUT/native-dialog.txt" 2>/dev/null | head -c 200)"
  fi
  press 36
  sleep 1
  kill "$AM" 2>/dev/null
  # What this phase cost the harness, from its own words.
  say "around reads in this phase: $(around_stats 0 | jq -c .)"
  say "paths: $(jq -r 'select(.kind=="around") | "\(.path)/\(.markers)"' "$LOG" | sort | uniq -c | tr '\n' ' ')"
}

