#!/bin/bash
# One iPhone-simulator job: a fresh simulator, the keyboard set up for one language, the UI test typing the texts of its shard.
# env: LANGCODE (en...), SET, SHARD (i/n), LIMIT, DUMP (1), SHOTS (picture every N characters of the first text), OUT, WAIT_MS, INLINE (1)
set -u
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
OUT="${OUT:-$ROOT/ios-out}"; mkdir -p "$OUT"
W=/tmp/evals-apple; rm -rf "$W"; mkdir -p "$W"
LANGCODE="${LANGCODE:-en}"
say() { echo "[$(date +%H:%M:%S)] $*"; }

say "== tools"
xcodebuild -version | tee "$OUT/xcode.txt"
command -v xcodegen >/dev/null || brew install xcodegen >/dev/null 2>&1 || { say "no xcodegen"; exit 1; }

say "== simulator"
read -r RT DT RTNAME DTNAME < <(xcrun simctl list runtimes -j | python3 -c '
import json, sys, re, subprocess
rts = [r for r in json.load(sys.stdin)["runtimes"] if r["platform"] == "iOS" and r.get("isAvailable", True)]
rts.sort(key=lambda r: [int(x) for x in re.findall(r"\d+", r["version"])])
r = rts[-1]
dts = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "devicetypes", "-j"]))["devicetypes"]
byid = {d["identifier"]: d for d in dts}
sup = [byid[s["identifier"]] for s in r.get("supportedDeviceTypes", []) if s["identifier"] in byid and s["name"].startswith("iPhone")]
def key(d):
    n = d["name"]; m = re.search(r"iPhone (\d+)", n)
    return (int(m.group(1)) if m else 0, "Pro" not in n and "Plus" not in n and "Max" not in n and "Air" not in n and "e" != n[-1], n)
sup.sort(key=key)
d = sup[-1]
print(r["identifier"], d["identifier"], r["name"].replace(" ", "_"), d["name"].replace(" ", "_"))
')
say "runtime $RTNAME device type $DTNAME"
UDID="$(xcrun simctl create evals-iphone "$DT" "$RT")"
echo "$RTNAME $DTNAME $UDID" >"$OUT/device.txt"
xcrun simctl boot "$UDID" && xcrun simctl bootstatus "$UDID" -b >/dev/null 2>&1
sd() { xcrun simctl spawn "$UDID" "$@"; }

case "$LANGCODE" in
  en) KB='en_US@sw=QWERTY;hw=Automatic'; LOC=en_US;;
  es) KB='es_ES@sw=QWERTY-Spanish;hw=Automatic'; LOC=es_ES;;
  de) KB='de_DE@sw=QWERTZ;hw=Automatic'; LOC=de_DE;;
  fr) KB='fr_FR@sw=AZERTY;hw=Automatic'; LOC=fr_FR;;
  pt) KB='pt_BR@sw=QWERTY-Portuguese;hw=Automatic'; LOC=pt_BR;;
  it) KB='it_IT@sw=QWERTY-Italian;hw=Automatic'; LOC=it_IT;;
  el) KB='el_GR@sw=Greek;hw=Automatic'; LOC=el_GR;;
  pl) KB='pl_PL@sw=QWERTY-Polish;hw=Automatic'; LOC=pl_PL;;
  tr) KB='tr_TR@sw=Turkish-Q;hw=Automatic'; LOC=tr_TR;;
esac
say "== preferences ($KB)"
defaults write com.apple.iphonesimulator ConnectHardwareKeyboard -bool NO
# PREFS: a list of what to switch (ac: auto-correction off, cap: auto-capitalisation off, period: full stop shortcut off, pred: predictive on,
# inline: the switch Show Predictions Inline on, more: smart punctuation, check spelling, intro sheets off); full = all, none = nothing
PREFS="${PREFS:-full}"
[ "$PREFS" = full ] && PREFS="ac,cap,period,pred,more"
[ "$PREFS" = none ] && PREFS=""
has() { case ",$PREFS," in *",$1,"*) return 0;; esac; return 1; }
for dom in com.apple.Preferences com.apple.keyboard.preferences .GlobalPreferences; do
  # the first-use sheets (slide to type) are not a setting of the predictions: always off
  sd defaults write "$dom" DidShowGestureKeyboardIntro -bool YES
  sd defaults write "$dom" KeyboardDidShowGestureKeyboardIntro -bool YES
  sd defaults write "$dom" UIKeyboardDidShowInternationalInfoIntro -bool YES
  sd defaults write "$dom" DidShowContinuousPathIntroduction -bool YES
  has ac && sd defaults write "$dom" KeyboardAutocorrection -bool NO
  has cap && sd defaults write "$dom" KeyboardAutocapitalization -bool NO
  has period && sd defaults write "$dom" KeyboardPeriodShortcut -bool NO
  has pred && sd defaults write "$dom" KeyboardPrediction -bool YES
  if has inline; then sd defaults write "$dom" KeyboardInlinePrediction -bool YES; sd defaults write "$dom" KeyboardInlineCompletion -bool YES; fi
  if has more; then
    sd defaults write "$dom" KeyboardCapsLock -bool NO
    sd defaults write "$dom" KeyboardCheckSpelling -bool NO
    sd defaults write "$dom" KeyboardShowPredictionBar -bool YES
    sd defaults write "$dom" SmartPunctuation -bool NO
    sd defaults write "$dom" KeyboardSmartPunctuation -bool NO
  fi
done
sd defaults write .GlobalPreferences AppleLanguages -array "$LANGCODE"
sd defaults write .GlobalPreferences AppleLocale -string "$LOC"
sd defaults write .GlobalPreferences AppleKeyboards -array "$KB"
xcrun simctl shutdown "$UDID"; xcrun simctl boot "$UDID" && xcrun simctl bootstatus "$UDID" -b >/dev/null 2>&1
{ for dom in com.apple.Preferences com.apple.keyboard.preferences .GlobalPreferences; do echo "## $dom"; sd defaults read "$dom" 2>&1 | head -60; done; } >"$OUT/prefs.txt"
DATA="$(xcrun simctl getenv "$UDID" HOME 2>/dev/null)"
[ -d "$DATA" ] || DATA="$HOME/Library/Developer/CoreSimulator/Devices/$UDID/data"
say "data dir $DATA"
ls -la "$DATA/Library/Keyboard" >"$OUT/keyboard-dir.txt" 2>&1

say "== project"
cd "$ROOT/evals/apple/ios" && xcodegen generate >"$OUT/xcodegen.txt" 2>&1 || { cat "$OUT/xcodegen.txt"; exit 1; }
xcodebuild -project EvalsApple.xcodeproj -scheme EvalsApp -destination "id=$UDID" -derivedDataPath "$W/dd" build-for-testing >"$OUT/build.log" 2>&1 || { tail -40 "$OUT/build.log"; exit 1; }

say "== texts"
[ -n "${IDS:-}" ] && echo "$IDS" | tr ',' '\n' >"$W/ids.txt"
python3 "$ROOT/evals/apple/select.py" "$ROOT/evals/data/texts.jsonl" --lang "$LANGCODE" ${SET:+--set "$SET"} --shard "${SHARD:-0/1}" ${LIMIT:+--limit "$LIMIT"} ${IDS:+--ids "$W/ids.txt"} >"$W/select.jsonl"
if [ -n "${CUSTOM:-}" ]; then   # texts of our own (the learning check), separated by |
  python3 -c 'import json,os,sys
for i, t in enumerate(os.environ["CUSTOM"].split("|")): print(json.dumps({"id": "custom:%d" % i, "set": "check", "lang": os.environ["LANGCODE"], "text": t}))' >"$W/select.jsonl"
fi
wc -l <"$W/select.jsonl"
python3 - "$W" "$DATA/Library/Keyboard" <<'PY'
import json, os, sys
w, kd = sys.argv[1:3]
texts = [json.loads(l) for l in open(w + "/select.jsonl", encoding="utf-8")]
job = {"texts": [{"id": t["id"], "text": t["text"]} for t in texts], "wait_ms": int(os.environ.get("WAIT_MS", "150"))}
if os.environ.get("NORESET") != "1": job["keyboard_dir"] = kd; job["reset_handshake"] = True
if os.environ.get("SHOTS"): job["shot_every"] = int(os.environ["SHOTS"])
if os.environ.get("DUMP") == "1": job["dump"] = True
if os.environ.get("INLINE") == "1": job["inline"] = True
if os.environ.get("MODE"): job["mode"] = os.environ["MODE"]
if os.environ.get("DELAY_MS"): job["delay_ms"] = int(os.environ["DELAY_MS"])
if os.environ.get("TRAITS") == "default": job["traits_default"] = True
job["chars"] = sorted({c for t in texts for c in t["text"] if ord(c) > 127})
json.dump(job, open(w + "/job.json", "w"), ensure_ascii=False)
PY

# the test asks for a reset of the keyboard before every text (reset-req); the script does it and answers (reset-ack): the files of the
# keyboard are removed and its processes in this simulator are killed (they start again by themselves, with nothing learnt)
reset_keyboard() {
  rm -rf "$DATA/Library/Keyboard"; mkdir -p "$DATA/Library/Keyboard"
  sd launchctl list 2>/dev/null | awk 'NR>1 && $1 ~ /^[0-9]+$/ {print $1, $3}' | grep -i -E 'kbd|textinput|keyboard' | while read -r pid label; do
    kill -9 "$pid" 2>/dev/null && echo "killed $label ($pid)" >>"$OUT/reset.log"
  done
}
if [ "${RESET:-1}" = 1 ]; then
  ( last=""; while true; do
      if [ -f "$W/reset-req" ]; then r="$(cat "$W/reset-req")"; if [ -n "$r" ] && [ "$r" != "$last" ]; then reset_keyboard; echo "$r" >"$W/reset-ack"; last="$r"; fi; fi
      sleep 0.2
    done ) &
  WATCH=$!
fi
sd launchctl list >"$OUT/launchctl-before.txt" 2>&1
say "== accents"
if python3 -c 'import json,sys; sys.exit(0 if json.load(open("'$W'/job.json")).get("chars") else 1)'; then
  for attempt in 1 2 3 4; do
    xcodebuild -project EvalsApple.xcodeproj -scheme EvalsApp -destination "id=$UDID" -derivedDataPath "$W/dd" -test-timeouts-enabled NO -only-testing:EvalsUITests/Typing/testCalibrate test-without-building >"$OUT/calibrate.log" 2>&1
    [ -s "$W/accents.json" ] && break
    say "calibration attempt $attempt failed"
  done
  grep -E "calibrate" "$OUT/calibrate.log" | sed 's/^.*Runner\[[0-9:]*\] //' | cut -c1-300 >"$OUT/calibrate.txt"; cp "$W/accents.json" "$OUT/accents.json" 2>/dev/null; cat "$OUT/calibrate.txt" | head -30
  rm -f "$W/texts-calib.jsonl" "$W/ack"
fi
say "== typing"
(
  for attempt in 1 2 3 4 5 6 7 8; do      # an error of the automation (an accessibility time-out) ends the test: start it again; texts that are done are skipped
    xcodebuild -project EvalsApple.xcodeproj -scheme EvalsApp -destination "id=$UDID" -derivedDataPath "$W/dd" -test-timeouts-enabled NO -only-testing:EvalsUITests/Typing/${TEST:-testTypeTexts} test-without-building >>"$OUT/test.log" 2>&1
    grep -q "finished: " "$OUT/test.log" && break
    echo "[$(date +%H:%M:%S)] the test stopped before the end (attempt $attempt): $(grep -E 'error:' "$OUT/test.log" | tail -1 | cut -c1-200)"
    sleep 5
  done
) &
TPID=$!
( while kill -0 $TPID 2>/dev/null; do sleep 120; echo "[$(date +%H:%M:%S)] $(ls "$W"/done-* 2>/dev/null | wc -l) texts done"; done ) &
wait $TPID; say "test exit $?"; [ -n "${WATCH:-}" ] && kill $WATCH 2>/dev/null
sd launchctl list >"$OUT/launchctl-after.txt" 2>&1
grep -E "finished:|error:|failed|no state|no first" "$OUT/test.log" | tail -20
mkdir -p "$OUT/shots"; cp -r "$W/shots/." "$OUT/shots/" 2>/dev/null
cp "$W"/states-*.jsonl "$OUT/" 2>/dev/null; cp "$W"/errors.jsonl "$W"/tree-*.txt "$W"/accent-*.txt "$OUT/" 2>/dev/null; cp "$W"/texts-*.jsonl "$OUT/" 2>/dev/null; cp "$W/select.jsonl" "$OUT/select.jsonl"
cp "$W/job.json" "$OUT/job.json"
echo "$RTNAME $DTNAME" >"$OUT/device.txt"
ls "$DATA/Library/Keyboard" >>"$OUT/keyboard-dir.txt" 2>&1
xcrun simctl io "$UDID" screenshot "$OUT/final.png" 2>/dev/null
xcrun simctl shutdown "$UDID"
say done
