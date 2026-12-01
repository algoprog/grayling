#!/bin/bash
A=/work/sdk/platform-tools/adb
$A shell input keyevent HOME
$A shell run-as org.grayling.evals.app rm -rf files/shots files/as_gb.autospace.json files/sh_gb.shots.json files/sh_gb.shotraw.jsonl
$A shell am instrument -w -e system gboard -e out as_gb -e mode autospace -e wait 200 -e subtype 1594443099 -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/as_gb.log 2>&1
SH=$(cat /work/shots_gb.txt)
$A shell am instrument -w -e system gboard -e out sh_gb -e mode shots -e wait 200 -e subtype 1594443099 -e shots "$SH" -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/sh_gb.log 2>&1
mkdir -p /work/shotsout_gb; $A exec-out run-as org.grayling.evals.app tar -C files -cf - shots > /work/shotsout_gb/shots.tar
$A shell run-as org.grayling.evals.app cat files/sh_gb.shots.json > /work/sh_gb.shots.json
$A shell run-as org.grayling.evals.app cat files/as_gb.autospace.json > /work/as_gb.autospace.json
echo done > /work/logs/emu1_checks.done
