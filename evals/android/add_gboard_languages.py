"""Add Gboard keyboards for the languages of the texts (their packs install without an account). usage: python3 add_gboard_languages.py CONTAINER
Each language is added alone with 'Multilingual typing' off, so its strip shows that language only."""
import sys, time
from phone import Phone

ACT = "com.google.android.inputmethod.latin/com.google.android.apps.inputmethod.latin.preference.SettingsActivity"
LANGS = [("Spanish", r"Español \(Latinoamérica\)"), ("German", r"Deutsch \(Deutschland\)"), ("French", r"Français \(France\)"),
         ("Portuguese", r"Português \(Brasil\)"), ("Italian", r"Italiano \(Italia\)"), ("Greek", r"Ελληνικά.*"),
         ("Polish", r"Polski.*"), ("Turkish", r"Türkçe.*")]

p = Phone(sys.argv[1])
for q, pick in LANGS:
    p.sh("input keyevent HOME")
    p.sh("am force-stop com.google.android.inputmethod.latin")
    p.sh("am start -n " + ACT + " >/dev/null")
    time.sleep(3)
    p.click("Languages")
    p.click("Add keyboard")
    p.tap(571, 385); time.sleep(1)
    p.sh("input text " + q); time.sleep(2)
    p.click(pick)
    time.sleep(1.5)
    nodes = p.dump()
    sw = [n for n in nodes if n["checkable"] and n["cx"] > 900 and not n["id"].endswith("checkbox")]
    for n in nodes:  # Multilingual typing: off
        if n["text"] == "Multilingual typing" and sw:
            s = min(sw, key=lambda w: abs(w["cy"] - n["cy"]))
            if s["checked"]:
                p.tap(s["cx"], s["cy"]); time.sleep(0.8)
    p.click("Done", wait=2)
    print("added", q)
