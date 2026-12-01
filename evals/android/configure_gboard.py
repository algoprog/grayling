"""Turn off everything automatic in Gboard (version 17.x settings), through its settings screens.
usage: python3 configure_gboard.py CONTAINER      prints what each switch was and is now."""
import sys, time
from phone import Phone

ACT = "com.google.android.inputmethod.latin/com.google.android.apps.inputmethod.latin.preference.SettingsActivity"
OFF = {
    "Corrections & suggestions": ["Auto-correction", "Auto-capitalization", "Suggest contacts"],
    "Preferences": ["Double-space period", "Auto-space after punctuation", "Sound", "Key pop-up", "Emoji key"],
    "Emojis, stickers & GIFs": ["Emoji fast-access row", "Emoji in symbols keyboard", "Text-to-emoji options", "GIF category suggestions",
                                "Show emoji", "Show stickers", "Show stickers and explore options on emoji key tap"],
    "Clipboard": ["Show recently copied text and images in suggestions bar",
                  "Show addresses, phone numbers, and other items pulled from recently copied text", "Save recent screenshots in clipboard"],
}
ON = {"Corrections & suggestions": ["Suggestion strip", "Word suggestions", "Next-word suggestions"]}

p = Phone(sys.argv[1])
for page in list(OFF) + [x for x in ON if x not in OFF]:
    p.sh("am force-stop com.google.android.inputmethod.latin")
    p.sh("am start -n " + ACT + " >/dev/null")
    time.sleep(2.5)
    p.click(page)
    for t in OFF.get(page, []):
        try:
            b = p.set_switch(t, False)
            print(f"{page} / {t}: {'on' if b else 'off'} -> off")
        except RuntimeError as e:
            print(f"{page} / {t}: {e}")
    for t in ON.get(page, []):
        b = p.set_switch(t, True)
        print(f"{page} / {t}: {'on' if b else 'off'} -> on")
