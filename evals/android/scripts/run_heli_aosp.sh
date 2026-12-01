#!/bin/bash
A=/work/sdk/platform-tools/adb
$A shell ime set helium314.keyboard/.latin.LatinIME
sleep 3; $A shell input keyevent HOME
$A shell am instrument -w -e system heliboard -e out hb_en -e wait 200 -e lang en -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/hb_en.v2.log 2>&1
$A shell ime set com.android.inputmethod.latin/.LatinIME
sleep 3; $A shell input keyevent HOME
$A shell am instrument -w -e system aosp -e out ao_en -e wait 200 -e lang en -e class org.grayling.evals.app.RunTest#run org.grayling.evals.app.test/androidx.test.runner.AndroidJUnitRunner > /work/logs/ao_en.v2.log 2>&1
