"""Turn off everything automatic in HeliBoard (4.x), through its settings screens.   usage: python3 configure_heliboard.py CONTAINER"""
import sys, time
from phone import Phone

ACT = "helium314.keyboard/.settings.SettingsActivity"
OFF = ["Auto-correction", "Auto-capitalization", "Double-space period", "Autospace after punctuation", "Personalized suggestions",
       "Suggest clipboard content", "Suggest emojis", "Inline emoji search"]  # the others (contacts, apps, personal dictionary, ...) are off as it comes
ON = ["Show correction suggestions", "Next-word suggestions"]

p = Phone(sys.argv[1])
p.sh("am start -n " + ACT + " >/dev/null")
time.sleep(3)
p.click("Text correction")
for t in OFF:
    b = p.set_switch(t, False)
    print(f"{t}: {'on' if b else 'off'} -> off")
for t in ON:
    b = p.set_switch(t, True)
    print(f"{t}: {'on' if b else 'off'} -> on")
