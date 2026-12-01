#!/bin/bash
# inside container: build the test app (debug apk + instrumentation apk) into /work/apk
set -e
export ANDROID_HOME=/work/sdk ANDROID_SDK_ROOT=/work/sdk GRADLE_USER_HOME=/work/gradle-home
mkdir -p /work/build /work/apk
rsync -a --delete /src/keyeval/ /work/build/keyeval/ 2>/dev/null || { rm -rf /work/build/keyeval; cp -r /src/keyeval /work/build/keyeval; }
cd /work/build/keyeval
echo "sdk.dir=/work/sdk" > local.properties
nice -n 10 gradle --no-daemon -q assembleDebug assembleDebugAndroidTest 2>&1 | tail -30
cp app/build/outputs/apk/debug/app-debug.apk /work/apk/app.apk
cp app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk /work/apk/test.apk
ls -la /work/apk
