#!/bin/bash
# usage: adbx.sh CONTAINER adb-args...   (adb inside the container)
C=$1; shift
docker exec $C /work/sdk/platform-tools/adb "$@"
