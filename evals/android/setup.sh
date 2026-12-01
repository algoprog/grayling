#!/bin/bash
# Inside the container: install the SDK pieces into /work/sdk (system image: Android 17, Google Play, x86_64).
set -e
S=/work/sdk
IMG="${IMG:-system-images;android-37.0;google_apis_playstore;x86_64}"
PLAT="${PLAT:-platforms;android-37.0}"
yes | sdkmanager --sdk_root=$S --licenses >/dev/null || true
sdkmanager --sdk_root=$S --install "$IMG" "$PLAT" platform-tools emulator "build-tools;37.0.0" 2>&1 | tr '\r' '\n' | grep -v -E 'Unzipping|Downloading|Computing|Fetch|Loading' | tail -5
