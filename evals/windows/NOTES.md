# Notes and open questions (what Windows and Edge suggest)

## Decisions (settled with whoever scores this)

- **The order of the Windows strip**: the candidates are recorded **left to right as shown**, the typed word left out. The left slot is the strip's first suggestion, the one
  Windows takes; the middle slot holds the typed word itself (when Windows has nothing better) or a phrase (`need to`). SPEC's "middle first" is for phone strips and is not used here.
- **Phrases** are kept whole in `s` (as what it would leave in the box): `need to`, `similar to`, `used to` from the strip and from Edge. A phrase scores right only when all
  of it continues the text, and then it saves more keys than a word.
- **Edge by plain typing and OCR, not by Tab.** I did the Tab method first (`-Mode probe`, the `edge-text-prediction-probe` job), and the check on ten sentences
  (`check/summary.json`, `check/probe-ten-sentences.jsonl`) shows it is not the same as plain typing: of 940 places the two methods agree on whether something is shown in 846;
  at 93 places plain typing shows grey text and the Tab method shows none (after a Tab and a Ctrl+Z Edge does not show the continuation of the same grey text at the next letter,
  which it does when a person types the letters: the grey text shrinks, `check/2-...png`), at 1 place the Tab method shows and plain typing does not. Where both show, the text is the same in
  126 of 135 places. So the runs are made by plain typing and OCR of the grey text; the Tab method stays in the repository as a check.

## Open

- **Texts on the strip are typed after 12 empty lines** (Notepad, zoomed out so that nothing wraps) so that the strip has room above the line to be photographed; the
  text itself is typed exactly, but the box holds 12 line breaks before it.

## auto_space of the strip (measured)

On windows-11-arm, in Notepad, with the strip showing (`hwkb.ps1 -AutoSpace`; `check/autospace.json`, picture `check/7-strip-first-candidate-taken-keys.png`): four phrases were
typed up to a part of a word (`I am going to the sto`, `Thank you for your hel`, `Could you please exp`, `We will meet at the stat`) and the strip's first (left) candidate was taken
the way a person takes it, once with the keyboard (Up arrow into the strip, then Enter) and once by a click on it; the box was read back, then a `z` was typed.
Six of the eight tries were usable (a WSL installer window had the focus in two): in all six the word was put in **with a space after it** (`I am going to the stop `, then `...stop z`;
`...explain `; `...Stat `; with a click: `...stop `, `...help `, `...explain `). The strip then showed next-word candidates (picture). So `auto_space` is **true** for the strip, measured;
the header says so. (For the API, the touch keyboard's behaviour, it was not measured here; the header keeps `true`.)

## Accuracy of the readings (by hand)

The strip (Windows 11) and Edge's grey text are read from pictures with Windows' OCR (the API is not). How good the reading is was checked by looking at random crops
(`review.py`: a sheet of ten crops, each with the reading under it; a crop is misread when any word of the reading is not what the picture shows, or a word of the picture is missing;
`check/accuracy.json` has the numbers, `check/strip-sample-*.json` and `check/edge-sample.json` the crops and the verdicts):

| | first reader | final reader |
|---|---|---|
| **strip**, English | 36 of 320 crops misread (**11.3 %**; two samples of 160: 17 and 19) | 10 of 320 (**3.1 %**; two fresh samples of 160: 4 and 6); 7 of 320 (2.2 %) when the `Co`/`co` case error (3 of the 10) is counted as fixed afterwards |
| **Edge**, 9 languages (96 of 160 crops not English) | | 1 of 158 read crops (**0.6 %**: `Description` read as `Descnption`); 2 crops had grey text that could not be read |

- **Strip, what was wrong at first**: the line being typed read as candidates (a text that wraps puts its line into the band), the small labels of a flag (`RU`, `AU`), an emoji read as a word,
  and words of the strip that the OCR lost (`a`, `I`, `it`, `as`, `Am`). **What was done** (offline from the kept pictures and in `predict.exe strips`): the OCR in seven passes (other scales,
  a white margin, the grey made dark); the ink in the strip's row that no pass read is read alone, big, with a margin (a lone stroke is an `I`, a small round letter an `a`);
  the topmost row of words only; labels, symbols and lone letters other than a/A/I left out; a strip cut by the bottom of the picture, or ink of a word that no reading could make out, is not read (1.7 % of the states: recorded as nothing shown);
  `'S` made `'s`. What is left: a word near the end of the strip that the OCR still loses (`in`, `for`), a word misread (`Wii` for `Wil`, `lid` for `I'd`, `so I` for `So I`), a strip cut by the picture that was still read. **3.1 % is over 2 %: the strip's candidates are approximate** (the header says so); the first
  suggestion is read right most of the time, the third and any phrase less often.
- **Edge** needed no change (0.6 %). The same grey text was seen by the two complete runs (2,248 places in both).
- The pictures of the final runs were kept in the artifacts of the runs (strip: all; Edge: those with grey text), so that a reading can be made again with `-Step reocr` (the workflow's `kind: reocr`, a run id and a pattern).
  What this cost: the strip's run was typed three times (the first without pictures; the second with pictures, where a lost zoom key put the strip out of the picture for a third of the states in four shards; the third with the zoom
  keys sent before each text), about 20 minutes a shard each; the OCR of all the strip's pictures was read again three times (35-45 minutes of one Windows 11 ARM computer each); Edge's 280 texts were typed twice (10 hours of machine time each).

## What could not be measured, and why

- **Windows Server 2022** (windows-2022): `TextPredictionGenerator` answers every call with an empty list (the en-US feature is installed; why it has no data was not found), and
  no suggestion strip came up in its Notepad. Nothing is recorded for it (the diagnostic is in the first runs' `diag.txt`, not kept here).
- **Windows Server 2025** has Windows' text prediction through the API (same answers as Windows 11, record for record) but **no suggestion strip for the hardware
  keyboard**: no `TextInputHost.exe` in `SystemApps`, no "Windows Input Experience" window; tried in Notepad and in a Windows Forms text box and rich text box, the setting
  `EnableHwkbTextPrediction` = 1, over several runs. The strip works on **windows-11-arm** (Windows 11 Enterprise 25H2, build 26200; its registry
  still says "Windows 10 Enterprise"), in Notepad.
- **The strip in other languages**: only English (en-US keyboard) was driven. The API was driven in all nine languages.
- **The strip's candidates are read by OCR** of a picture (the strip is drawn by `TextInputHost` and has no UI Automation tree): 3.1 % of crops had a word misread or missing (above); approximate.
- **Edge's grey text by OCR**: 0.6 % of crops misread (above); 36 of 2,248 places with grey text could not be read (recorded as nothing shown). Edge shows predictions in English only in practice (2,113 of 11,607 places; in the other eight languages 0 to 37 of 2,400-2,700).
- **Speed**: not measured. Windows' API answers in about 1 ms a call; the strip and Edge need the 700 ms / 1 s wait of the SPEC and no finer timing was taken (the Tab probe
  recorded `ms`: the box changed 1.3-1.4 s after the key, which includes the 1 s wait).
- **Word and Outlook**: not on the runners; left out as the brief says.
- **Learning**: the API has none; the strip's personalisation and typing insights are off by registry; Edge is a fresh profile without an account (it still showed predictions,
  so nothing here needed a sign-in; whether it asks Microsoft's service for them was not tested with the network off).

## Things that went wrong on the way (so that nobody repeats them)

- `tools/e2e/win-lib.ps1`'s `TypeChar` passes the character to `VkKeyScan` as ANSI: Greek, Polish and Turkish letters turn into `?` or the nearest Latin letter. `common.ps1` has `Type-Char` (VkKeyScanW).
- After the diagnostic calls (`predict.exe diag`), `GetCandidatesAsync` answered 0x87b20809 for a while: the run is made before the diagnostics and a failed call is tried again with a new generator.
- The language feature (`Language.Basic`) alone does not give prediction in another language; `Install-Language` plus the language in the user's list does (it takes 11-18 minutes per language on the images).
- Texts that start with `E` were lost in the first Edge run (the title the page puts the text in was cut at the first `|E`): typed again (`edge-text-prediction.windows-2025.again`).
- A WSL installer window pops up on the Windows 11 image now and then and takes the focus: the strip job checks the foreground before each key and closes it.
