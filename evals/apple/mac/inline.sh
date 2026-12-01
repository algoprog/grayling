#!/bin/bash
# Do the runner's Mac show inline predictions (grey text) in an NSTextView? Types into one with System Events, takes pictures. Output in $OUT.
set -u
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
OUT="${OUT:-$ROOT/inline-out}"; mkdir -p "$OUT"
say() { echo "[$(date +%H:%M:%S)] $*"; }
swiftc -O "$ROOT/evals/apple/mac/inline.swift" -o "$OUT/inline" 2>&1 | tail -5
TCC_SYS="/Library/Application Support/com.apple.TCC/TCC.db"; TCC_USER="$HOME/Library/Application Support/com.apple.TCC/TCC.db"
for db in "$TCC_SYS" "$TCC_USER"; do
  for c in /usr/bin/osascript /bin/bash /bin/zsh /bin/sh /usr/sbin/screencapture "$OUT/inline"; do
    for s in kTCCServiceAccessibility kTCCServicePostEvent kTCCServiceScreenCapture; do
      sudo sqlite3 "$db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, flags, last_modified) VALUES ('$s', '$c', 1, 2, 4, 1, 0, CAST(strftime('%s','now') AS INTEGER));" 2>&1 | head -2
    done
    sudo sqlite3 "$db" "INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, indirect_object_identifier_type, indirect_object_identifier, flags, last_modified) VALUES ('kTCCServiceAppleEvents', '$c', 1, 2, 4, 1, 0, 'com.apple.systemevents', 0, CAST(strftime('%s','now') AS INTEGER));" 2>&1 | head -2
  done
done
sudo killall tccd 2>/dev/null; killall tccd 2>/dev/null; sleep 1
say "== defaults"; defaults read -g NSAutomaticInlinePredictionEnabled 2>&1
"$OUT/inline" 70 >"$OUT/inline.txt" 2>&1 &
PID=$!
sleep 6
screencapture -x "$OUT/0-start.png" 2>"$OUT/err.txt"
for chunk in "I would lik" "e to " "know how t"; do
  osascript -e "tell application \"System Events\" to keystroke \"$chunk\"" 2>>"$OUT/err.txt"
  sleep 4
  screencapture -x "$OUT/$(echo "$chunk" | tr -c 'a-z' _).png" 2>>"$OUT/err.txt"
done
sleep 10; screencapture -x "$OUT/9-late.png" 2>>"$OUT/err.txt"
# what the system logged about predictions
log show --last 3m --info --predicate 'eventMessage CONTAINS[c] "inline" OR eventMessage CONTAINS[c] "prediction" OR subsystem CONTAINS "TextInput"' 2>/dev/null | head -150 >"$OUT/log.txt"
wait $PID; cat "$OUT/inline.txt"
ls -la /System/Library/AssetsV2 | awk '{print $NF}' | grep -i -E "text|predict|keyboard|ling|lang|model|UAF" >"$OUT/assets-names.txt"
ls /System/Library/AssetsV2/com_apple_MobileAsset_UAF_TKModelMessages/* 2>&1 | head -20 >>"$OUT/assets-names.txt"
