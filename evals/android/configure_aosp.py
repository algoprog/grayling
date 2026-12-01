"""Turn off everything automatic in the AOSP keyboard (LatinIME of Android 17).   usage: python3 configure_aosp.py CONTAINER"""
import sys, time
from phone import Phone

ACT = "com.android.inputmethod.latin/.settings.SettingsActivity"
p = Phone(sys.argv[1])
p.sh("input keyevent HOME"); p.sh("am force-stop com.android.inputmethod.latin")
p.sh("am start -n " + ACT + " >/dev/null")
time.sleep(3)
p.click("Text correction")
for t, want in (("Auto-correction", False), ("Personalized suggestions", False), ("Suggest Contact names", False),
                ("Show correction suggestions", True), ("Next-word suggestions", True)):
    b = p.set_switch(t, want)
    print(f"Text correction / {t}: {'on' if b else 'off'} -> {'on' if want else 'off'}")
p.back()
p.click("Preferences")
for t in ("Auto-capitalization", "Double-space period", "Sound on keypress", "Popup on keypress", "Vibrate on keypress"):
    try:
        b = p.set_switch(t, False)
        print(f"Preferences / {t}: {'on' if b else 'off'} -> off")
    except RuntimeError as e:
        print(f"Preferences / {t}: {e}")
