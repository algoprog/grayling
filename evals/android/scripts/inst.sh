#!/bin/bash
# usage: inst.sh CONTAINER [instrument args...]   -> runs ProbeTest
C=$1; shift
A="docker exec $C /work/sdk/platform-tools/adb"
$A install -r -g /work/apk/app.apk >/dev/null && $A install -r -g -t /work/apk/test.apk >/dev/null
