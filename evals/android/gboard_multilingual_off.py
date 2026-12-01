"""Gboard: switch 'Multilingual typing' off in every added language, so that each strip suggests in its own language only.
usage: python3 gboard_multilingual_off.py CONTAINER"""
import sys, time
from phone import Phone

ACT = "com.google.android.inputmethod.latin/com.google.android.apps.inputmethod.latin.preference.SettingsActivity"
p = Phone(sys.argv[1])
n_entries = None
i = 0
while n_entries is None or i < n_entries:
    p.sh("input keyevent HOME")
    p.sh("am force-stop com.google.android.inputmethod.latin")
    p.sh("am start -n " + ACT + " >/dev/null")
    time.sleep(3)
    p.click("Languages")
    entries = sorted([n for n in p.dump() if n["desc"] and ", " in n["desc"] and n["cx"] == 540], key=lambda n: n["cy"])
    n_entries = len(entries)
    e = entries[i]
    p.tap(e["cx"], e["cy"]); time.sleep(1.5)
    nodes = p.dump()
    for t in nodes:
        if t["text"] == "Multilingual typing":
            sw = [n for n in nodes if n["checkable"] and n["cx"] > 900 and abs(n["cy"] - t["cy"]) < 100]
            if sw and sw[0]["checked"]:
                p.tap(sw[0]["cx"], sw[0]["cy"]); time.sleep(1)
                p.click("Navigate up", wait=2)  # leaving the page saves it (killing the app before does not)
                print(e["desc"], ": multilingual typing on -> off")
            else:
                print(e["desc"], ": multilingual typing already off")
    i += 1
