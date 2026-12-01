#!/bin/bash
# Inside the container: make (once) and start a headless emulator.  usage: emu.sh NAME [PORT]
set -e
mkdir -p /work/sdk/cmdline-tools; [ -d /work/sdk/cmdline-tools/latest ] || cp -r /opt/android-sdk/cmdline-tools/latest /work/sdk/cmdline-tools/latest
NAME=${1:-emu1}; PORT=${2:-5554}
export ANDROID_SDK_ROOT=/work/sdk ANDROID_HOME=/work/sdk ANDROID_AVD_HOME=/work/avd
export PATH=/work/sdk/emulator:/work/sdk/platform-tools:/work/sdk/cmdline-tools/latest/bin:$PATH
IMG="${IMG:-system-images;android-37.0;google_apis_playstore;x86_64}"
mkdir -p $ANDROID_AVD_HOME
if [ ! -d $ANDROID_AVD_HOME/$NAME.avd ]; then
  echo no | avdmanager create avd -n $NAME -k "$IMG" -d pixel_6 --force >/dev/null
  cat >> $ANDROID_AVD_HOME/$NAME.avd/config.ini <<EOC
hw.ramSize=4096
hw.cpu.ncore=4
disk.dataPartition.size=8G
hw.keyboard=no
hw.lcd.density=420
showDeviceFrame=no
EOC
fi
exec nice -n 10 emulator -avd $NAME -port $PORT -no-window -no-audio -gpu swiftshader_indirect -no-snapshot -no-boot-anim -accel on -memory 4096 -cores 4 -no-metrics
