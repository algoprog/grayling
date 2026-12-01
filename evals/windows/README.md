# What Windows and its browser suggest

Three systems, each typed letter by letter on GitHub's Windows computers, as `evals/SPEC.md` says (the texts in `evals/data/texts.jsonl`,
nothing learnt). The records go to `evals/runs/<system>/<date>-<os>.jsonl`.

| system | what it is | where it runs |
|---|---|---|
| `windows-text-prediction` | `Windows.Data.Text.TextPredictionGenerator`, the API of the touch keyboard's suggestion strip (`predict/`, C#) | windows-2025 and windows-11-arm, English and the eight other languages |
| `windows-hardware-keyboard` | the suggestion strip of "Show text suggestions when typing on the physical keyboard" (`hwkb.ps1`) | windows-11-arm (Windows 11's text input host), English |
| `edge-text-prediction` | the grey text in Microsoft Edge's text areas (`edge.ps1`, read from pictures) | windows-2025, all languages |

Word and Outlook are not on the runners.

## Run it again

The workflow `.github/workflows/evals-windows.yml` (on a push to the branch `evals-windows`, or by hand) runs the jobs listed in `plan.json`
(made by `make-plan.py`; `plan-diag.json` is the short diagnostic plan) and keeps each job's files as an artifact named
`<system>.<os>.<shard>` (a job of kind `reocr` reads the pictures of an earlier run again: `runid` and `pattern` in the plan). Then, with the artifacts unpacked in one folder:

```
python3 evals/windows/merge.py <artifacts> evals/data/texts.jsonl evals/runs --date YYYY-MM-DD
```

On a Windows computer, one step at a time (`KIND`, `LANGS`, `SHARD`, `LIMIT`, `TEXTS` and `CAPS` as in the workflow's `env`):

```
.\evals\windows\run.ps1 -Step predict -Out out     # the API
.\evals\windows\run.ps1 -Step hwkb -Out out        # the strip (a desktop session is needed: it types with SendInput)
.\evals\windows\run.ps1 -Step edge -Out out        # Edge
```

## How each one is read

**Windows' text prediction** (`predict/Program.cs`). For every n the text is cut after n characters; the word being typed (letters, digits and an
apostrophe inside) and the words of the sentence before it (at most 4) are given to `GetCandidatesAsync(partial, 3, Predictions, previous)`, or,
where nothing of a word is typed, `GetNextWordCandidatesAsync(3, previous)`. The typed word itself is left out of `s`. The language feature
(`Language.Basic~~~xx-XX`) is installed first (`langs.ps1`, Add-WindowsCapability) where the image lacks it. The API has no learning.
The Windows images have `msTextPrediction.dll`; Windows Server 2022 answers every call with an empty list (see NOTES.md).

**The hardware keyboard's strip** (`hwkb.ps1`). The registry settings of Settings > Time & language > Typing are set
(`EnableHwkbTextPrediction` 1; autocorrect, spell check, double-tap space, auto-shift, multilingual suggestions and personalisation 0). The strip is drawn
by `TextInputHost.exe` ("Windows Input Experience") as a picture: its window has no UI Automation children. So the text is typed into Notepad,
which is maximised and zoomed out (no wrapping; the zoom is sent again before each text), on the 13th line (twelve Enters first, so that the strip has room above the line). Before each key,
after 700 ms, a picture of the band above the line is taken; after each key the box is read back through UI Automation (a lost key is pressed again;
a text that does not come out exactly is typed again once, then recorded as an error). The pictures stay (artifacts). `predict.exe strips` reads them with
Windows' own OCR in seven passes (other scales, a white margin, the grey made dark) and finds the ink of the slots no pass read and reads those alone; `merge.py` makes the candidates:
the topmost row of words, small labels, symbols and lone letters (other than a, A, I) left out, a strip cut by the picture not read, words close together one candidate (a phrase),
a wider gap (more than 16 px) the next; the typed word, which the strip shows too, is left out. The order is as shown, left to right. How good the reading is: NOTES.md ("Accuracy of the readings"), `review.py`, `check/accuracy.json`.
`-AutoSpace` is the check of the space after a taken candidate (NOTES.md).

**Edge** (`edge.ps1`, `predict.exe boxes`). A local page with a textarea; Edge is started with a fresh profile, no account, no policy, no flags. Each text is typed
with SendInput as a person types (nothing pressed but the letters), and 1 s after each key a picture of the box is taken. What Edge shows is the grey text after the
caret (and a small Tab key cap): it is not in the DOM. `predict.exe boxes` counts the grey pixels right of the typed text (more than 40: something is shown) and, where
there is grey text, reads the words in the picture with Windows' OCR (the picture without the caret and the key cap, grey made dark, three times as large); `merge.py`
cuts the typed part from the word that holds it. The reading is OCR: where it fails the place is a "shown, but unreadable" and is recorded as nothing shown (counted in the header's notes).

The first method was the one in the brief: at each place press Tab (the page prevents its default, so the focus stays), read what was added to the textarea, put the text
back with Ctrl+Z. It is kept (`-Mode probe`, the job `edge-text-prediction-probe`) because it reads the text exactly, but it is not the same as plain typing: after an accepted
and undone suggestion Edge does not show the continuation of the same grey text at the next letter (which is what happens when a person types on: the grey text shrinks by the
typed letter), and Tab brings out predictions that plain typing did not show. `check.py` compares the two on ten sentences; the pictures of the check are in `check/`.

## What was run (the files in `evals/runs/`)

| file | texts | states | versions |
|---|---|---|---|
| `windows-text-prediction/2026-11-30-windows-2025.jsonl` | 280 | 31,241 | `msTextPrediction.dll` 10.0.26100.5074, Windows Server 2025 24H2 build 26100.33828 |
| `windows-text-prediction/2026-11-30-windows-11-arm.jsonl` | 280 | 31,241 | the same dll, Windows 11 Enterprise 25H2 build 26200.9974 (ARM64): the same records |
| `windows-hardware-keyboard/2026-11-30-windows-11-arm.jsonl` | 120 (English) | 11,607 | TextInputHost 2609.28000.0.0 |
| `edge-text-prediction/2026-11-30-windows-2025.jsonl` | 280 | 31,241 | Microsoft Edge 158.0.4370.33, Windows Server 2025 |

A full run of `plan.json` is about 2 hours of waiting on 43 jobs (the Windows language installs and the Edge jobs of the other languages, 45-50 minutes each, are the long ones);
the machine time is about 14 hours (Edge 10, the strip 2.5, the rest 1.5 plus the installs). Pushing to the branch `evals-windows` starts the plan; put `[skip ci]` in a commit message to avoid it.

## Files

- `predict/` the C# program (`run`, `diag`, `ocr`, `strips`), `edge.ps1`, `hwkb.ps1`, `info.ps1` (what a Windows has), `common.ps1`, `langs.ps1`, `run.ps1`, `merge.py`, `make-plan.py`
- `check/` pictures of the checks; `NOTES.md` open questions and what could not be measured
