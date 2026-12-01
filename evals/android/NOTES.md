# Notes on the phone keyboards (evals/android)

What was run, how, what is odd, what could not be measured. The runs are in `../runs/<system>/2026-11-30.jsonl(.gz)`; what the strip showed before the filter and
the time to its last change are in `../runs/<system>/raw/`.

## Questions

None that block anything. Two choices that were made and can be changed:

* The stability wait is 200 ms (the spec says 150 ms, at most 1 s) for Gboard, HeliBoard and the AOSP keyboard, 300 ms for FUTO (a change of the strip's
  pixels). The emulators run four cores each on a loaded computer; with 600 ms against 150 ms a Gboard test text differed in 3 of 143 states.
* FUTO's numbers rest on OCR (below). If an exact FUTO is wanted, the only way is a build of FUTO that logs its suggestions, which the spec rules out ("never a build of ours").

## Systems

| system | version | how | states |
| --- | --- | --- | --- |
| `gboard` | 17.2.2.895242737-preload-x86_64 | in Google's emulator image `system-images;android-37.0;google_apis_playstore;x86_64` (Android 17, API 37.0; the newest stable Android whose image has Gboard) | 280 texts, 31,241 states (English 60 + 60, and 20 each in es, de, fr, pt, it, el, pl, tr) |
| `heliboard` | 4.2 (4201) | release APK from github.com/HeliBorg/HeliBoard, on the AOSP image (`default`) | English, 120 texts, 11,607 states |
| `futo` | 0.1.30 (11751) | release APK from github.com/futo-org/android-keyboard, on the AOSP image | English, 120 texts, 11,607 states |
| `aosp` | the image's LatinIME ("17", versionCode 30), Android 17 AOSP image `default` | as it comes | English, 120 texts, 11,607 states |

All texts typed exactly: Gboard 280 of 280, HeliBoard 120 of 120, FUTO 120 of 120, AOSP 120 of 120; no text was left out. Every character was typed by tapping the
keyboard's own key (found by its accessibility node, or by a measured layout for FUTO's symbols page); **no character was put in by a key event** (counter
`key_event_chars` is 0 in every run) and no tap had to be repeated. Capitals with Shift, digits and signs on the symbols page, accented letters with a long press
and a touch on the popup key (Turkish: the layout's own keys, which Gboard names "S, cedilla" and so on).

The system images, the three APKs' hashes and the commands are in `README.md`, `scripts/` and each run file's header. The states of n = length (after the last
character) that the driver also records are left out of the run files, as the spec asks (n = 0 … length − 1).

### Settings that were turned off

* **Gboard**: auto-correction, auto-capitalisation, double-space full stop; (off as shipped: automatic space after punctuation, key sound, contact suggestions);
  key pop-up; the dedicated emoji key, emoji fast-access row, emoji in the symbols keyboard, text-to-emoji, GIF category suggestions, emoji and sticker suggestions
  on the strip, the sticker and explore options; clipboard suggestions (copied text and addresses) and saving screenshots in the clipboard; multilingual typing in
  every language (so that each strip suggests in its language only). Left on: suggestion strip, word suggestions, next-word suggestions. *Learning*: Gboard has no
  switch for it in this version; the test field sets `IME_FLAG_NO_PERSONALIZED_LEARNING` (Gboard then shows its incognito icon and learns nothing); a text typed
  twice gave the same 20 sampled states each time. *Inline suggestions ("smart compose")*: no grey text appeared in the test field, so there is no `gboard-inline`
  system.
* **HeliBoard**: auto-correction, auto-capitalisation, double-space full stop, personalised suggestions (its learning), clipboard suggestions, emoji suggestions and
  inline emoji search (the others, contact and app name look-up, personal dictionary, auto-space after punctuation, are off as shipped). Left on: correction
  suggestions, next-word suggestions, the offensive-word block.
* **FUTO**: auto-correction, personalised suggestions, emoji suggestions, auto-capitalisation, double-space full stop, popup on key press, inline autofill; the
  "automatic spaces" mode set to "Immediate space after suggestions" (not "… and punctuation"). Left on: the suggestion bar, the transformer language model.
* **AOSP**: auto-correction, auto-capitalisation, double-space full stop, personalised suggestions, key sound, popup and vibration (contact names off as shipped).
  Left on: correction suggestions, next-word suggestions, the offensive-word block.

### What Gboard fetched

Gboard fetched, without an account and from `www.gstatic.com` only, on its first start and when languages were added: the English next-word model (`tflite-nwp`
zips, two versions of about 2 MB), spell-check packs for en, es, fr, pt (13 to 14 MB each), emoji, expression and concept models, language-identification models,
emoticon descriptions and animated art (45 different URLs). Its word lists are in the image. For de, it, el, pl and tr no pack appeared in the log; the strip
suggested words in those languages nevertheless. Network was switched off (airplane mode) while the texts were typed.

### What "auto_space" is, per system

Measured once per system: type "I thin", touch the first suggestion, look at the box; then type one more letter. Gboard and FUTO put the word and a space in at once.
HeliBoard and the AOSP keyboard put in the word, and the space with the next letter ("I think" → "I think x"; a pending space). All four are `auto_space: true`; for
the score that is the same (the space is free whenever the text goes on with a space).

## The strip was stale, until the cache was cleared (the largest thing that went wrong)

The first full runs of Gboard, HeliBoard and the AOSP keyboard were thrown away. The check by eye (screenshot against record) showed that in about 6 of 20 Gboard
states the **left and right** items of the record were those of an earlier state (the screen: `effo | effort | efforts`; the record: `effort, ef, effect`), while the middle
one was right. Waiting 3 s did not help: the accessibility client keeps node information in a cache that only an accessibility event invalidates, and the keyboards
do not send one when only their suggestions change. `UiAutomation.clearCache()` before every read fixes it (checked again with the screenshots: 20 of 20 states of each
system agree). All records here were made with the fixed reader. The old, stale ones are not in the repository.

## FUTO: the strip is read by OCR

FUTO draws its suggestions without accessibility nodes (its Compose bar exposes the buttons; `SuggestionItemText` nodes appeared in the tree only later and could not be trusted, as the same window's key nodes were stale), and
its key tree keeps listing the letter keys after a page change. So: the keyboard page (letters or symbols) is found from a screenshot (the bottom-left key), the
symbols page uses measured key positions, the letters page the tree; the strip is cropped from a screenshot at every state, its pixels decide when it is stable,
and the crops were read afterwards (`ocr_strip.py`): the three slots by RapidOCR (ONNX models) and Tesseract 5.3.4 that vote, with a check against a word list (the
words the other keyboards' strips showed), a rule for capitals by height (33–34 px against 25 px) and for one stroke ("I") or a stroke with a dot ("i").

**Accuracy, checked by eye, in order** (each time pictures of the strip with the reading printed under them):

1. First version (RapidOCR alone, Tesseract for single letters): in the first 50 pictures of a random sample, **5 had a misread word (10%)** (`good` read as `poob`, a lone `i` or `f` read as `I`). I stopped there and added the voting.
2. Second version (the two engines vote, check against a word list): a random sample of 160 strip pictures (seed 7777): **2 had a misread word (1.25%)**, both "so" read as "SO".
3. The two engines disagreed on 561 of the 9,859 different slot pictures (5.7%). All 561 were looked at; **55 wrong readings were corrected by hand** (`ocr/fu_corrections.json`:
   `ill` read as `il`, `macOS` as `macos`, `I'll` as `wv`, `curs` as `cuts`, `Step` as `step`, "ranger's" as "rangers", …); the rule for capitals by height was added.
4. Final version, **a new random sample of 160 pictures (seed 99): 0 with a misread word** (by the rule of three, below 1.9% with 95% confidence).
5. The check against screenshots (below) then showed a lone lower-case letter read as a capital ("s" as "S"); a single-letter height rule was added, the 11 slot pictures it
   changed were all looked at and are right.

**Not checked**: pictures on which both engines agreed, beyond the 160; words that fill the slot (467 of the 9,859 slot pictures, 4.7%, touch the picture's
edge; FUTO squeezes long words but cuts some, and the crop begins at the strip's first slot) may be read short. **Read FUTO's numbers as right to within about 2%.**
FUTO's `wait_ms` is 300 (a pixel change of the crop). The run of FUTO was done in two parts, the first interrupted when the symbols-page problem showed up (its 50 good texts were kept; the typing
of those was done by the earlier reader, the strip is pixels and does not depend on it).

## Check by eye (20 states per system)

For each system 20 random states (seeds fixed in `scripts/`), replayed on the emulator and photographed; the typed text and the strip as the screen showed them were
compared with what the run recorded. Results: Gboard 20 of 20 agree (and the replay read exactly what the first run recorded in all 20), HeliBoard 20 of 20, AOSP 20 of 20, FUTO 19 of 20 (the
lower-case "s" above, fixed). Six per system are in `check/` with `check/README.md`.

## What was odd, or could not be measured

* **The AOSP keyboard** drew no keyboard at first (the input method's window was visible and empty) because the emulator reports a hardware keyboard; setting
  `show_ime_with_hard_keyboard` to 1 and restarting its process fixed it. It shows **no next-word suggestions** (its strip is empty after a space), unlike the others.
* **Gboard's strip** has the typed word itself on its left (a copy of what is typed; left out, as the spec says), the best suggestion in the middle. HeliBoard and the AOSP keyboard have
  the best suggestion in the middle too; FUTO also. The records list middle, left, right.
* **Turkish** for Gboard is the Cyprus layout the picker offered (Turkce (Kibris), Turkce-Q); the letters are the same. Greek was typed with the tonos letters by long press.
* **Gboard multilingual typing** had to be switched off for the language added first, because with it on the English strip showed words in other added languages ("Ich").
* **Not measured**: SwiftKey (Microsoft distributes it only through Google Play and the App Store; swiftkey.com has no APK link) and Samsung's keyboard (preinstalled on Samsung phones; Galaxy
  Store or Play) could not be had from their makers without an account or a shop. HeliBoard, FUTO and the AOSP keyboard for languages other than English were not run (the spec asks English).
* **Time of a run** (a text of 100 characters takes about a minute): HeliBoard English 73 min, AOSP English 73 min, FUTO English about 2 h (65 min for the second part, 70 texts), Gboard English 60 min and
  all nine Gboard runs 173 min. With two emulators in parallel the whole set took about 3 hours of typing after the fixes.
* **Latency**: `raw/` has for each state the time from the key to the last change of the strip (tree read every 25 ms); median about 100 to 150 ms for Gboard.
  The emulator is slower than a phone, and FUTO's time includes a screenshot per read; use the numbers only to compare within a system.
* The emulator draws keyboards with swiftshader; touch events are injected, with a 25 ms press; key pop-ups were off where the keyboard has the setting.
