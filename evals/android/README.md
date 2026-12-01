# Phone keyboards: how they are driven

The keyboards of Android phones, typed into by the Android emulator, as a person would: by tapping the keyboard's own keys. What the
suggestion strip shows before every character is recorded (format and scoring: `../SPEC.md`).

| system | what it is | how it is installed |
| --- | --- | --- |
| `gboard` | Google's keyboard | as it comes in Google's emulator image (Android 17, API 37.0, "Google Play" image) |
| `heliboard` | HeliBoard (AOSP's engine, with its English dictionary) | release APK from the project's GitHub |
| `futo` | FUTO Keyboard (predicts with a transformer on the phone) | release APK from FUTO's GitHub; its strip is read from screenshots by OCR (see `NOTES.md`) |
| `aosp` | the plain AOSP keyboard (LatinIME of the AOSP image) | as it comes in the AOSP image (`default`, Android 17) |

Exact versions, settings that were turned off, and what could not be measured are in the header of each run file in `../runs/<system>/`
and in `NOTES.md`.

## Parts

* `Dockerfile`: ubuntu 24.04, JDK 17, Google's command line tools, the emulator, Gradle. `docker build -t gray-android evals/android`.
* `setup.sh`, `emu.sh`: (inside the container) install a system image into `/work/sdk`, make an AVD and start it headless
  (`-no-window -no-audio -gpu swiftshader_indirect -no-snapshot`, 4 GB, 4 cores, KVM).
* `keyeval/`: the Gradle project. `app/src/main`: the test app (one multi-line `EditText`, no autofill, no capitalisation flags,
  `IME_FLAG_NO_PERSONALIZED_LEARNING`). `app/src/androidTest`: the instrumentation: `RunTest` (types the texts and records the strip),
  `Profile` (where each keyboard's keys and strip are in its accessibility tree), `Dev` (access to the keyboard window), `ProbeTest`
  (dumps the keyboard's accessibility tree, to write a new profile).
* `build_app.sh`: builds both APKs (`/work/apk/app.apk`, `/work/apk/test.apk`).
* `phone.py`, `configure_gboard.py`, `configure_heliboard.py`, `configure_futo.py`, `add_gboard_languages.py`,
  `gboard_multilingual_off.py`: turn the automatic things off in each keyboard's settings, by its own settings screens.
* `ocr_strip.py`, `ocr/fu_corrections.json`, `scripts/make_lexicon.py`: FUTO's strip words (OCR of the saved pictures, run in the container with a venv that has `rapidocr-onnxruntime`: `python3 -m venv --system-site-packages /work/ocrvenv && /work/ocrvenv/bin/pip install rapidocr-onnxruntime`); the corrections made by eye.
* `make_check.py`, `check/`: check sheets and the screenshots of states.
* `scripts/`: the shell scripts that ran the whole thing (inside the containers).
* `collect.py`: pulls the records off the phone and writes `../runs/<system>/<date>.jsonl` (gzip when over 2 MB).
* `check/`: screenshots taken in states of the runs, to check by eye that what was recorded is what the strip shows.

## Reading the strip

The keyboard's window is read through the accessibility service. Two things matter: (1) the accessibility client caches node information until an event
invalidates it, and a keyboard that changes its strip without an event looks stale: the left and right items lagged behind the screen in about a third of the
states of Gboard. `Dev.ime()` therefore clears that cache (`UiAutomation.clearCache()`, by reflection) before each read. (2) FUTO's strip is not in the tree
at all, and its key tree stays on the letters page; see `NOTES.md`.

## How a text is typed

For every text the box is emptied (`setText("")`, `restartInput`) with the keyboard up, then for each character:

1. the keyboard's window is read through `UiAutomation.getWindows()` (`FLAG_RETRIEVE_INTERACTIVE_WINDOWS`): the strip's nodes
   (text or content description, position) and the keys' nodes;
2. the state is taken when the strip has not changed for `wait_ms` (read every 25 ms; at most 1 s): it is recorded as
   `{"id","n","s"}`, `s` ordered middle, left, right; non-words (emoji, icons) and a copy of what is typed are left out;
3. the character is typed by injecting a touch on its key (found by its node: content description = the character).
   Shift for capitals; the symbols page (`?123`) for digits and signs; accented letters by a long press on the base letter and a
   touch on the popup key. Where a key cannot be found, the character is put in by a key event and the keyboard has to notice
   (counted in the run's stats as `key_event_chars`);
4. the box is compared with the text so far (one more try on a missed tap).

After each text the box must equal the text exactly; else once more, else `{"id","error"}`.

`<out>.raw.jsonl` holds what the strip showed before the filter (slot and text) and the milliseconds from the tap to its last change.

## Run again

```bash
docker build -t gray-android evals/android
W=$PWD/evals/android; D=$PWD/android-work; mkdir -p $D
# SDK pieces (once): Google Play image for Gboard, the AOSP image for the rest
docker run --rm -v $D:/work -v $W:/src:ro gray-android bash /src/setup.sh
docker run --rm -e IMG="system-images;android-37.0;default;x86_64" -v $D:/work -v $W:/src:ro gray-android bash /src/setup.sh
docker run --rm -v $D:/work -v $W:/src:ro gray-android bash /src/build_app.sh
# an emulator (name, port); the image is chosen with IMG
docker run -d --name gray-emu1 --device /dev/kvm --cpus 4 -v $D:/work -v $W:/src:ro gray-android bash /src/emu.sh emu1 5554
# then (per keyboard): install the APKs, configure, push the texts, run
```

The commands used for each system, in order, are in `NOTES.md`.
