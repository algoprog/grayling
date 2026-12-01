# Apple's own suggestions: the iPhone keyboard and macOS

What a person is shown while typing on an iPhone (the QuickType bar) and on a Mac (the system's word completions), recorded for the texts of
`evals/data/texts.jsonl` in the format of [`evals/SPEC.md`](../SPEC.md). Everything runs on GitHub's hosted Macs; no Apple ID, no device, nothing
downloaded from Apple outside the system.

| record file (`evals/runs/…/2026-11-30.jsonl`) | what it holds | texts / states | states with something shown |
|---|---|---|---|
| `ios-quicktype` | the suggestions of the iPhone keyboard's bar (iOS 26.5 simulator, iPhone 17, Xcode 26.6, macos-26 runner) | 280 / 31 241 | 25 503 |
| `macos-completions` | `NSSpellChecker.completions(forPartialWordRange:in:language:inSpellDocumentWithTag:)`, first 3 (macOS 26.7.2) | 280 / 31 241 | 26 221 |
| `macos-candidates` | `NSSpellChecker.requestCandidates(forSelectedRange:in:types:options:inSpellDocumentWithTag:completionHandler:)`, first 3 | 280 / 31 241 | 22 952 |

(`evals/runs/ios-inline/2026-12-01.jsonl`, English only: 119 texts, 11 507 states, 2 210 with grey text; one text is an error line; see [inline.md](inline.md).) Shown, by language, en es de fr pt it el pl tr:

- QuickType: 10849/11607, 2370/2605, 2058/2431, 2191/2677, 2227/2414, 2103/2478, 1578/2516, 2116/2399, **11/2114**.
- completions: 11031/11607, 2001/2605, 1848/2431, 2075/2677, 1868/2414, 1867/2478, 1978/2516, 1918/2399, 1635/2114.
- candidates: 11237/11607, 2051/2605, 1926/2431, 2128/2677, 1900/2414, 1929/2478, **0/2516, 0/2399**, 1781/2114.

`python3 evals/apple/check.py evals/runs/ios-quicktype/*.jsonl …` checks a record file against the spec (every text present or an error line, `n` from 0
to len − 1 once each, `s` a list of words that are not a copy of the typed one). All three pass; no text is an error line.

## iPhone (QuickType)

Files: `ios/project.yml` (XcodeGen), `ios/App/App.swift` (a plain, empty `UITextView`), `ios/UITests/Typing.swift` (the typist and the reader),
`ios/run.sh` (one job), `merge.py` (raw states to records), `select.py`, `plan.json`, `shots/` (three pictures).

How a job works:

1. `run.sh` picks the newest iOS runtime (`xcrun simctl list runtimes`: iOS 26.2, 26.4 and 26.5 on `macos-26`; `macos-15` has up to 26.1 and 18.x) and the newest
   plain iPhone device type, makes a fresh device, sets the preferences (below) and **one** keyboard for the language (`AppleKeyboards`, `AppleLanguages`,
   `AppleLocale`), and reboots it.
2. For every text the test asks `run.sh` to **reset the keyboard** (below), launches the app (an empty box), and types the text **one character at a time through
   the software keyboard**: touches on the keys, shift for a capital, a switch of layer for digits and punctuation, press-and-hold on the base letter and a drag to
   the popup for an accented letter. The places of the keys come from the accessibility tree (`app.debugDescription`; the keyboard's snapshot takes 10 s and fails).
   `typeText` is not used for the text: with it the bar stops following after the first letter (seen on this runtime; the bar stayed on the first letter's words).
3. **Accents.** The popup of a press-and-hold is not in the tree while the finger is down. So before the texts, `testCalibrate` sweeps a drag from the base key over the
   strip above it for every accented letter of the job, reads from the app what was inserted, and keeps where each letter is (`accents.json` in the artifact). A letter that
   has a key of its own (ñ, ä, ö, ü, ç, ğ, ş, ı, the Greek letters) is tapped. The gesture is checked after every use (the box must hold the typed text); it is repeated up to
   twice, after deleting a wrong letter; 8 states of the records come from such a second try. Greek final sigma: the key σ is tapped, the keyboard makes ς itself at the
   end of a word and changes it back when a letter follows (the check allows that). Turkish: I is shift + the dotless key.
4. Before every character (and after the last one) the test reads the bar: the element labelled `Typing Predictions` in the keyboard's accessibility tree and its labelled
   children. It reads again until two reads agree and 150 ms have passed (`wait_ms` 150, at most 1 s; at the first state of a text up to 8 s: a keyboard that has just
   started needs a while). A read takes 0.1 to 0.3 s and comes 0.8 s or more after the touch started.
5. The app writes the text of the box after every change (`texts-<i>.jsonl`). `merge.py` checks that the box held exactly the typed prefix at every state; a text that
   fails becomes `{"id","error"}`. (The 8 states whose text changed twice are the second tries of an accent.)
6. `merge.py` turns the raw items into `s`: the item in the middle first, then left, then right; the quoted copy of the typed word (`“ques”`, `„ko”`, `«les»`), any
   copy of the typed word and items without a letter (emoji) are left out. The strip shows whole words, which is what is put in the box in place of the word
   being typed; `auto_space` is true. `ms` of a state is the time from the end of the touch to the last change of the bar (median 157 ms, p90 347 ms over all
   states; a touch itself takes about 0.8 s, so these are not keystroke-to-screen times).

The keyboard is a remote view in iOS 26 (`_UIRemoteKeyboardPlaceholderView`), so the bar cannot be read inside the app: the test's accessibility tree is the only
way. No private selector is used anywhere; class names and labels only.

**What was turned off, and how it is known.** Auto-correction, auto-capitalisation, the full stop shortcut (`KeyboardAutocorrection`, `KeyboardAutocapitalization`,
`KeyboardPeriodShortcut`, `KeyboardPrediction` kept on; also smart punctuation, check spelling and the first-use sheets), written with `simctl spawn … defaults write` to
`com.apple.Preferences`, `com.apple.keyboard.preferences` and the global domain (the dump of what was read back is `prefs.txt` in each job's artifact), and the text view asks
for no inline predictions, no smart quotes or dashes. `autocorrectionType` stays at its default: `.no` removes the bar. The proof is the box itself: it must hold exactly the
typed text after every character. (With auto-correction left on, "How" became "how" at the first space and the check failed: it does catch it.)

**Nothing learnt between texts.** Typing a word five times made the keyboard offer it; with the simulator's `Library/Keyboard` removed it was still offered in the next text,
so removing the files is not enough: the keyboard process (`com.apple.TextInput.kbd`) holds it. Before every text `run.sh` removes the folder **and kills that process** (it
restarts by itself), the app is started fresh, and a control with the same words showed no trace in the next text (GitHub runs 46377138629 `learn-reset` and 46374957243
`learn-noreset`). A fresh simulator per job; the shards are about 2 400 characters.

**What is not like a phone, or not measured.**

- The simulator has language data for some languages only: Turkish shows only the quoted copy of what is typed (11 states with something else of 2114), Greek words
  in 63 % of the states, the others 82 to 94 %. The records say what the simulator showed; nothing is faked.
- With auto-capitalisation off (as the spec says) the bar of an empty box is empty: **no state at n = 0 of any text has a suggestion**, in any language
  (a first run with auto-capitalisation on showed *I, The, I'm*).
- Every touch is in the middle of a key, so nothing is corrected for slips.
- Wait times: the first state of a text waits up to 8 s for a bar, so a text costs about 1 minute of set-up. A job of 20 texts took 1.3 to 1.6 hours (4 690 to 5 860 s of typing), the 30 English messages 2 hours.

How the records came to be (for whoever runs it again): the jobs of `plan.json` ran as GitHub run 46411693700 (the jobs of Greek and the second shard of the English messages
were cancelled by GitHub without having run), and the texts that failed (an accessibility time-out of the test, a shift that did not take, the final sigma and the Turkish
capital I in the first version of the check) ran again with `ids` in `plan.json` (runs 46461937432, 46469583634, 46473401042, 46485855261, 46490161592, 46499269528);
`merge.py ios <folder> …` takes the result of the last folder that has one for a text.

## macOS

`mac/main.swift`, compiled with `swiftc` on the runner, calls `NSSpellChecker` for every state of every text with the text before the caret (nothing after it), no
window, the language set explicitly (`en`→`en`, `es`→`es`, `de`→`de`, `fr`→`fr`, `it`→`it`, `el`→`el`, `pl`→`pl`, `tr`→`tr`, `pt`→`pt_BR`; all nine are in
`availableLanguages` of macOS 26.7.2: en, en_CA … ko; none had to be left out). The partial word is the trailing run of letters, digits and apostrophes.

- *completions*: the list of F5 / Esc / Option-Esc: `completions(forPartialWordRange:in:language:inSpellDocumentWithTag:)` with the partial word's range (an empty range at the
  end after a space, which gives the next words). The first 3; copies of the typed word left out.
- *candidates*: `requestCandidates(forSelectedRange:in:types:options:inSpellDocumentWithTag:completionHandler:)` with the caret at the end, `types` = correction |
  replacement | reference (raw bit 1 << 14, not named in Swift), `options` = the orthography of the language. Results of type 8192 (a word and the space after it) are
  taken, emoji results (type 16384) are not. The first 3, trailing space dropped (`auto_space` is true), copies of the typed word left out. **For Greek and Polish the call
  returns nothing at all** (0 states with a result); the record is empty for them, and the completions file has them.

A first call into a language may load its data, so each language is warmed up before the run. The tag of the document is new for the run and nothing is added to the user
dictionary: nothing is learnt. The 280 texts take 470 s. One oddity kept as it came: `completions` for `I would lik` is empty (also on a second call) while `candidates`
gives *like, likely, liked*.

## Inline predictions (grey text)

Not on the Mac runner; yes in the iPhone simulator. See [inline.md](inline.md) and the record `ios-inline`.

## Run it again

```
python3 /path/to/ci.py push . HEAD evals-apple      # a push to evals-apple runs .github/workflows/evals-apple.yml from evals/apple/plan.json
```

`plan.json` lists the jobs: `mac` (runner, languages) and `ios` (runner, language, set, shard `i/n`, `prefs`, `ids` to run only some texts, `inline`). The workflow does not run
on `main`. `merge.py` and `check.py` turn the artifacts into the record files. At most four Mac jobs of ours at a time (`par`).
