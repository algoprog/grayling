#!/bin/bash
# Gboard: English, then the other languages (one after another); wait 200 ms
A=/work/sdk/platform-tools/adb
$A shell input keyevent HOME
$A shell am instrument -w -e system gboard -e out gb_en -e wait 200 -e lang en -e subtype 1594443099 -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/gb_en.v2.log 2>&1
for t in "es 165668238" "de -987746381" "fr -748389727" "pt 940783734" "it 786941554" "el 1164656182" "pl 603862034" "tr -691952124"; do
  set -- $t
  $A shell input keyevent HOME
  $A shell am instrument -w -e system gboard -e out gb_$1 -e wait 200 -e lang $1 -e subtype $2 -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/gb_$1.v2.log 2>&1
done
