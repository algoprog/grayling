#!/bin/bash
# What a runner has: versions, simulator runtimes, tools, spell-checker languages, assets for inline predictions. Output in $OUT.
set -u
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${OUT:-$ROOT/probe-out}"; mkdir -p "$OUT"
{
  echo "## sw_vers"; sw_vers; uname -m
  echo "## xcode"; xcodebuild -version; xcode-select -p; ls /Applications | grep -i xcode
  echo "## swift"; swiftc --version
  echo "## runtimes"; xcrun simctl list runtimes
  echo "## devicetypes (iPhone)"; xcrun simctl list devicetypes | grep -i iphone
  echo "## devices"; xcrun simctl list devices | head -40
  echo "## brew"; brew --version | head -1; brew info xcodegen 2>&1 | head -3
  echo "## whoami"; whoami; csrutil status
} >"$OUT/system.txt" 2>&1
mkdir -p "$OUT/mac"
swiftc -O "$ROOT/evals/apple/mac/main.swift" -o "$OUT/maccheck" >"$OUT/mac-build.txt" 2>&1 || cat "$OUT/mac-build.txt"
[ -x "$OUT/maccheck" ] && "$OUT/maccheck" --probe >"$OUT/mac-probe.txt" 2>&1
{
  echo "## AssetsV2"; ls -la /System/Library/AssetsV2 2>&1 | head -50
  find /System/Library/AssetsV2 -maxdepth 3 2>/dev/null | head -200
  echo "## linguistic data / language model assets"
  find /System/Library/AssetsV2 /Library/Assets* /System/Library/Assets* -maxdepth 4 2>/dev/null | grep -i -E "linguistic|languagemodel|predict|inline|LanguageModeling|spell|dictionar" | head -100
  echo "## defaults"; defaults read -g NSAutomaticInlinePredictionEnabled 2>&1; defaults read -g 2>/dev/null | grep -i -E "predict|inline|Lang" | head
  echo "## apple intelligence"; defaults read com.apple.CloudSubscriptionFeatures.optIn 2>&1 | head -5
  echo "## NSSpellChecker dictionaries"; ls /System/Library/LinguisticData 2>&1 | head -80; ls /Library/Spelling ~/Library/Spelling 2>&1 | head
} >"$OUT/assets.txt" 2>&1
echo done
