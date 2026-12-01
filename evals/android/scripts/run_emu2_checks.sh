#!/bin/bash
A=/work/sdk/platform-tools/adb
run() { # name system ime
  $A shell ime set $3; sleep 3; $A shell input keyevent HOME
  $A shell run-as org.grayling.evals.app rm -rf files/shots files/as_$1.autospace.json files/sh_$1.shots.json files/sh_$1.shotraw.jsonl files/strip_sh_$1
  $A shell am instrument -w -e system $2 -e out as_$1 -e mode autospace -e wait 200 -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/as_$1.log 2>&1
  SH=$(cat /work/shots_$1.txt)
  $A shell am instrument -w -e system $2 -e out sh_$1 -e mode shots -e wait 200 -e shots "$SH" -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/sh_$1.log 2>&1
  mkdir -p /work/shotsout_$1; $A exec-out run-as org.grayling.evals.app tar -C files -cf - shots > /work/shotsout_$1/shots.tar
  $A shell run-as org.grayling.evals.app cat files/sh_$1.shots.json > /work/sh_$1.shots.json
  $A shell run-as org.grayling.evals.app cat files/as_$1.autospace.json > /work/as_$1.autospace.json
  $A exec-out run-as org.grayling.evals.app tar -C files -cf - strip_sh_$1 > /work/shotsout_$1/strip.tar 2>/dev/null
}
run hb heliboard helium314.keyboard/.latin.LatinIME
run ao aosp com.android.inputmethod.latin/.LatinIME
run fu futo org.futo.inputmethod.latin/.LatinIME
echo done > /work/logs/emu2_checks.done
