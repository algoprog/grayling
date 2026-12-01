# Inline predictions (grey text) on GitHub's Macs: not available

Question: can Apple's own inline predictions (the grey completion in a text box: macOS 14 and later, iOS 17 and later) be had on the runners, so
that they could be recorded as a system of their own? Time spent: under an hour of runs, as the brief allows. Result: **no**; nothing grey appears,
and the system has no on-device model for it.

## macOS (macos-26: macOS 26.7.2 build 25G332, arm64, Xcode 26.6)

What was tried (run `probe` of the workflow, artifact `probe-macos-26`, folder `inline/`):

1. A small AppKit program (`mac/inline.swift`) opens a window with an `NSTextView` that asks for inline predictions
   (`inlinePredictionType = .yes`, read back as 2; `isAutomaticTextCompletionEnabled = true`) and the global switch
   `NSAutomaticInlinePredictionEnabled = true` (set in the program's defaults; it had not been set on the machine).
2. Screen Recording, Accessibility and Apple-event permission for `screencapture`, the shell and `osascript` were put in the TCC databases (the images allow it:
   SIP is off); then System Events typed `I would lik`, `e to `, `know how t` with 4 s after each chunk and a picture after each (also 10 s after the last).
   The box held `I would like to know how t`; **no grey text appeared** in any of the pictures (`0-start.png`, `__would_lik_.png`, `e_to__.png`, `know_how_t_.png`, `9-late.png`).
3. The assets: `/System/Library/AssetsV2` holds the asset folders listed in `probe-macos-26/assets.txt`; the language-related ones are `com_apple_MobileAsset_LinguisticData`
   (Siri phrase and unigram files for English locales, a lemmatizer, a polarity model: nothing for typing), `com_apple_MobileAsset_DictionaryServices_dictionary3macOS`
   (the Apple, Oxford and thesaurus dictionaries), `com_apple_MobileAsset_UAF_TKModelMessages` (one asset; not opened further) and the Siri assets. Nothing is named after
   predictive text, inline completion or a language model for typing, and no Apple Intelligence opt-in exists on the image
   (`defaults read com.apple.CloudSubscriptionFeatures.optIn`: domain does not exist). The log (`log.txt`, 150 lines of the 3 minutes of the run) has no line of the text
   input system about predictions.
4. Fetching the assets was not tried: downloading them needs an Apple ID and a device that qualifies for Apple Intelligence, which the brief rules out.

Earlier work in this repository (`docs/notes-macos.md`) saw the same on macOS 15 and 26 runners.

## iOS (iPhone 17 simulator, iOS 26.5, macos-26 runner): yes, in English

The simulator **does** show inline predictions. In a `UITextView` with `inlinePredictionType = .yes` and the switch *Show Predictions Inline* on (`KeyboardInlinePrediction` and
`KeyboardInlineCompletion` written to the simulator's preferences) a picture taken after typing `How wou` shows grey `ld` after the caret and a tip, *Inline Predictions: Press space to input
predictive text* (GitHub run 46411693700, job `inline-ios`, `shots/fail-0-6.png`); `shots/ios-inline-grey.png` here is another state (run 46491990256, job `inline-en`: `abo` and grey `ve`, with the bar
under it). The text view's own `text` then holds the typed text **plus** the grey text, with the caret between them; so the app tells them apart by the caret (`selectedRange`) and writes both
after every change (`grey` in its log).

What it gives: mostly the rest of the word being typed (`accomp` + grey `lishes`), now and then a next word (`has ` + grey `been`, or `has` + grey ` been`); in 2 210 of 11 507 states of
the English texts, much less often than the bar. One suggestion at most.

It is recorded as a system of its own, `evals/runs/ios-inline/2026-12-01.jsonl`: the same typist as for the bar (touches on the keys), the same settings, the reset of the keyboard before
every text, with inline predictions on; `s` is `[typed part of the word + grey text]` (the whole phrase if the grey text has several words), `auto_space` true. English only: 119 of the 120
English texts (the other 160 texts are not in the file; whether the simulator offers grey text in other languages was not tried). The one that failed is `eng_Latn-devtest-48`: after a space
with grey text showing, a quotation mark took the grey word in first, so the box could not hold the text. Five more texts failed in the first runs (a touch that did not reach the key) and were typed again in repair runs.

What this means for the comparison: space takes the grey text in (and in one text a quotation mark did), so a typist who types fixed text has no way of refusing it other than typing a
letter; the records say what was shown, not what a person would have done. The inline predictions are a feature of the system in the simulator, not necessarily what a phone with Apple
Intelligence shows.

Runs: 46504637050, 46507675472, 46527892778, 46531168779 and 46547798915 (artifacts `ios-inline-*`).
