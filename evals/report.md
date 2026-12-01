# Grayling beside other programs that suggest words

What is compared: what a person is shown while typing, and how many keys that would save them. Each system is driven as a person would drive it (its own keyboard, its own suggestion strip or grey text), as it comes, with nothing learnt. The texts, the drivers, the raw suggestions and the scoring are in this folder (evals/SPEC.md says how); each platform's own notes are in evals/android, evals/apple, evals/windows and evals/linux.

280 texts in the set, 279 used (1 left out because a system could not type them, for every system, as SPEC.md says). A system has every text of a set and language or none: those that ran English only have no number for the 8 other languages (n/a). Intervals: 95%, bootstrap over texts (10000 draws, seed 0).

Left out: eng_Latn-devtest-48 (ios-inline: typing failed)

## Summary

Percent of the keys saved (`saved@1`: the first suggestion alone; `saved@3`: the first three, a keyboard's strip) and, of the moments where something is shown, how often the first suggestion is right (`right@1`) and the share of moments where something is shown (`shown`). Letters compared as they are; intervals are in the tables below. n/a: the system has no record for those texts. Approximate: read from pictures by OCR. Grayling has one suggestion and the Tab key (the word, then the next word shown with it): its two `saved` columns are one number. **As each program works:** phone keyboards and some others put in a space by themselves after a suggestion (`auto_space` in each header), which saves the key for it. Grayling has two rows of each kind: *Tab without a space* (the released Grayling: Tab puts in the word and no space) and *space after Tab* (the app adds a space after a word that Tab takes, by the rules in `walk_tab` of `score.py`; the engine's suggestions are the same records, scored again).

| system | messages EN saved@1 | saved@3 | right@1 | shown | sentences EN saved@1 | saved@3 | right@1 | shown | 8 other languages saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |  |  |  |  |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 35.9 | 35.9 | 29.5 | 80.6 | 37.9 | 37.9 | 26.7 | 80.9 | 28.9 | 28.9 | 24.5 | 61.8 |
| grayling, Tab without a space, Surer (0.5) | 22.8 | 22.8 | 62.7 | 25.7 | 24.8 | 24.8 | 57.8 | 25.3 | 15.5 | 15.5 | 67.4 | 12.9 |
| grayling, Tab without a space, always | 36.7 | 36.7 | 25.3 | 96.7 | 38.9 | 38.9 | 23.2 | 96.8 | 30.3 | 30.3 | 17.3 | 92.9 |
| grayling, space after Tab, as it comes (0.2) | 43.4 | 43.4 | 29.5 | 80.6 | 45.3 | 45.3 | 26.7 | 80.9 | 35.0 | 35.0 | 24.5 | 61.8 |
| grayling, space after Tab, Surer (0.5) | 30.1 | 30.1 | 62.7 | 25.7 | 31.7 | 31.7 | 57.8 | 25.3 | 19.9 | 19.9 | 67.4 | 12.9 |
| grayling, space after Tab, always | 44.3 | 44.3 | 25.3 | 96.7 | 46.3 | 46.3 | 23.2 | 96.8 | 36.5 | 36.5 | 17.3 | 92.9 |
| grayling-small, Tab without a space, as it comes (0.2) | 26.7 | 26.7 | 31.0 | 59.8 | 24.2 | 24.2 | 27.5 | 58.3 | 15.4 | 15.4 | 25.9 | 41.5 |
| grayling-small, Tab without a space, Surer (0.5) | 13.7 | 13.7 | 75.5 | 14.7 | 10.6 | 10.6 | 71.2 | 12.6 | 5.4 | 5.4 | 75.0 | 6.3 |
| grayling-small, Tab without a space, always | 29.0 | 29.0 | 21.3 | 97.2 | 26.9 | 26.9 | 18.3 | 97.6 | 18.6 | 18.6 | 13.0 | 96.6 |
| grayling-small, space after Tab, as it comes (0.2) | 34.2 | 34.2 | 31.0 | 59.8 | 31.0 | 31.0 | 27.5 | 58.3 | 20.2 | 20.2 | 25.9 | 41.5 |
| grayling-small, space after Tab, Surer (0.5) | 19.3 | 19.3 | 75.5 | 14.7 | 15.1 | 15.1 | 71.2 | 12.6 | 7.7 | 7.7 | 75.0 | 6.3 |
| grayling-small, space after Tab, always | 36.9 | 36.9 | 21.3 | 97.2 | 34.3 | 34.3 | 18.3 | 97.6 | 24.1 | 24.1 | 13.0 | 96.6 |
| **Android** |  |  |  |  |  |  |  |  |  |  |  |  |
| aosp | 14.8 | 25.8 | 14.3 | 76.2 | 16.9 | 29.5 | 15.2 | 77.9 | n/a | n/a | n/a | n/a |
| futo (approximate) | 32.2 | 44.1 | 21.7 | 100.0 | 30.7 | 42.3 | 18.7 | 100.0 | n/a | n/a | n/a | n/a |
| gboard | 35.0 | 43.6 | 24.1 | 95.9 | 28.3 | 37.9 | 18.7 | 96.8 | 26.9 | 36.6 | 15.9 | 96.8 |
| heliboard | 16.8 | 29.9 | 12.7 | 95.2 | 17.8 | 32.3 | 12.7 | 94.8 | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |  |  |  |  |  |  |  |  |
| ios-inline | 14.1 | 14.1 | 86.7 | 9.9 | 16.4 | 16.4 | 82.5 | 9.5 | n/a | n/a | n/a | n/a |
| ios-quicktype | 34.1 | 46.5 | 23.8 | 93.0 | 34.8 | 47.4 | 22.1 | 91.7 | 30.6 | 39.1 | 20.9 | 69.2 |
| macos-candidates | 35.0 | 46.1 | 24.5 | 98.3 | 34.2 | 46.6 | 21.4 | 97.3 | 3.6 | 7.7 | 3.7 | 58.6 |
| macos-completions | 25.0 | 33.9 | 21.8 | 94.5 | 25.0 | 34.8 | 19.4 | 92.5 | 3.4 | 7.6 | 3.8 | 76.6 |
| **Windows** |  |  |  |  |  |  |  |  |  |  |  |  |
| edge-text-prediction | 10.5 | 10.5 | 15.2 | 10.4 | 9.7 | 9.7 | 17.9 | 8.6 | 0.1 | 0.1 | 2.5 | 0.6 |
| windows-hardware-keyboard (approximate) | 31.9 | 43.8 | 22.5 | 90.7 | 25.3 | 38.6 | 17.7 | 90.7 | n/a | n/a | n/a | n/a |
| windows-text-prediction | 26.1 | 26.2 | 18.9 | 88.7 | 19.5 | 19.6 | 14.9 | 84.9 | 15.0 | 15.1 | 11.8 | 79.1 |
| **Linux** |  |  |  |  |  |  |  |  |  |  |  |  |
| ibus-typing-booster | 4.5 | 8.4 | 7.5 | 79.6 | 5.0 | 9.9 | 6.5 | 81.4 | 3.4 | 7.4 | 5.2 | 82.7 |
| presage | 11.3 | 24.9 | 8.2 | 73.4 | 10.1 | 19.4 | 6.4 | 66.8 | 1.8 | 4.2 | 5.7 | 17.2 |
| **Bounds** |  |  |  |  |  |  |  |  |  |  |  |  |
| bound: every word completed after its first letter | 43.1 |  |  |  | 49.1 |  |  |  | 52.8 |  |  |  |
| bound: every word completed after its first letter, the space free | 54.7 |  |  |  | 60.5 |  |  |  | 63.3 |  |  |  |
| bound: every word predicted before it is typed | 60.7 |  |  |  | 65.3 |  |  |  | 67.6 |  |  |  |
| bound: every word predicted before it is typed, the space free | 75.8 |  |  |  | 79.5 |  |  |  | 80.5 |  |  |  |

Texts: messages EN 60 (4861 characters); sentences EN 59 (6646 characters); 8 other languages 160 (19634 characters).

## Summary: the space typed by the person, for every program

The same numbers as if no program put in a space by itself: each accepted suggestion is one key and every space is typed by the person (Grayling's next word still brings the space it begins with, as one Tab puts it in). Because the free space is worth several points to the programs that have it, both tables are reported (SPEC.md, Scoring). Grayling's rows are the same as above (its Tab adds no space); `right@1` and `shown` change a little because the person's path through the text changes. The bounds are those with no free space. Grayling's *space after Tab* rows are not repeated here: with every space typed they equal the *Tab without a space* rows.

| system | messages EN saved@1 | saved@3 | right@1 | shown | sentences EN saved@1 | saved@3 | right@1 | shown | 8 other languages saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |  |  |  |  |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 35.9 | 35.9 | 29.5 | 80.6 | 37.9 | 37.9 | 26.7 | 80.9 | 28.9 | 28.9 | 24.5 | 61.8 |
| grayling, Tab without a space, Surer (0.5) | 22.8 | 22.8 | 62.7 | 25.7 | 24.8 | 24.8 | 57.8 | 25.3 | 15.5 | 15.5 | 67.4 | 12.9 |
| grayling, Tab without a space, always | 36.7 | 36.7 | 25.3 | 96.7 | 38.9 | 38.9 | 23.2 | 96.8 | 30.3 | 30.3 | 17.3 | 92.9 |
| grayling-small, Tab without a space, as it comes (0.2) | 26.7 | 26.7 | 31.0 | 59.8 | 24.2 | 24.2 | 27.5 | 58.3 | 15.4 | 15.4 | 25.9 | 41.5 |
| grayling-small, Tab without a space, Surer (0.5) | 13.7 | 13.7 | 75.5 | 14.7 | 10.6 | 10.6 | 71.2 | 12.6 | 5.4 | 5.4 | 75.0 | 6.3 |
| grayling-small, Tab without a space, always | 29.0 | 29.0 | 21.3 | 97.2 | 26.9 | 26.9 | 18.3 | 97.6 | 18.6 | 18.6 | 13.0 | 96.6 |
| **Android** |  |  |  |  |  |  |  |  |  |  |  |  |
| aosp | 9.8 | 17.6 | 13.3 | 77.5 | 11.2 | 20.7 | 14.0 | 79.3 | n/a | n/a | n/a | n/a |
| futo (approximate) | 23.3 | 32.2 | 19.2 | 100.0 | 22.1 | 31.1 | 16.6 | 100.0 | n/a | n/a | n/a | n/a |
| gboard | 24.8 | 31.7 | 20.9 | 95.4 | 19.9 | 27.5 | 16.8 | 96.0 | 20.0 | 27.7 | 14.7 | 95.5 |
| heliboard | 11.3 | 20.9 | 11.8 | 95.5 | 11.9 | 22.9 | 11.8 | 95.1 | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |  |  |  |  |  |  |  |  |
| ios-inline | 10.4 | 10.4 | 86.7 | 9.5 | 13.0 | 13.0 | 82.5 | 9.1 | n/a | n/a | n/a | n/a |
| ios-quicktype | 24.9 | 34.6 | 21.1 | 92.2 | 26.3 | 36.4 | 19.9 | 90.4 | 24.0 | 30.7 | 19.1 | 69.0 |
| macos-candidates | 25.1 | 34.1 | 21.7 | 96.6 | 25.2 | 35.1 | 19.2 | 95.1 | 2.6 | 5.7 | 3.7 | 58.6 |
| macos-completions | 25.0 | 33.9 | 21.8 | 94.5 | 25.0 | 34.8 | 19.4 | 92.5 | 3.4 | 7.6 | 3.8 | 76.6 |
| **Windows** |  |  |  |  |  |  |  |  |  |  |  |  |
| edge-text-prediction | 10.5 | 10.5 | 15.2 | 10.4 | 9.7 | 9.7 | 17.9 | 8.6 | 0.1 | 0.1 | 2.5 | 0.6 |
| windows-hardware-keyboard (approximate) | 23.6 | 33.8 | 20.1 | 91.3 | 18.4 | 29.3 | 16.1 | 91.3 | n/a | n/a | n/a | n/a |
| windows-text-prediction | 18.5 | 18.5 | 17.3 | 87.7 | 13.5 | 13.6 | 14.0 | 84.0 | 10.7 | 10.8 | 11.4 | 78.1 |
| **Linux** |  |  |  |  |  |  |  |  |  |  |  |  |
| ibus-typing-booster | 3.0 | 5.7 | 7.3 | 79.9 | 3.4 | 7.0 | 6.4 | 81.5 | 2.3 | 4.9 | 5.1 | 82.8 |
| presage | 7.8 | 17.4 | 8.0 | 72.2 | 7.1 | 13.6 | 6.2 | 66.2 | 1.2 | 2.8 | 5.6 | 17.4 |
| **Bounds** |  |  |  |  |  |  |  |  |  |  |  |  |
| bound: every word completed after its first letter | 43.1 |  |  |  | 49.1 |  |  |  | 52.8 |  |  |  |
| bound: every word predicted before it is typed | 60.7 |  |  |  | 65.3 |  |  |  | 67.6 |  |  |  |

### Grayling (as it comes) minus each program, the space typed by the person

Percentage points of keys saved, paired bootstrap over the texts both have; above 0: Grayling saves more. Each cell: `saved@1` then `saved@3`.

| against | messages EN | sentences EN | 8 other languages |
|---|---:|---:|---:|
| **Grayling** |  |  |  |
| grayling, Tab without a space, Surer (0.5) | +13.1 [+11.8, +14.4]; +13.1 [+11.8, +14.4] | +13.1 [+11.8, +14.4]; +13.1 [+11.8, +14.4] | +13.4 [+12.6, +14.3]; +13.4 [+12.6, +14.3] |
| grayling, Tab without a space, always | -0.8 [-1.4, -0.4]; -0.8 [-1.4, -0.4] | -1.0 [-1.4, -0.6]; -1.0 [-1.4, -0.6] | -1.4 [-1.7, -1.2]; -1.4 [-1.7, -1.2] |
| grayling-small, Tab without a space, as it comes (0.2) | +9.2 [+7.4, +11.0]; +9.2 [+7.4, +11.0] | +13.7 [+12.0, +15.4]; +13.7 [+12.0, +15.4] | +13.5 [+12.4, +14.6]; +13.5 [+12.4, +14.6] |
| grayling-small, Tab without a space, Surer (0.5) | +22.2 [+20.5, +23.9]; +22.2 [+20.5, +23.9] | +27.3 [+25.6, +29.0]; +27.3 [+25.6, +29.0] | +23.5 [+22.2, +24.8]; +23.5 [+22.2, +24.8] |
| grayling-small, Tab without a space, always | +6.8 [+5.1, +8.5]; +6.8 [+5.1, +8.5] | +11.0 [+9.4, +12.6]; +11.0 [+9.4, +12.6] | +10.3 [+9.2, +11.5]; +10.3 [+9.2, +11.5] |
| **Android** |  |  |  |
| aosp | +26.1 [+24.0, +28.0]; +18.2 [+16.1, +20.3] | +26.7 [+24.7, +28.7]; +17.2 [+15.0, +19.3] | n/a; n/a |
| futo (approximate) | +12.5 [+10.8, +14.2]; +3.7 [+1.8, +5.6] | +15.8 [+14.1, +17.5]; +6.8 [+5.0, +8.6] | n/a; n/a |
| gboard | +11.0 [+9.0, +12.9]; +4.2 [+1.9, +6.3] | +18.0 [+16.1, +19.8]; +10.4 [+8.5, +12.3] | +8.9 [+7.6, +10.3]; +1.2 [-0.2, +2.6] |
| heliboard | +24.6 [+22.6, +26.5]; +15.0 [+12.7, +17.0] | +26.0 [+23.9, +28.0]; +15.0 [+12.8, +17.1] | n/a; n/a |
| **iPhone and macOS** |  |  |  |
| ios-inline | +25.4 [+23.9, +26.9]; +25.4 [+23.9, +26.9] | +24.9 [+23.1, +26.9]; +24.9 [+23.1, +26.9] | n/a; n/a |
| ios-quicktype | +11.0 [+9.0, +12.9]; +1.3 [-0.8, +3.3] | +11.6 [+9.6, +13.5]; +1.5 [-0.5, +3.5] | +4.9 [+3.4, +6.5]; -1.8 [-3.5, -0.0] |
| macos-candidates | +10.8 [+8.5, +12.9]; +1.8 [-0.3, +3.8] | +12.7 [+10.6, +14.8]; +2.8 [+0.6, +4.9] | +26.3 [+24.8, +27.9]; +23.2 [+21.6, +24.7] |
| macos-completions | +10.9 [+8.6, +13.0]; +2.0 [-0.2, +4.0] | +12.9 [+10.8, +14.9]; +3.1 [+1.0, +5.2] | +25.5 [+23.9, +27.2]; +21.3 [+19.7, +22.9] |
| **Windows** |  |  |  |
| edge-text-prediction | +25.4 [+23.1, +27.5]; +25.4 [+23.1, +27.5] | +28.2 [+26.1, +30.4]; +28.2 [+26.1, +30.4] | +28.8 [+27.2, +30.4]; +28.8 [+27.2, +30.4] |
| windows-hardware-keyboard (approximate) | +12.3 [+10.0, +14.4]; +2.0 [-0.5, +4.4] | +19.5 [+17.5, +21.6]; +8.7 [+6.4, +11.0] | n/a; n/a |
| windows-text-prediction | +17.4 [+15.4, +19.3]; +17.4 [+15.3, +19.3] | +24.4 [+22.3, +26.4]; +24.3 [+22.3, +26.3] | +18.2 [+16.7, +19.6]; +18.1 [+16.7, +19.6] |
| **Linux** |  |  |  |
| ibus-typing-booster | +32.9 [+31.0, +34.7]; +30.2 [+28.3, +32.0] | +34.5 [+32.3, +36.6]; +30.9 [+28.5, +33.2] | +26.6 [+25.1, +28.2]; +24.0 [+22.4, +25.5] |
| presage | +28.1 [+25.9, +30.3]; +18.4 [+15.9, +20.8] | +30.8 [+28.8, +32.9]; +24.3 [+22.2, +26.3] | +27.7 [+26.1, +29.3]; +26.1 [+24.4, +27.7] |

## Keys saved and how often the first suggestion is right

`saved@1`: keys saved with the first suggestion alone; `saved@3`: with the first three. `right@1`: of the moments where something is shown, the share whose first suggestion is right; `shown`: the share of moments where something is shown. Letters are compared as they are.

### messages, English (60 texts, 4861 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 35.9% [33.8, 37.8] | 35.9% [33.8, 37.8] | 29.5% [28.0, 31.1] | 80.6% [77.9, 83.2] |
| grayling, Tab without a space, Surer (0.5) | 22.8% [20.9, 24.7] | 22.8% [20.9, 24.7] | 62.7% [59.0, 66.4] | 25.7% [23.8, 27.5] |
| grayling, Tab without a space, always | 36.7% [34.6, 38.7] | 36.7% [34.6, 38.7] | 25.3% [24.0, 26.6] | 96.7% [95.2, 98.1] |
| grayling, space after Tab, as it comes (0.2) | 43.4% [41.4, 45.3] | 43.4% [41.4, 45.3] | 29.5% [28.0, 31.1] | 80.6% [77.9, 83.2] |
| grayling, space after Tab, Surer (0.5) | 30.1% [27.9, 32.2] | 30.1% [27.9, 32.2] | 62.7% [59.0, 66.4] | 25.7% [23.8, 27.5] |
| grayling, space after Tab, always | 44.3% [42.2, 46.2] | 44.3% [42.2, 46.2] | 25.3% [24.0, 26.6] | 96.7% [95.2, 98.1] |
| grayling-small, Tab without a space, as it comes (0.2) | 26.7% [24.8, 28.6] | 26.7% [24.8, 28.6] | 31.0% [29.3, 32.8] | 59.8% [56.9, 62.5] |
| grayling-small, Tab without a space, Surer (0.5) | 13.7% [11.9, 15.6] | 13.7% [11.9, 15.6] | 75.5% [71.7, 79.4] | 14.7% [13.4, 16.0] |
| grayling-small, Tab without a space, always | 29.0% [27.1, 31.0] | 29.0% [27.1, 31.0] | 21.3% [20.3, 22.4] | 97.2% [96.6, 97.8] |
| grayling-small, space after Tab, as it comes (0.2) | 34.2% [32.2, 36.3] | 34.2% [32.2, 36.3] | 31.0% [29.3, 32.8] | 59.8% [56.9, 62.5] |
| grayling-small, space after Tab, Surer (0.5) | 19.3% [17.1, 21.5] | 19.3% [17.1, 21.5] | 75.5% [71.7, 79.4] | 14.7% [13.4, 16.0] |
| grayling-small, space after Tab, always | 36.9% [34.9, 39.0] | 36.9% [34.9, 39.0] | 21.3% [20.3, 22.4] | 97.2% [96.6, 97.8] |
| **Android** |  |  |  |  |
| aosp | 14.8% [13.2, 16.4] | 25.8% [24.0, 27.6] | 14.3% [13.4, 15.3] | 76.2% [75.4, 77.0] |
| futo (approximate) | 32.2% [30.0, 34.6] | 44.1% [42.1, 46.3] | 21.7% [20.5, 23.0] | 100.0% [100.0, 100.0] |
| gboard | 35.0% [33.0, 37.0] | 43.6% [41.5, 45.6] | 24.1% [22.5, 25.8] | 95.9% [95.3, 96.5] |
| heliboard | 16.8% [15.3, 18.4] | 29.9% [28.2, 31.7] | 12.7% [12.0, 13.4] | 95.2% [94.5, 95.9] |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | 14.1% [12.5, 15.8] | 14.1% [12.5, 15.8] | 86.7% [79.8, 93.1] | 9.9% [9.0, 10.8] |
| ios-quicktype | 34.1% [32.2, 35.9] | 46.5% [44.4, 48.4] | 23.8% [22.7, 25.0] | 93.0% [91.6, 94.2] |
| macos-candidates | 35.0% [33.0, 37.1] | 46.1% [44.2, 48.0] | 24.5% [23.2, 26.0] | 98.3% [97.7, 98.8] |
| macos-completions | 25.0% [23.3, 26.7] | 33.9% [32.2, 35.6] | 21.8% [20.8, 22.9] | 94.5% [93.2, 95.7] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 10.5% [8.2, 12.9] | 10.5% [8.2, 12.9] | 15.2% [11.6, 19.9] | 10.4% [8.3, 12.7] |
| windows-hardware-keyboard (approximate) | 31.9% [29.8, 34.1] | 43.8% [41.4, 46.3] | 22.5% [20.8, 24.3] | 90.7% [89.7, 91.6] |
| windows-text-prediction | 26.1% [24.2, 28.0] | 26.2% [24.2, 28.1] | 18.9% [17.6, 20.2] | 88.7% [87.1, 90.2] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 4.5% [3.6, 5.5] | 8.4% [7.2, 9.5] | 7.5% [6.9, 8.0] | 79.6% [79.0, 80.2] |
| presage | 11.3% [10.0, 12.7] | 24.9% [22.8, 26.9] | 8.2% [7.4, 9.0] | 73.4% [71.6, 75.3] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 43.1% [41.3, 44.9] |  |  |  |
| bound: every word completed after its first letter, the space free | 54.7% [52.9, 56.7] |  |  |  |
| bound: every word predicted before it is typed | 60.7% [59.3, 62.1] |  |  |  |
| bound: every word predicted before it is typed, the space free | 75.8% [74.6, 77.0] |  |  |  |

### sentences, English (59 texts, 6646 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 37.9% [35.9, 39.9] | 37.9% [35.9, 39.9] | 26.7% [25.3, 28.2] | 80.9% [78.5, 83.2] |
| grayling, Tab without a space, Surer (0.5) | 24.8% [22.8, 26.9] | 24.8% [22.8, 26.9] | 57.8% [53.8, 62.0] | 25.3% [23.3, 27.3] |
| grayling, Tab without a space, always | 38.9% [36.8, 41.0] | 38.9% [36.8, 41.0] | 23.2% [22.0, 24.5] | 96.8% [95.4, 97.9] |
| grayling, space after Tab, as it comes (0.2) | 45.3% [43.2, 47.3] | 45.3% [43.2, 47.3] | 26.7% [25.3, 28.2] | 80.9% [78.5, 83.2] |
| grayling, space after Tab, Surer (0.5) | 31.7% [29.4, 34.0] | 31.7% [29.4, 34.0] | 57.8% [53.8, 62.0] | 25.3% [23.3, 27.3] |
| grayling, space after Tab, always | 46.3% [44.2, 48.4] | 46.3% [44.2, 48.4] | 23.2% [22.0, 24.5] | 96.8% [95.4, 97.9] |
| grayling-small, Tab without a space, as it comes (0.2) | 24.2% [22.1, 26.4] | 24.2% [22.1, 26.4] | 27.5% [26.3, 28.7] | 58.3% [55.8, 60.6] |
| grayling-small, Tab without a space, Surer (0.5) | 10.6% [9.1, 12.2] | 10.6% [9.1, 12.2] | 71.2% [66.6, 75.9] | 12.6% [11.5, 13.8] |
| grayling-small, Tab without a space, always | 26.9% [24.8, 29.1] | 26.9% [24.8, 29.1] | 18.3% [17.3, 19.2] | 97.6% [97.1, 98.1] |
| grayling-small, space after Tab, as it comes (0.2) | 31.0% [28.5, 33.5] | 31.0% [28.5, 33.5] | 27.5% [26.3, 28.7] | 58.3% [55.8, 60.6] |
| grayling-small, space after Tab, Surer (0.5) | 15.1% [13.1, 17.0] | 15.1% [13.1, 17.0] | 71.2% [66.6, 75.9] | 12.6% [11.5, 13.8] |
| grayling-small, space after Tab, always | 34.3% [32.0, 36.7] | 34.3% [32.0, 36.7] | 18.3% [17.3, 19.2] | 97.6% [97.1, 98.1] |
| **Android** |  |  |  |  |
| aosp | 16.9% [15.5, 18.3] | 29.5% [28.1, 31.0] | 15.2% [14.3, 16.2] | 77.9% [76.9, 78.8] |
| futo (approximate) | 30.7% [28.9, 32.6] | 42.3% [40.4, 44.2] | 18.7% [17.6, 19.8] | 100.0% [100.0, 100.0] |
| gboard | 28.3% [26.5, 30.1] | 37.9% [36.0, 39.8] | 18.7% [17.7, 19.6] | 96.8% [96.0, 97.5] |
| heliboard | 17.8% [16.3, 19.3] | 32.3% [30.7, 33.9] | 12.7% [12.0, 13.5] | 94.8% [93.7, 95.7] |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | 16.4% [14.5, 18.4] | 16.4% [14.5, 18.4] | 82.5% [75.5, 89.6] | 9.5% [8.5, 10.6] |
| ios-quicktype | 34.8% [32.9, 36.6] | 47.4% [45.4, 49.3] | 22.1% [20.9, 23.4] | 91.7% [90.1, 93.2] |
| macos-candidates | 34.2% [32.2, 36.2] | 46.6% [44.5, 48.5] | 21.4% [20.1, 22.6] | 97.3% [96.6, 97.9] |
| macos-completions | 25.0% [23.4, 26.7] | 34.8% [33.0, 36.5] | 19.4% [18.5, 20.4] | 92.5% [91.4, 93.5] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 9.7% [7.3, 12.1] | 9.7% [7.3, 12.1] | 17.9% [13.8, 22.8] | 8.6% [6.7, 10.5] |
| windows-hardware-keyboard (approximate) | 25.3% [23.4, 27.3] | 38.6% [36.2, 41.0] | 17.7% [16.7, 18.8] | 90.7% [89.5, 91.8] |
| windows-text-prediction | 19.5% [17.7, 21.2] | 19.6% [17.9, 21.3] | 14.9% [14.0, 15.9] | 84.9% [83.4, 86.4] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 5.0% [4.2, 5.9] | 9.9% [8.8, 11.1] | 6.5% [6.0, 7.1] | 81.4% [80.6, 82.1] |
| presage | 10.1% [8.7, 11.5] | 19.4% [17.9, 20.9] | 6.4% [5.6, 7.2] | 66.8% [65.3, 68.2] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 49.1% [47.6, 50.4] |  |  |  |
| bound: every word completed after its first letter, the space free | 60.5% [59.3, 61.7] |  |  |  |
| bound: every word predicted before it is typed | 65.3% [64.3, 66.3] |  |  |  |
| bound: every word predicted before it is typed, the space free | 79.5% [78.7, 80.2] |  |  |  |

### sentences, the 8 other languages together (160 texts, 19634 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 28.9% [27.3, 30.5] | 28.9% [27.3, 30.5] | 24.5% [23.7, 25.4] | 61.8% [59.6, 64.0] |
| grayling, Tab without a space, Surer (0.5) | 15.5% [14.1, 16.9] | 15.5% [14.1, 16.9] | 67.4% [65.0, 69.7] | 12.9% [12.1, 13.8] |
| grayling, Tab without a space, always | 30.3% [28.7, 31.9] | 30.3% [28.7, 31.9] | 17.3% [16.5, 18.1] | 92.9% [91.9, 93.9] |
| grayling, space after Tab, as it comes (0.2) | 35.0% [33.2, 36.8] | 35.0% [33.2, 36.8] | 24.5% [23.7, 25.4] | 61.8% [59.6, 64.0] |
| grayling, space after Tab, Surer (0.5) | 19.9% [18.2, 21.6] | 19.9% [18.2, 21.6] | 67.4% [65.0, 69.7] | 12.9% [12.1, 13.8] |
| grayling, space after Tab, always | 36.5% [34.8, 38.3] | 36.5% [34.8, 38.3] | 17.3% [16.5, 18.1] | 92.9% [91.9, 93.9] |
| grayling-small, Tab without a space, as it comes (0.2) | 15.4% [14.2, 16.5] | 15.4% [14.2, 16.5] | 25.9% [25.0, 26.8] | 41.5% [39.6, 43.4] |
| grayling-small, Tab without a space, Surer (0.5) | 5.4% [4.7, 6.1] | 5.4% [4.7, 6.1] | 75.0% [71.5, 78.4] | 6.3% [5.8, 6.9] |
| grayling-small, Tab without a space, always | 18.6% [17.4, 19.7] | 18.6% [17.4, 19.7] | 13.0% [12.4, 13.6] | 96.6% [96.1, 97.1] |
| grayling-small, space after Tab, as it comes (0.2) | 20.2% [18.8, 21.6] | 20.2% [18.8, 21.6] | 25.9% [25.0, 26.8] | 41.5% [39.6, 43.4] |
| grayling-small, space after Tab, Surer (0.5) | 7.7% [6.8, 8.6] | 7.7% [6.8, 8.6] | 75.0% [71.5, 78.4] | 6.3% [5.8, 6.9] |
| grayling-small, space after Tab, always | 24.1% [22.7, 25.4] | 24.1% [22.7, 25.4] | 13.0% [12.4, 13.6] | 96.6% [96.1, 97.1] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 26.9% [25.6, 28.1] | 36.6% [35.2, 37.9] | 15.9% [15.1, 16.6] | 96.8% [96.4, 97.2] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 30.6% [28.5, 32.6] | 39.1% [36.6, 41.5] | 20.9% [20.1, 21.7] | 69.2% [63.7, 74.6] |
| macos-candidates | 3.6% [3.0, 4.3] | 7.7% [6.6, 8.8] | 3.7% [3.4, 4.1] | 58.6% [52.9, 64.0] |
| macos-completions | 3.4% [2.9, 3.9] | 7.6% [6.9, 8.3] | 3.8% [3.5, 4.1] | 76.6% [75.8, 77.3] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.1% [0.0, 0.2] | 0.1% [0.0, 0.2] | 2.5% [0.0, 5.9] | 0.6% [0.4, 0.8] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 15.0% [14.0, 16.1] | 15.1% [14.1, 16.2] | 11.8% [11.1, 12.5] | 79.1% [77.9, 80.4] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 3.4% [3.0, 3.8] | 7.4% [6.7, 8.1] | 5.2% [4.8, 5.7] | 82.7% [82.1, 83.2] |
| presage | 1.8% [1.2, 2.3] | 4.2% [3.0, 5.4] | 5.7% [5.0, 6.5] | 17.2% [12.6, 21.9] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 52.8% [51.8, 53.7] |  |  |  |
| bound: every word completed after its first letter, the space free | 63.3% [62.4, 64.2] |  |  |  |
| bound: every word predicted before it is typed | 67.6% [67.0, 68.3] |  |  |  |
| bound: every word predicted before it is typed, the space free | 80.5% [80.0, 81.0] |  |  |  |

### Without regard to capitals

A person may be happy with either: the same, capitals not compared.

**messages, English**

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 35.9% [33.8, 37.9] | 35.9% [33.8, 37.9] | 29.6% [28.1, 31.1] | 80.6% [77.9, 83.2] |
| grayling, Tab without a space, Surer (0.5) | 22.8% [20.9, 24.7] | 22.8% [20.9, 24.7] | 62.7% [59.0, 66.4] | 25.7% [23.8, 27.5] |
| grayling, Tab without a space, always | 36.7% [34.6, 38.8] | 36.7% [34.6, 38.8] | 25.3% [24.0, 26.7] | 96.7% [95.2, 98.1] |
| grayling, space after Tab, as it comes (0.2) | 43.4% [41.5, 45.3] | 43.4% [41.5, 45.3] | 29.6% [28.1, 31.1] | 80.6% [77.9, 83.2] |
| grayling, space after Tab, Surer (0.5) | 30.1% [27.9, 32.2] | 30.1% [27.9, 32.2] | 62.7% [59.0, 66.4] | 25.7% [23.8, 27.5] |
| grayling, space after Tab, always | 44.3% [42.3, 46.2] | 44.3% [42.3, 46.2] | 25.3% [24.0, 26.7] | 96.7% [95.2, 98.1] |
| grayling-small, Tab without a space, as it comes (0.2) | 26.7% [24.8, 28.6] | 26.7% [24.8, 28.6] | 31.0% [29.3, 32.8] | 59.8% [56.9, 62.5] |
| grayling-small, Tab without a space, Surer (0.5) | 13.7% [11.9, 15.6] | 13.7% [11.9, 15.6] | 75.5% [71.7, 79.4] | 14.7% [13.4, 16.0] |
| grayling-small, Tab without a space, always | 29.0% [27.1, 31.0] | 29.0% [27.1, 31.0] | 21.3% [20.3, 22.4] | 97.2% [96.6, 97.8] |
| grayling-small, space after Tab, as it comes (0.2) | 34.2% [32.2, 36.3] | 34.2% [32.2, 36.3] | 31.0% [29.3, 32.8] | 59.8% [56.9, 62.5] |
| grayling-small, space after Tab, Surer (0.5) | 19.3% [17.1, 21.5] | 19.3% [17.1, 21.5] | 75.5% [71.7, 79.4] | 14.7% [13.4, 16.0] |
| grayling-small, space after Tab, always | 36.9% [34.9, 39.0] | 36.9% [34.9, 39.0] | 21.3% [20.3, 22.4] | 97.2% [96.6, 97.8] |
| **Android** |  |  |  |  |
| aosp | 14.9% [13.3, 16.6] | 26.0% [24.2, 27.8] | 14.5% [13.5, 15.4] | 76.2% [75.4, 77.0] |
| futo (approximate) | 32.4% [30.2, 34.7] | 44.4% [42.4, 46.5] | 21.9% [20.6, 23.2] | 100.0% [100.0, 100.0] |
| gboard | 35.1% [33.1, 37.0] | 43.7% [41.7, 45.7] | 24.2% [22.6, 25.8] | 95.9% [95.3, 96.5] |
| heliboard | 17.0% [15.5, 18.5] | 30.2% [28.5, 31.9] | 12.8% [12.1, 13.5] | 95.2% [94.5, 95.9] |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | 14.1% [12.5, 15.8] | 14.1% [12.5, 15.8] | 86.7% [79.8, 93.1] | 9.9% [9.0, 10.8] |
| ios-quicktype | 35.8% [33.8, 37.7] | 48.8% [46.7, 50.9] | 26.2% [24.9, 27.6] | 92.8% [91.4, 94.1] |
| macos-candidates | 35.0% [33.0, 37.1] | 46.1% [44.2, 48.0] | 24.6% [23.2, 26.0] | 98.3% [97.7, 98.8] |
| macos-completions | 25.0% [23.3, 26.7] | 33.9% [32.2, 35.6] | 21.8% [20.8, 22.9] | 94.5% [93.2, 95.7] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 10.5% [8.2, 12.9] | 10.5% [8.2, 12.9] | 15.2% [11.6, 19.9] | 10.4% [8.3, 12.7] |
| windows-hardware-keyboard (approximate) | 32.0% [29.9, 34.2] | 44.0% [41.7, 46.5] | 22.6% [20.9, 24.3] | 90.7% [89.7, 91.6] |
| windows-text-prediction | 28.9% [26.9, 30.8] | 29.1% [27.1, 31.0] | 22.0% [20.7, 23.2] | 88.3% [86.6, 89.8] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 4.7% [3.7, 5.7] | 8.6% [7.5, 9.7] | 8.1% [7.5, 8.6] | 79.6% [78.9, 80.2] |
| presage | 11.3% [10.0, 12.7] | 25.0% [22.9, 27.0] | 8.2% [7.4, 9.1] | 73.4% [71.6, 75.3] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 43.1% [41.3, 44.9] |  |  |  |
| bound: every word completed after its first letter, the space free | 54.7% [52.9, 56.7] |  |  |  |
| bound: every word predicted before it is typed | 60.7% [59.3, 62.1] |  |  |  |
| bound: every word predicted before it is typed, the space free | 75.8% [74.6, 77.0] |  |  |  |

**sentences, English**

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 37.9% [35.9, 39.9] | 37.9% [35.9, 39.9] | 26.7% [25.3, 28.2] | 80.9% [78.5, 83.2] |
| grayling, Tab without a space, Surer (0.5) | 24.8% [22.8, 26.9] | 24.8% [22.8, 26.9] | 57.8% [53.8, 62.0] | 25.3% [23.3, 27.3] |
| grayling, Tab without a space, always | 38.9% [36.8, 41.0] | 38.9% [36.8, 41.0] | 23.2% [22.0, 24.5] | 96.8% [95.4, 97.9] |
| grayling, space after Tab, as it comes (0.2) | 45.3% [43.2, 47.3] | 45.3% [43.2, 47.3] | 26.7% [25.3, 28.2] | 80.9% [78.5, 83.2] |
| grayling, space after Tab, Surer (0.5) | 31.7% [29.4, 34.0] | 31.7% [29.4, 34.0] | 57.8% [53.8, 62.0] | 25.3% [23.3, 27.3] |
| grayling, space after Tab, always | 46.3% [44.2, 48.4] | 46.3% [44.2, 48.4] | 23.2% [22.0, 24.5] | 96.8% [95.4, 97.9] |
| grayling-small, Tab without a space, as it comes (0.2) | 24.2% [22.1, 26.4] | 24.2% [22.1, 26.4] | 27.5% [26.3, 28.7] | 58.3% [55.8, 60.6] |
| grayling-small, Tab without a space, Surer (0.5) | 10.6% [9.1, 12.2] | 10.6% [9.1, 12.2] | 71.2% [66.6, 75.9] | 12.6% [11.5, 13.8] |
| grayling-small, Tab without a space, always | 27.0% [24.9, 29.1] | 27.0% [24.9, 29.1] | 18.3% [17.3, 19.2] | 97.6% [97.1, 98.1] |
| grayling-small, space after Tab, as it comes (0.2) | 31.0% [28.5, 33.5] | 31.0% [28.5, 33.5] | 27.5% [26.3, 28.7] | 58.3% [55.8, 60.6] |
| grayling-small, space after Tab, Surer (0.5) | 15.1% [13.1, 17.0] | 15.1% [13.1, 17.0] | 71.2% [66.6, 75.9] | 12.6% [11.5, 13.8] |
| grayling-small, space after Tab, always | 34.4% [32.0, 36.7] | 34.4% [32.0, 36.7] | 18.3% [17.3, 19.2] | 97.6% [97.1, 98.1] |
| **Android** |  |  |  |  |
| aosp | 16.9% [15.5, 18.3] | 29.5% [28.1, 31.0] | 15.2% [14.3, 16.2] | 77.9% [76.9, 78.8] |
| futo (approximate) | 30.9% [29.0, 32.7] | 42.6% [40.7, 44.4] | 18.8% [17.8, 19.9] | 100.0% [100.0, 100.0] |
| gboard | 28.3% [26.5, 30.1] | 38.0% [36.1, 39.9] | 18.7% [17.7, 19.6] | 96.8% [96.0, 97.5] |
| heliboard | 17.8% [16.3, 19.3] | 32.4% [30.8, 34.0] | 12.7% [12.0, 13.5] | 94.8% [93.7, 95.7] |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | 16.4% [14.5, 18.4] | 16.4% [14.5, 18.4] | 82.5% [75.5, 89.6] | 9.5% [8.5, 10.6] |
| ios-quicktype | 36.0% [34.1, 38.0] | 49.3% [47.2, 51.2] | 23.5% [22.2, 24.8] | 91.6% [89.9, 93.0] |
| macos-candidates | 34.2% [32.2, 36.2] | 46.7% [44.6, 48.7] | 21.4% [20.1, 22.6] | 97.3% [96.6, 97.9] |
| macos-completions | 25.0% [23.4, 26.7] | 34.8% [33.0, 36.6] | 19.4% [18.5, 20.4] | 92.5% [91.4, 93.5] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 9.7% [7.3, 12.1] | 9.7% [7.3, 12.1] | 17.9% [13.8, 22.8] | 8.6% [6.7, 10.5] |
| windows-hardware-keyboard (approximate) | 25.3% [23.4, 27.3] | 38.6% [36.2, 41.0] | 17.8% [16.7, 18.8] | 90.7% [89.5, 91.8] |
| windows-text-prediction | 20.7% [19.0, 22.4] | 20.8% [19.2, 22.5] | 16.4% [15.6, 17.3] | 84.7% [83.1, 86.2] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 5.3% [4.5, 6.2] | 10.2% [9.1, 11.4] | 7.2% [6.7, 7.7] | 81.3% [80.6, 82.0] |
| presage | 10.3% [8.9, 11.7] | 19.7% [18.2, 21.2] | 6.4% [5.6, 7.2] | 66.7% [65.2, 68.1] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 49.1% [47.6, 50.4] |  |  |  |
| bound: every word completed after its first letter, the space free | 60.5% [59.3, 61.7] |  |  |  |
| bound: every word predicted before it is typed | 65.3% [64.3, 66.3] |  |  |  |
| bound: every word predicted before it is typed, the space free | 79.5% [78.7, 80.2] |  |  |  |

**sentences, the 8 other languages together**

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 28.9% [27.3, 30.5] | 28.9% [27.3, 30.5] | 24.5% [23.7, 25.4] | 61.8% [59.6, 64.0] |
| grayling, Tab without a space, Surer (0.5) | 15.5% [14.1, 16.9] | 15.5% [14.1, 16.9] | 67.4% [65.0, 69.7] | 12.9% [12.1, 13.8] |
| grayling, Tab without a space, always | 30.3% [28.7, 31.9] | 30.3% [28.7, 31.9] | 17.3% [16.5, 18.1] | 92.9% [91.9, 93.9] |
| grayling, space after Tab, as it comes (0.2) | 35.0% [33.2, 36.8] | 35.0% [33.2, 36.8] | 24.5% [23.7, 25.4] | 61.8% [59.6, 64.0] |
| grayling, space after Tab, Surer (0.5) | 19.9% [18.2, 21.6] | 19.9% [18.2, 21.6] | 67.4% [65.0, 69.7] | 12.9% [12.1, 13.8] |
| grayling, space after Tab, always | 36.5% [34.8, 38.3] | 36.5% [34.8, 38.3] | 17.3% [16.5, 18.1] | 92.9% [91.9, 93.9] |
| grayling-small, Tab without a space, as it comes (0.2) | 15.4% [14.2, 16.5] | 15.4% [14.2, 16.5] | 25.9% [25.0, 26.8] | 41.5% [39.6, 43.4] |
| grayling-small, Tab without a space, Surer (0.5) | 5.4% [4.7, 6.1] | 5.4% [4.7, 6.1] | 75.0% [71.5, 78.4] | 6.3% [5.8, 6.9] |
| grayling-small, Tab without a space, always | 18.6% [17.4, 19.7] | 18.6% [17.4, 19.7] | 13.0% [12.4, 13.6] | 96.6% [96.1, 97.1] |
| grayling-small, space after Tab, as it comes (0.2) | 20.2% [18.8, 21.6] | 20.2% [18.8, 21.6] | 25.9% [25.0, 26.8] | 41.5% [39.6, 43.4] |
| grayling-small, space after Tab, Surer (0.5) | 7.7% [6.8, 8.6] | 7.7% [6.8, 8.6] | 75.0% [71.5, 78.4] | 6.3% [5.8, 6.9] |
| grayling-small, space after Tab, always | 24.1% [22.7, 25.4] | 24.1% [22.7, 25.4] | 13.0% [12.4, 13.6] | 96.6% [96.1, 97.1] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 27.0% [25.7, 28.2] | 36.6% [35.3, 37.9] | 15.9% [15.2, 16.6] | 96.8% [96.4, 97.2] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 30.8% [28.7, 32.8] | 39.5% [37.0, 41.9] | 21.1% [20.3, 21.9] | 69.1% [63.7, 74.5] |
| macos-candidates | 3.7% [3.0, 4.3] | 7.7% [6.7, 8.8] | 3.8% [3.4, 4.2] | 58.5% [52.9, 64.0] |
| macos-completions | 3.4% [2.9, 3.9] | 7.6% [6.9, 8.4] | 3.8% [3.5, 4.2] | 76.6% [75.8, 77.3] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.1% [0.0, 0.2] | 0.1% [0.0, 0.2] | 2.5% [0.0, 5.9] | 0.6% [0.4, 0.8] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 15.8% [14.7, 16.8] | 15.9% [14.8, 16.9] | 12.6% [12.0, 13.4] | 79.0% [77.7, 80.2] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 3.6% [3.1, 4.0] | 7.6% [6.9, 8.3] | 5.7% [5.2, 6.2] | 82.6% [82.1, 83.1] |
| presage | 1.8% [1.2, 2.3] | 4.2% [3.0, 5.5] | 5.7% [5.0, 6.5] | 17.2% [12.6, 21.9] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 52.8% [51.8, 53.7] |  |  |  |
| bound: every word completed after its first letter, the space free | 63.3% [62.4, 64.2] |  |  |  |
| bound: every word predicted before it is typed | 67.6% [67.0, 68.3] |  |  |  |
| bound: every word predicted before it is typed, the space free | 80.5% [80.0, 81.0] |  |  |  |

### By language (sentences)

20 texts each: wide intervals.

**sentences, Spanish** (20 texts, 2605 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 33.1% [30.3, 35.9] | 33.1% [30.3, 35.9] | 25.4% [23.6, 27.4] | 76.7% [73.7, 79.7] |
| grayling, Tab without a space, Surer (0.5) | 19.6% [16.7, 22.8] | 19.6% [16.7, 22.8] | 66.2% [61.4, 71.5] | 19.1% [17.1, 21.1] |
| grayling, Tab without a space, always | 34.7% [32.0, 37.5] | 34.7% [32.0, 37.5] | 21.4% [20.0, 23.0] | 96.4% [94.8, 97.8] |
| grayling, space after Tab, as it comes (0.2) | 40.1% [36.9, 43.2] | 40.1% [36.9, 43.2] | 25.4% [23.6, 27.4] | 76.7% [73.7, 79.7] |
| grayling, space after Tab, Surer (0.5) | 25.1% [21.9, 28.6] | 25.1% [21.9, 28.6] | 66.2% [61.4, 71.5] | 19.1% [17.1, 21.1] |
| grayling, space after Tab, always | 41.6% [38.6, 44.8] | 41.6% [38.6, 44.8] | 21.4% [20.0, 23.0] | 96.4% [94.8, 97.8] |
| grayling-small, Tab without a space, as it comes (0.2) | 19.5% [17.0, 21.9] | 19.5% [17.0, 21.9] | 26.9% [24.8, 29.1] | 52.5% [49.9, 55.1] |
| grayling-small, Tab without a space, Surer (0.5) | 8.3% [6.5, 10.2] | 8.3% [6.5, 10.2] | 79.2% [75.1, 83.5] | 10.0% [9.1, 11.1] |
| grayling-small, Tab without a space, always | 23.0% [20.6, 25.5] | 23.0% [20.6, 25.5] | 16.6% [15.4, 17.8] | 97.9% [97.3, 98.4] |
| grayling-small, space after Tab, as it comes (0.2) | 25.3% [22.6, 27.9] | 25.3% [22.6, 27.9] | 26.9% [24.8, 29.1] | 52.5% [49.9, 55.1] |
| grayling-small, space after Tab, Surer (0.5) | 11.6% [9.5, 13.9] | 11.6% [9.5, 13.9] | 79.2% [75.1, 83.5] | 10.0% [9.1, 11.1] |
| grayling-small, space after Tab, always | 29.3% [26.6, 32.1] | 29.3% [26.6, 32.1] | 16.6% [15.4, 17.8] | 97.9% [97.3, 98.4] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 29.3% [26.9, 31.7] | 38.9% [36.9, 40.9] | 19.6% [18.4, 20.9] | 97.6% [96.7, 98.4] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 35.5% [33.0, 37.8] | 47.4% [45.4, 49.4] | 23.6% [22.2, 25.1] | 88.5% [85.2, 91.7] |
| macos-candidates | 4.4% [2.8, 6.4] | 9.5% [7.6, 11.6] | 3.5% [2.7, 4.4] | 78.3% [77.0, 79.4] |
| macos-completions | 3.1% [1.9, 4.6] | 6.8% [5.3, 8.6] | 3.4% [2.6, 4.3] | 76.1% [73.9, 77.9] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 1.4% [0.7, 2.3] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 18.8% [16.6, 21.3] | 18.9% [16.6, 21.4] | 15.4% [14.0, 16.8] | 86.0% [83.3, 88.8] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 4.8% [3.8, 5.8] | 10.8% [9.1, 12.7] | 7.7% [6.7, 8.9] | 80.2% [78.9, 81.4] |
| presage | 8.0% [6.7, 9.4] | 19.3% [17.8, 21.0] | 6.2% [5.3, 7.2] | 72.9% [71.0, 74.7] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 48.4% [46.4, 50.4] |  |  |  |
| bound: every word completed after its first letter, the space free | 58.7% [56.7, 60.6] |  |  |  |
| bound: every word predicted before it is typed | 64.6% [63.2, 66.0] |  |  |  |
| bound: every word predicted before it is typed, the space free | 79.3% [78.3, 80.2] |  |  |  |

**sentences, German** (20 texts, 2431 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 30.8% [25.8, 35.0] | 30.8% [25.8, 35.0] | 23.8% [21.7, 25.8] | 62.1% [56.0, 67.7] |
| grayling, Tab without a space, Surer (0.5) | 17.2% [13.7, 20.5] | 17.2% [13.7, 20.5] | 63.0% [56.0, 70.5] | 14.1% [11.8, 16.5] |
| grayling, Tab without a space, always | 31.6% [26.8, 35.6] | 31.6% [26.8, 35.6] | 16.8% [14.4, 19.1] | 91.1% [87.1, 94.7] |
| grayling, space after Tab, as it comes (0.2) | 36.9% [31.5, 41.4] | 36.9% [31.5, 41.4] | 23.8% [21.7, 25.8] | 62.1% [56.0, 67.7] |
| grayling, space after Tab, Surer (0.5) | 22.0% [17.9, 26.0] | 22.0% [17.9, 26.0] | 63.0% [56.0, 70.5] | 14.1% [11.8, 16.5] |
| grayling, space after Tab, always | 37.6% [32.3, 42.0] | 37.6% [32.3, 42.0] | 16.8% [14.4, 19.1] | 91.1% [87.1, 94.7] |
| grayling-small, Tab without a space, as it comes (0.2) | 14.5% [11.6, 17.4] | 14.5% [11.6, 17.4] | 23.4% [21.1, 25.9] | 38.8% [33.3, 44.6] |
| grayling-small, Tab without a space, Surer (0.5) | 4.3% [2.7, 6.1] | 4.3% [2.7, 6.1] | 62.5% [52.0, 74.4] | 5.8% [4.1, 7.7] |
| grayling-small, Tab without a space, always | 17.1% [14.1, 20.0] | 17.1% [14.1, 20.0] | 11.0% [9.2, 12.9] | 95.6% [94.8, 96.5] |
| grayling-small, space after Tab, as it comes (0.2) | 19.2% [15.7, 22.8] | 19.2% [15.7, 22.8] | 23.4% [21.1, 25.9] | 38.8% [33.3, 44.6] |
| grayling-small, space after Tab, Surer (0.5) | 6.3% [4.2, 8.6] | 6.3% [4.2, 8.6] | 62.5% [52.0, 74.4] | 5.8% [4.1, 7.7] |
| grayling-small, space after Tab, always | 22.4% [18.8, 26.0] | 22.4% [18.8, 26.0] | 11.0% [9.2, 12.9] | 95.6% [94.8, 96.5] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 27.9% [24.3, 31.3] | 36.2% [32.1, 39.9] | 15.0% [13.1, 17.0] | 97.5% [96.4, 98.4] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 26.8% [23.4, 30.0] | 33.9% [30.0, 37.5] | 17.0% [15.7, 18.4] | 81.0% [76.2, 85.5] |
| macos-candidates | 3.8% [2.4, 5.6] | 9.5% [6.9, 12.5] | 2.7% [2.0, 3.5] | 78.5% [76.3, 80.5] |
| macos-completions | 2.8% [1.7, 4.2] | 7.3% [5.1, 9.9] | 2.8% [2.1, 3.6] | 75.3% [72.2, 78.1] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.2% [0.0, 0.8] | 0.2% [0.0, 0.8] | 7.7% [0.0, 30.0] | 0.5% [0.2, 0.9] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 13.3% [11.6, 15.1] | 13.4% [11.7, 15.1] | 10.6% [9.3, 12.0] | 78.7% [74.8, 82.7] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 3.5% [2.4, 4.8] | 7.3% [5.7, 9.3] | 3.4% [2.6, 4.3] | 83.7% [82.5, 84.8] |
| presage | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 55.1% [52.7, 57.6] |  |  |  |
| bound: every word completed after its first letter, the space free | 66.4% [64.3, 68.5] |  |  |  |
| bound: every word predicted before it is typed | 69.8% [68.1, 71.5] |  |  |  |
| bound: every word predicted before it is typed, the space free | 82.4% [81.2, 83.4] |  |  |  |

**sentences, French** (20 texts, 2677 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 37.3% [33.3, 41.2] | 37.3% [33.3, 41.2] | 25.5% [23.3, 27.8] | 74.4% [71.6, 77.7] |
| grayling, Tab without a space, Surer (0.5) | 23.8% [20.2, 27.4] | 23.8% [20.2, 27.4] | 67.9% [62.7, 73.3] | 17.7% [15.7, 20.0] |
| grayling, Tab without a space, always | 38.7% [34.5, 42.7] | 38.7% [34.5, 42.7] | 20.9% [19.1, 22.8] | 96.3% [94.2, 98.1] |
| grayling, space after Tab, as it comes (0.2) | 44.3% [40.2, 48.4] | 44.3% [40.2, 48.4] | 25.5% [23.3, 27.8] | 74.4% [71.6, 77.7] |
| grayling, space after Tab, Surer (0.5) | 30.0% [26.1, 34.0] | 30.0% [26.1, 34.0] | 67.9% [62.7, 73.3] | 17.7% [15.7, 20.0] |
| grayling, space after Tab, always | 45.9% [41.7, 50.0] | 45.9% [41.7, 50.0] | 20.9% [19.1, 22.8] | 96.3% [94.2, 98.1] |
| grayling-small, Tab without a space, as it comes (0.2) | 23.0% [20.5, 25.3] | 23.0% [20.5, 25.3] | 25.7% [23.5, 28.3] | 54.6% [52.1, 57.0] |
| grayling-small, Tab without a space, Surer (0.5) | 9.7% [7.7, 11.6] | 9.7% [7.7, 11.6] | 73.7% [63.1, 82.9] | 9.0% [7.4, 10.8] |
| grayling-small, Tab without a space, always | 25.7% [23.3, 28.0] | 25.7% [23.3, 28.0] | 16.0% [14.8, 17.3] | 98.6% [97.9, 99.3] |
| grayling-small, space after Tab, as it comes (0.2) | 29.5% [27.0, 31.9] | 29.5% [27.0, 31.9] | 25.7% [23.5, 28.3] | 54.6% [52.1, 57.0] |
| grayling-small, space after Tab, Surer (0.5) | 13.2% [10.6, 15.7] | 13.2% [10.6, 15.7] | 73.7% [63.1, 82.9] | 9.0% [7.4, 10.8] |
| grayling-small, space after Tab, always | 32.6% [30.1, 35.0] | 32.6% [30.1, 35.0] | 16.0% [14.8, 17.3] | 98.6% [97.9, 99.3] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 33.2% [30.7, 36.0] | 43.2% [40.1, 46.4] | 19.5% [18.1, 20.9] | 97.1% [96.2, 98.0] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 37.1% [33.6, 40.7] | 49.0% [45.0, 53.2] | 24.2% [22.5, 26.0] | 78.1% [74.7, 81.8] |
| macos-candidates | 7.8% [5.8, 9.8] | 13.0% [10.1, 16.1] | 5.2% [4.3, 6.3] | 78.7% [77.4, 79.9] |
| macos-completions | 5.6% [4.1, 7.1] | 9.7% [7.5, 12.1] | 5.2% [4.3, 6.3] | 76.3% [74.4, 78.0] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.4% [0.0, 1.0] | 0.4% [0.0, 1.0] | 10.5% [0.0, 28.6] | 0.7% [0.2, 1.3] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 17.3% [15.4, 19.4] | 17.3% [15.4, 19.4] | 14.3% [12.7, 15.9] | 77.0% [74.2, 79.7] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 4.0% [2.9, 5.2] | 7.3% [5.5, 9.0] | 4.2% [3.4, 5.1] | 81.4% [80.2, 82.6] |
| presage | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 49.8% [47.4, 52.1] |  |  |  |
| bound: every word completed after its first letter, the space free | 60.7% [58.2, 63.0] |  |  |  |
| bound: every word predicted before it is typed | 65.8% [64.1, 67.4] |  |  |  |
| bound: every word predicted before it is typed, the space free | 80.1% [78.8, 81.3] |  |  |  |

**sentences, Portuguese** (20 texts, 2414 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 33.4% [29.5, 37.0] | 33.4% [29.5, 37.0] | 27.1% [25.1, 29.4] | 69.2% [64.8, 73.5] |
| grayling, Tab without a space, Surer (0.5) | 19.2% [15.4, 23.1] | 19.2% [15.4, 23.1] | 72.8% [66.9, 78.7] | 15.1% [12.6, 17.7] |
| grayling, Tab without a space, always | 34.9% [30.9, 38.6] | 34.9% [30.9, 38.6] | 21.4% [19.5, 23.1] | 93.0% [90.1, 96.0] |
| grayling, space after Tab, as it comes (0.2) | 40.5% [36.3, 44.4] | 40.5% [36.3, 44.4] | 27.1% [25.1, 29.4] | 69.2% [64.8, 73.5] |
| grayling, space after Tab, Surer (0.5) | 24.9% [20.5, 29.2] | 24.9% [20.5, 29.2] | 72.8% [66.9, 78.7] | 15.1% [12.6, 17.7] |
| grayling, space after Tab, always | 42.1% [38.0, 46.0] | 42.1% [38.0, 46.0] | 21.4% [19.5, 23.1] | 93.0% [90.1, 96.0] |
| grayling-small, Tab without a space, as it comes (0.2) | 17.1% [14.8, 19.4] | 17.1% [14.8, 19.4] | 27.3% [25.4, 29.3] | 46.3% [42.3, 50.2] |
| grayling-small, Tab without a space, Surer (0.5) | 6.0% [4.5, 7.7] | 6.0% [4.5, 7.7] | 76.1% [69.0, 83.8] | 7.2% [6.0, 8.3] |
| grayling-small, Tab without a space, always | 19.9% [17.8, 22.0] | 19.9% [17.8, 22.0] | 15.0% [13.7, 16.2] | 98.0% [97.2, 98.8] |
| grayling-small, space after Tab, as it comes (0.2) | 22.9% [20.1, 25.8] | 22.9% [20.1, 25.8] | 27.3% [25.4, 29.3] | 46.3% [42.3, 50.2] |
| grayling-small, space after Tab, Surer (0.5) | 8.9% [6.8, 11.0] | 8.9% [6.8, 11.0] | 76.1% [69.0, 83.8] | 7.2% [6.0, 8.3] |
| grayling-small, space after Tab, always | 26.2% [23.7, 28.6] | 26.2% [23.7, 28.6] | 15.0% [13.7, 16.2] | 98.0% [97.2, 98.8] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 24.9% [22.3, 27.4] | 34.1% [31.2, 36.9] | 16.3% [14.8, 17.6] | 96.0% [94.5, 97.4] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 38.1% [35.2, 40.8] | 45.9% [42.9, 48.7] | 23.4% [21.6, 25.1] | 90.6% [88.2, 92.7] |
| macos-candidates | 4.1% [2.8, 5.4] | 10.9% [9.1, 12.9] | 4.3% [3.5, 5.1] | 78.3% [76.8, 79.6] |
| macos-completions | 2.8% [1.9, 3.7] | 8.1% [6.6, 9.8] | 4.2% [3.4, 5.1] | 76.7% [75.0, 78.2] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 1.1% [0.5, 1.7] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 17.6% [14.2, 21.1] | 17.6% [14.2, 21.1] | 13.9% [12.1, 15.8] | 81.6% [77.8, 85.5] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 2.7% [1.8, 3.9] | 5.0% [3.6, 6.5] | 4.1% [3.4, 4.8] | 81.3% [79.6, 82.8] |
| presage | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 49.9% [47.6, 52.2] |  |  |  |
| bound: every word completed after its first letter, the space free | 60.8% [58.6, 63.0] |  |  |  |
| bound: every word predicted before it is typed | 65.2% [63.4, 67.0] |  |  |  |
| bound: every word predicted before it is typed, the space free | 78.7% [77.2, 80.3] |  |  |  |

**sentences, Italian** (20 texts, 2478 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 28.4% [25.1, 31.2] | 28.4% [25.1, 31.2] | 22.4% [20.4, 24.3] | 65.2% [61.8, 68.7] |
| grayling, Tab without a space, Surer (0.5) | 15.7% [13.2, 18.2] | 15.7% [13.2, 18.2] | 66.4% [60.8, 71.7] | 12.0% [10.8, 13.2] |
| grayling, Tab without a space, always | 29.6% [26.2, 32.6] | 29.6% [26.2, 32.6] | 16.9% [15.3, 18.4] | 92.0% [88.8, 94.9] |
| grayling, space after Tab, as it comes (0.2) | 34.3% [30.6, 37.5] | 34.3% [30.6, 37.5] | 22.4% [20.4, 24.3] | 65.2% [61.8, 68.7] |
| grayling, space after Tab, Surer (0.5) | 19.6% [16.6, 22.5] | 19.6% [16.6, 22.5] | 66.4% [60.8, 71.7] | 12.0% [10.8, 13.2] |
| grayling, space after Tab, always | 35.7% [32.0, 38.9] | 35.7% [32.0, 38.9] | 16.9% [15.3, 18.4] | 92.0% [88.8, 94.9] |
| grayling-small, Tab without a space, as it comes (0.2) | 15.6% [13.2, 18.1] | 15.6% [13.2, 18.1] | 25.1% [22.8, 27.6] | 43.7% [39.2, 48.1] |
| grayling-small, Tab without a space, Surer (0.5) | 5.8% [4.0, 7.7] | 5.8% [4.0, 7.7] | 68.0% [59.1, 78.5] | 6.4% [5.0, 8.0] |
| grayling-small, Tab without a space, always | 18.6% [16.1, 21.3] | 18.6% [16.1, 21.3] | 13.1% [11.6, 14.5] | 97.5% [96.7, 98.3] |
| grayling-small, space after Tab, as it comes (0.2) | 20.3% [17.6, 23.2] | 20.3% [17.6, 23.2] | 25.1% [22.8, 27.6] | 43.7% [39.2, 48.1] |
| grayling-small, space after Tab, Surer (0.5) | 8.2% [5.8, 10.5] | 8.2% [5.8, 10.5] | 68.0% [59.1, 78.5] | 6.4% [5.0, 8.0] |
| grayling-small, space after Tab, always | 23.9% [21.0, 26.8] | 23.9% [21.0, 26.8] | 13.1% [11.6, 14.5] | 97.5% [96.7, 98.3] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 26.2% [23.7, 28.7] | 35.7% [32.5, 38.8] | 15.3% [14.0, 16.7] | 95.9% [94.6, 97.1] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 35.7% [30.0, 40.1] | 45.1% [38.4, 49.9] | 21.0% [19.0, 22.7] | 80.5% [66.0, 89.8] |
| macos-candidates | 5.0% [3.3, 6.8] | 11.3% [8.7, 14.1] | 3.7% [2.7, 4.7] | 77.8% [76.5, 78.9] |
| macos-completions | 3.6% [2.3, 5.0] | 8.6% [6.5, 11.1] | 3.7% [2.7, 4.7] | 74.4% [72.6, 76.1] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.6% [0.2, 1.0] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 18.4% [15.8, 21.0] | 18.6% [16.0, 21.3] | 12.4% [11.0, 13.7] | 81.6% [78.0, 85.1] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 5.1% [3.8, 6.3] | 9.6% [7.7, 11.6] | 7.2% [6.1, 8.4] | 81.3% [79.7, 82.8] |
| presage | 5.5% [4.0, 7.3] | 13.0% [10.3, 15.9] | 5.2% [4.1, 6.2] | 66.9% [64.9, 68.7] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 50.6% [48.8, 52.3] |  |  |  |
| bound: every word completed after its first letter, the space free | 60.4% [58.6, 62.2] |  |  |  |
| bound: every word predicted before it is typed | 65.6% [64.2, 67.0] |  |  |  |
| bound: every word predicted before it is typed, the space free | 78.2% [76.8, 79.4] |  |  |  |

**sentences, Greek** (20 texts, 2516 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 27.6% [24.9, 30.1] | 27.6% [24.9, 30.1] | 29.4% [26.8, 32.2] | 51.4% [47.7, 55.5] |
| grayling, Tab without a space, Surer (0.5) | 12.1% [9.4, 15.0] | 12.1% [9.4, 15.0] | 75.2% [68.3, 81.0] | 10.9% [9.4, 12.5] |
| grayling, Tab without a space, always | 29.0% [26.0, 31.7] | 29.0% [26.0, 31.7] | 17.2% [15.9, 18.4] | 90.9% [88.4, 93.3] |
| grayling, space after Tab, as it comes (0.2) | 33.9% [31.0, 36.5] | 33.9% [31.0, 36.5] | 29.4% [26.8, 32.2] | 51.4% [47.7, 55.5] |
| grayling, space after Tab, Surer (0.5) | 16.1% [12.8, 19.5] | 16.1% [12.8, 19.5] | 75.2% [68.3, 81.0] | 10.9% [9.4, 12.5] |
| grayling, space after Tab, always | 35.3% [32.1, 38.2] | 35.3% [32.1, 38.2] | 17.2% [15.9, 18.4] | 90.9% [88.4, 93.3] |
| grayling-small, Tab without a space, as it comes (0.2) | 14.0% [11.7, 16.5] | 14.0% [11.7, 16.5] | 30.3% [27.7, 33.1] | 36.6% [33.4, 40.1] |
| grayling-small, Tab without a space, Surer (0.5) | 3.1% [2.3, 3.8] | 3.1% [2.3, 3.8] | 79.2% [71.6, 86.5] | 6.1% [5.3, 6.9] |
| grayling-small, Tab without a space, always | 17.4% [14.7, 20.2] | 17.4% [14.7, 20.2] | 13.6% [12.1, 15.1] | 92.3% [90.1, 94.5] |
| grayling-small, space after Tab, as it comes (0.2) | 19.0% [16.2, 22.1] | 19.0% [16.2, 22.1] | 30.3% [27.7, 33.1] | 36.6% [33.4, 40.1] |
| grayling-small, space after Tab, Surer (0.5) | 5.1% [4.0, 6.2] | 5.1% [4.0, 6.2] | 79.2% [71.6, 86.5] | 6.1% [5.3, 6.9] |
| grayling-small, space after Tab, always | 23.2% [19.9, 26.6] | 23.2% [19.9, 26.6] | 13.6% [12.1, 15.1] | 92.3% [90.1, 94.5] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 30.6% [27.4, 33.8] | 41.9% [38.9, 44.9] | 17.4% [15.8, 19.0] | 96.3% [94.9, 97.3] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 35.3% [31.4, 38.9] | 45.5% [41.9, 49.1] | 21.5% [19.5, 23.8] | 68.1% [65.6, 70.6] |
| macos-candidates | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| macos-completions | 3.5% [2.2, 5.1] | 8.2% [6.5, 9.8] | 4.8% [3.9, 5.6] | 77.8% [76.0, 79.4] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 15.9% [13.1, 18.6] | 15.9% [13.1, 18.6] | 12.8% [10.9, 14.6] | 72.5% [70.1, 75.1] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 2.9% [1.8, 4.3] | 9.1% [7.4, 10.8] | 7.5% [6.3, 8.6] | 83.9% [82.9, 84.7] |
| presage | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 54.4% [52.9, 55.7] |  |  |  |
| bound: every word completed after its first letter, the space free | 65.5% [64.2, 66.6] |  |  |  |
| bound: every word predicted before it is typed | 69.1% [68.0, 70.0] |  |  |  |
| bound: every word predicted before it is typed, the space free | 82.0% [81.0, 82.9] |  |  |  |

**sentences, Polish** (20 texts, 2399 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 21.3% [18.2, 24.4] | 21.3% [18.2, 24.4] | 21.2% [19.3, 23.3] | 49.5% [46.4, 52.9] |
| grayling, Tab without a space, Surer (0.5) | 7.8% [5.5, 10.1] | 7.8% [5.5, 10.1] | 62.1% [54.1, 71.0] | 7.9% [6.8, 9.1] |
| grayling, Tab without a space, always | 22.8% [19.4, 26.0] | 22.8% [19.4, 26.0] | 12.6% [11.3, 13.8] | 91.1% [88.3, 94.0] |
| grayling, space after Tab, as it comes (0.2) | 25.9% [22.3, 29.4] | 25.9% [22.3, 29.4] | 21.2% [19.3, 23.3] | 49.5% [46.4, 52.9] |
| grayling, space after Tab, Surer (0.5) | 10.1% [7.5, 12.9] | 10.1% [7.5, 12.9] | 62.1% [54.1, 71.0] | 7.9% [6.8, 9.1] |
| grayling, space after Tab, always | 27.5% [23.6, 31.2] | 27.5% [23.6, 31.2] | 12.6% [11.3, 13.8] | 91.1% [88.3, 94.0] |
| grayling-small, Tab without a space, as it comes (0.2) | 8.3% [6.0, 10.5] | 8.3% [6.0, 10.5] | 23.3% [20.3, 26.4] | 27.8% [25.3, 30.5] |
| grayling-small, Tab without a space, Surer (0.5) | 2.3% [1.5, 3.1] | 2.3% [1.5, 3.1] | 85.7% [76.5, 93.8] | 2.7% [2.1, 3.4] |
| grayling-small, Tab without a space, always | 12.8% [10.5, 15.1] | 12.8% [10.5, 15.1] | 8.8% [7.8, 9.9] | 96.9% [96.3, 97.4] |
| grayling-small, space after Tab, as it comes (0.2) | 10.9% [8.1, 13.7] | 10.9% [8.1, 13.7] | 23.3% [20.3, 26.4] | 27.8% [25.3, 30.5] |
| grayling-small, space after Tab, Surer (0.5) | 3.2% [2.0, 4.4] | 3.2% [2.0, 4.4] | 85.7% [76.5, 93.8] | 2.7% [2.1, 3.4] |
| grayling-small, space after Tab, always | 16.7% [13.9, 19.4] | 16.7% [13.9, 19.4] | 8.8% [7.8, 9.9] | 96.9% [96.3, 97.4] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 19.4% [16.2, 22.6] | 29.1% [25.5, 32.7] | 10.7% [9.6, 11.9] | 97.0% [96.4, 97.6] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 31.2% [27.8, 34.7] | 39.1% [35.4, 43.0] | 16.1% [14.6, 17.7] | 86.3% [84.0, 88.7] |
| macos-candidates | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| macos-completions | 2.9% [1.8, 4.1] | 6.7% [4.9, 8.5] | 3.3% [2.5, 4.1] | 79.3% [78.0, 80.8] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.3% [0.0, 0.8] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 8.5% [6.3, 10.7] | 8.5% [6.4, 10.8] | 6.8% [5.9, 7.8] | 76.7% [74.0, 79.4] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 1.9% [0.9, 3.1] | 4.6% [3.0, 6.3] | 2.8% [2.2, 3.4] | 85.3% [84.4, 86.1] |
| presage | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 58.4% [55.9, 60.8] |  |  |  |
| bound: every word completed after its first letter, the space free | 67.6% [65.3, 69.9] |  |  |  |
| bound: every word predicted before it is typed | 70.9% [69.1, 72.8] |  |  |  |
| bound: every word predicted before it is typed, the space free | 81.4% [79.6, 83.1] |  |  |  |

**sentences, Turkish** (20 texts, 2114 characters)

| system | saved@1 | saved@3 | right@1 | shown |
|---|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 16.6% [13.4, 19.6] | 16.6% [13.4, 19.6] | 20.4% [18.5, 22.5] | 48.3% [45.3, 51.2] |
| grayling, Tab without a space, Surer (0.5) | 6.1% [4.0, 8.5] | 6.1% [4.0, 8.5] | 61.7% [53.0, 70.7] | 7.1% [5.8, 8.5] |
| grayling, Tab without a space, always | 18.7% [15.5, 21.8] | 18.7% [15.5, 21.8] | 11.9% [10.8, 13.1] | 92.7% [90.7, 94.6] |
| grayling, space after Tab, as it comes (0.2) | 20.9% [17.1, 24.6] | 20.9% [17.1, 24.6] | 20.4% [18.5, 22.5] | 48.3% [45.3, 51.2] |
| grayling, space after Tab, Surer (0.5) | 8.0% [5.5, 10.9] | 8.0% [5.5, 10.9] | 61.7% [53.0, 70.7] | 7.1% [5.8, 8.5] |
| grayling, space after Tab, always | 23.6% [19.8, 27.0] | 23.6% [19.8, 27.0] | 11.9% [10.8, 13.1] | 92.7% [90.7, 94.6] |
| grayling-small, Tab without a space, as it comes (0.2) | 9.0% [6.5, 11.6] | 9.0% [6.5, 11.6] | 23.7% [20.8, 27.1] | 31.8% [29.1, 34.4] |
| grayling-small, Tab without a space, Surer (0.5) | 2.4% [1.3, 3.6] | 2.4% [1.3, 3.6] | 84.2% [73.3, 94.1] | 2.8% [2.1, 3.4] |
| grayling-small, Tab without a space, always | 11.8% [9.2, 14.6] | 11.8% [9.2, 14.6] | 9.7% [8.6, 10.9] | 96.5% [95.7, 97.2] |
| grayling-small, space after Tab, as it comes (0.2) | 12.2% [9.1, 15.4] | 12.2% [9.1, 15.4] | 23.7% [20.8, 27.1] | 31.8% [29.1, 34.4] |
| grayling-small, space after Tab, Surer (0.5) | 3.5% [2.0, 5.1] | 3.5% [2.0, 5.1] | 84.2% [73.3, 94.1] | 2.8% [2.1, 3.4] |
| grayling-small, space after Tab, always | 16.0% [12.8, 19.2] | 16.0% [12.8, 19.2] | 9.7% [8.6, 10.9] | 96.5% [95.7, 97.2] |
| **Android** |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a |
| gboard | 21.7% [18.9, 24.4] | 31.8% [28.9, 34.7] | 13.2% [11.6, 14.9] | 97.1% [95.7, 98.2] |
| heliboard | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a |
| ios-quicktype | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.5% [0.3, 0.8] |
| macos-candidates | 3.3% [1.8, 4.8] | 6.7% [4.9, 8.4] | 2.9% [2.1, 3.7] | 83.8% [82.7, 84.7] |
| macos-completions | 2.2% [1.2, 3.4] | 4.7% [3.3, 6.1] | 2.8% [2.0, 3.7] | 76.8% [73.4, 79.7] |
| **Windows** |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.1% [0.0, 0.2] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a |
| windows-text-prediction | 9.2% [7.0, 11.5] | 9.4% [7.3, 11.6] | 7.8% [6.5, 9.2] | 79.5% [75.9, 82.8] |
| **Linux** |  |  |  |  |
| ibus-typing-booster | 1.9% [1.1, 2.7] | 4.7% [3.4, 5.9] | 4.6% [3.8, 5.5] | 84.6% [83.5, 85.6] |
| presage | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | n/a | 0.0% [0.0, 0.0] |
| **Bounds** |  |  |  |  |
| bound: every word completed after its first letter | 56.9% [54.8, 58.7] |  |  |  |
| bound: every word completed after its first letter, the space free | 67.5% [65.9, 68.9] |  |  |  |
| bound: every word predicted before it is typed | 70.9% [69.4, 72.1] |  |  |  |
| bound: every word predicted before it is typed, the space free | 82.6% [81.6, 83.5] |  |  |  |

## By letters typed

`first@k`: the share of words (of at least k + 2 letters) whose first suggestion is right after k letters of the word; k = 0 is the next word.

**messages, English**

| system | k = 0 | k = 1 | k = 2 | k = 3 | k = 4 |
|---|---:|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 25.1% [22.4, 27.9] | 51.8% [48.5, 54.7] | 59.3% [55.5, 62.9] | 63.4% [58.6, 67.7] | 68.4% [62.5, 73.7] |
| grayling, Tab without a space, Surer (0.5) | 9.7% [7.7, 11.7] | 36.6% [32.4, 40.6] | 44.9% [40.5, 49.2] | 50.6% [45.7, 55.3] | 51.6% [44.8, 57.9] |
| grayling, Tab without a space, always | 25.7% [23.0, 28.5] | 52.1% [48.9, 55.0] | 59.7% [55.8, 63.4] | 64.6% [59.7, 69.1] | 70.7% [65.2, 75.6] |
| grayling, space after Tab, as it comes (0.2) | 25.1% [22.4, 27.9] | 51.8% [48.5, 54.7] | 59.3% [55.5, 62.9] | 63.4% [58.6, 67.7] | 68.4% [62.5, 73.7] |
| grayling, space after Tab, Surer (0.5) | 9.7% [7.7, 11.7] | 36.6% [32.4, 40.6] | 44.9% [40.5, 49.2] | 50.6% [45.7, 55.3] | 51.6% [44.8, 57.9] |
| grayling, space after Tab, always | 25.7% [23.0, 28.5] | 52.1% [48.9, 55.0] | 59.7% [55.8, 63.4] | 64.6% [59.7, 69.1] | 70.7% [65.2, 75.6] |
| grayling-small, Tab without a space, as it comes (0.2) | 17.6% [15.2, 20.3] | 36.0% [32.5, 39.5] | 45.1% [40.5, 49.5] | 54.3% [49.2, 59.4] | 60.5% [54.3, 66.5] |
| grayling-small, Tab without a space, Surer (0.5) | 5.0% [3.4, 6.8] | 22.4% [18.8, 26.1] | 27.1% [23.3, 30.9] | 34.2% [28.9, 39.2] | 34.4% [28.2, 40.3] |
| grayling-small, Tab without a space, always | 19.6% [17.1, 22.2] | 36.8% [33.2, 40.2] | 48.2% [43.6, 52.8] | 57.8% [52.3, 62.9] | 65.6% [59.5, 71.6] |
| grayling-small, space after Tab, as it comes (0.2) | 17.6% [15.2, 20.3] | 36.0% [32.5, 39.5] | 45.1% [40.5, 49.5] | 54.3% [49.2, 59.4] | 60.5% [54.3, 66.5] |
| grayling-small, space after Tab, Surer (0.5) | 5.0% [3.4, 6.8] | 22.4% [18.8, 26.1] | 27.1% [23.3, 30.9] | 34.2% [28.9, 39.2] | 34.4% [28.2, 40.3] |
| grayling-small, space after Tab, always | 19.6% [17.1, 22.2] | 36.8% [33.2, 40.2] | 48.2% [43.6, 52.8] | 57.8% [52.3, 62.9] | 65.6% [59.5, 71.6] |
| **Android** |  |  |  |  |  |
| aosp | 0.0% [0.0, 0.0] | 11.6% [9.9, 13.3] | 5.7% [3.7, 7.8] | 21.4% [17.0, 26.2] | 34.4% [28.6, 40.0] |
| futo (approximate) | 21.6% [18.9, 24.3] | 7.1% [5.1, 9.1] | 37.9% [33.8, 42.1] | 50.0% [43.8, 55.8] | 58.6% [52.8, 64.3] |
| gboard | 17.9% [15.6, 20.1] | 40.7% [37.0, 44.4] | 40.5% [36.6, 44.5] | 50.6% [45.3, 55.9] | 63.7% [56.6, 70.7] |
| heliboard | 4.8% [3.5, 6.1] | 12.6% [10.8, 14.6] | 5.7% [3.6, 7.9] | 21.4% [16.8, 26.4] | 33.5% [27.7, 39.0] |
| **iPhone and macOS** |  |  |  |  |  |
| ios-inline | 3.0% [2.0, 4.1] | 3.1% [1.8, 4.4] | 13.2% [10.8, 15.8] | 26.4% [21.6, 31.2] | 36.3% [29.4, 43.3] |
| ios-quicktype | 9.9% [7.9, 12.0] | 41.0% [37.4, 44.5] | 47.6% [43.4, 52.0] | 55.6% [49.8, 61.5] | 65.6% [59.0, 72.1] |
| macos-candidates | 16.9% [14.5, 19.4] | 36.3% [32.6, 40.0] | 45.8% [41.4, 50.4] | 55.3% [48.5, 62.1] | 65.1% [58.1, 72.1] |
| macos-completions | 16.9% [14.5, 19.4] | 36.3% [32.6, 40.0] | 45.8% [41.4, 50.4] | 55.3% [48.5, 62.1] | 65.1% [58.1, 72.1] |
| **Windows** |  |  |  |  |  |
| edge-text-prediction | 6.3% [4.5, 8.2] | 7.9% [5.8, 10.4] | 11.7% [8.9, 14.7] | 18.3% [13.6, 23.4] | 22.3% [16.1, 29.0] |
| windows-hardware-keyboard (approximate) | 15.9% [13.7, 18.2] | 35.3% [31.5, 39.1] | 30.2% [25.9, 34.7] | 41.0% [35.2, 46.9] | 51.2% [44.7, 57.7] |
| windows-text-prediction | 12.7% [10.7, 14.9] | 30.9% [27.3, 34.4] | 33.2% [29.3, 37.2] | 42.5% [37.3, 47.7] | 45.1% [38.5, 51.3] |
| **Linux** |  |  |  |  |  |
| ibus-typing-booster | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 3.4% [1.7, 5.3] | 14.4% [9.2, 19.9] |
| presage | 8.5% [7.0, 10.0] | 6.9% [4.9, 9.1] | 7.3% [5.1, 9.6] | 8.7% [5.6, 12.0] | 2.8% [0.9, 5.0] |

**sentences, English**

| system | k = 0 | k = 1 | k = 2 | k = 3 | k = 4 |
|---|---:|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 28.0% [25.1, 30.8] | 46.7% [43.1, 50.1] | 52.5% [48.5, 56.4] | 61.0% [57.1, 65.0] | 64.5% [60.1, 69.1] |
| grayling, Tab without a space, Surer (0.5) | 12.4% [10.2, 14.6] | 32.4% [28.9, 35.7] | 39.3% [35.1, 43.6] | 45.3% [41.0, 49.6] | 47.3% [42.7, 52.1] |
| grayling, Tab without a space, always | 29.0% [26.0, 32.0] | 46.9% [43.4, 50.3] | 52.8% [48.8, 56.6] | 62.0% [58.0, 66.0] | 66.3% [61.6, 71.0] |
| grayling, space after Tab, as it comes (0.2) | 28.0% [25.1, 30.8] | 46.7% [43.1, 50.1] | 52.5% [48.5, 56.4] | 61.0% [57.1, 65.0] | 64.5% [60.1, 69.1] |
| grayling, space after Tab, Surer (0.5) | 12.4% [10.2, 14.6] | 32.4% [28.9, 35.7] | 39.3% [35.1, 43.6] | 45.3% [41.0, 49.6] | 47.3% [42.7, 52.1] |
| grayling, space after Tab, always | 29.0% [26.0, 32.0] | 46.9% [43.4, 50.3] | 52.8% [48.8, 56.6] | 62.0% [58.0, 66.0] | 66.3% [61.6, 71.0] |
| grayling-small, Tab without a space, as it comes (0.2) | 16.5% [14.5, 18.6] | 28.9% [26.2, 31.6] | 33.3% [29.3, 37.3] | 43.0% [38.5, 47.5] | 44.5% [39.0, 50.0] |
| grayling-small, Tab without a space, Surer (0.5) | 4.6% [3.3, 6.1] | 16.6% [14.4, 18.8] | 15.9% [13.0, 18.9] | 20.2% [16.1, 24.1] | 21.1% [16.4, 25.8] |
| grayling-small, Tab without a space, always | 18.7% [16.8, 20.7] | 30.4% [27.6, 33.1] | 34.5% [30.4, 38.5] | 45.7% [41.1, 50.3] | 51.4% [46.2, 56.6] |
| grayling-small, space after Tab, as it comes (0.2) | 16.5% [14.5, 18.6] | 28.9% [26.2, 31.6] | 33.3% [29.3, 37.3] | 43.0% [38.5, 47.5] | 44.5% [39.0, 50.0] |
| grayling-small, space after Tab, Surer (0.5) | 4.6% [3.3, 6.1] | 16.6% [14.4, 18.8] | 15.9% [13.0, 18.9] | 20.2% [16.1, 24.1] | 21.1% [16.4, 25.8] |
| grayling-small, space after Tab, always | 18.7% [16.8, 20.7] | 30.4% [27.6, 33.1] | 34.5% [30.4, 38.5] | 45.7% [41.1, 50.3] | 51.4% [46.2, 56.6] |
| **Android** |  |  |  |  |  |
| aosp | 0.0% [0.0, 0.0] | 15.0% [12.8, 17.2] | 5.4% [4.0, 6.8] | 11.1% [8.3, 14.2] | 32.1% [27.7, 36.9] |
| futo (approximate) | 19.9% [17.5, 22.4] | 9.0% [7.3, 10.6] | 25.7% [22.5, 28.8] | 33.2% [29.2, 37.3] | 48.1% [42.9, 53.3] |
| gboard | 14.6% [12.6, 16.4] | 26.3% [23.7, 28.8] | 20.1% [17.2, 23.1] | 29.4% [25.4, 33.4] | 44.0% [39.0, 48.9] |
| heliboard | 3.8% [2.8, 4.9] | 15.3% [13.1, 17.6] | 4.9% [3.4, 6.5] | 11.3% [8.4, 14.5] | 32.1% [27.6, 37.0] |
| **iPhone and macOS** |  |  |  |  |  |
| ios-inline | 4.7% [3.3, 6.3] | 4.0% [2.7, 5.5] | 11.6% [8.9, 14.4] | 20.5% [17.2, 24.0] | 34.2% [29.3, 39.1] |
| ios-quicktype | 7.4% [5.9, 9.0] | 36.9% [34.1, 39.7] | 42.3% [38.6, 45.9] | 52.8% [48.6, 56.9] | 59.9% [54.9, 64.6] |
| macos-candidates | 16.4% [14.7, 18.2] | 31.4% [28.7, 33.9] | 33.6% [30.1, 37.2] | 47.4% [43.3, 51.4] | 56.8% [51.5, 62.1] |
| macos-completions | 16.4% [14.7, 18.2] | 31.4% [28.7, 33.9] | 33.6% [30.1, 37.2] | 47.4% [43.3, 51.4] | 56.8% [51.5, 62.1] |
| **Windows** |  |  |  |  |  |
| edge-text-prediction | 5.2% [3.7, 6.7] | 6.7% [4.5, 8.8] | 10.4% [7.4, 13.6] | 14.0% [10.4, 17.7] | 17.0% [12.4, 21.6] |
| windows-hardware-keyboard (approximate) | 12.7% [10.9, 14.6] | 24.1% [21.7, 26.5] | 14.3% [11.4, 17.4] | 27.1% [23.0, 31.1] | 33.9% [28.8, 38.9] |
| windows-text-prediction | 10.0% [8.3, 11.7] | 19.2% [16.8, 21.6] | 16.8% [14.1, 19.4] | 24.2% [20.2, 28.3] | 29.8% [24.9, 34.9] |
| **Linux** |  |  |  |  |  |
| ibus-typing-booster | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 2.3% [0.9, 3.9] | 9.0% [6.2, 12.1] |
| presage | 7.1% [5.5, 8.9] | 6.2% [4.5, 8.0] | 4.9% [3.3, 6.6] | 6.3% [4.3, 8.6] | 4.4% [2.5, 6.4] |

**sentences, the 8 other languages together**

| system | k = 0 | k = 1 | k = 2 | k = 3 | k = 4 |
|---|---:|---:|---:|---:|---:|
| **Grayling** |  |  |  |  |  |
| grayling, Tab without a space, as it comes (0.2) | 17.5% [16.0, 19.0] | 33.0% [30.6, 35.4] | 38.7% [35.9, 41.4] | 46.0% [43.0, 49.0] | 49.4% [46.1, 52.8] |
| grayling, Tab without a space, Surer (0.5) | 5.6% [4.7, 6.6] | 18.8% [16.9, 20.8] | 22.9% [20.4, 25.5] | 28.4% [25.5, 31.3] | 30.2% [27.0, 33.5] |
| grayling, Tab without a space, always | 18.9% [17.5, 20.4] | 33.6% [31.2, 35.9] | 39.2% [36.4, 42.0] | 48.1% [45.1, 51.0] | 51.9% [48.6, 55.3] |
| grayling, space after Tab, as it comes (0.2) | 17.5% [16.0, 19.0] | 33.0% [30.6, 35.4] | 38.7% [35.9, 41.4] | 46.0% [43.0, 49.0] | 49.4% [46.1, 52.8] |
| grayling, space after Tab, Surer (0.5) | 5.6% [4.7, 6.6] | 18.8% [16.9, 20.8] | 22.9% [20.4, 25.5] | 28.4% [25.5, 31.3] | 30.2% [27.0, 33.5] |
| grayling, space after Tab, always | 18.9% [17.5, 20.4] | 33.6% [31.2, 35.9] | 39.2% [36.4, 42.0] | 48.1% [45.1, 51.0] | 51.9% [48.6, 55.3] |
| grayling-small, Tab without a space, as it comes (0.2) | 8.7% [7.5, 9.8] | 17.3% [15.7, 18.9] | 20.2% [18.3, 22.1] | 25.8% [23.6, 27.9] | 27.4% [24.8, 30.1] |
| grayling-small, Tab without a space, Surer (0.5) | 1.6% [1.2, 2.1] | 8.1% [7.0, 9.3] | 8.2% [6.9, 9.6] | 10.4% [8.8, 12.1] | 10.0% [8.2, 11.8] |
| grayling-small, Tab without a space, always | 11.2% [10.0, 12.5] | 18.6% [16.9, 20.2] | 22.1% [20.2, 24.1] | 31.0% [28.7, 33.3] | 33.4% [30.6, 36.4] |
| grayling-small, space after Tab, as it comes (0.2) | 8.7% [7.5, 9.8] | 17.3% [15.7, 18.9] | 20.2% [18.3, 22.1] | 25.8% [23.6, 27.9] | 27.4% [24.8, 30.1] |
| grayling-small, space after Tab, Surer (0.5) | 1.6% [1.2, 2.1] | 8.1% [7.0, 9.3] | 8.2% [6.9, 9.6] | 10.4% [8.8, 12.1] | 10.0% [8.2, 11.8] |
| grayling-small, space after Tab, always | 11.2% [10.0, 12.5] | 18.6% [16.9, 20.2] | 22.1% [20.2, 24.1] | 31.0% [28.7, 33.3] | 33.4% [30.6, 36.4] |
| **Android** |  |  |  |  |  |
| aosp | n/a | n/a | n/a | n/a | n/a |
| futo (approximate) | n/a | n/a | n/a | n/a | n/a |
| gboard | 10.0% [8.7, 11.2] | 16.8% [15.3, 18.3] | 21.1% [19.2, 23.1] | 34.3% [31.7, 37.0] | 44.9% [42.0, 47.9] |
| heliboard | n/a | n/a | n/a | n/a | n/a |
| **iPhone and macOS** |  |  |  |  |  |
| ios-inline | n/a | n/a | n/a | n/a | n/a |
| ios-quicktype | 5.9% [5.0, 6.8] | 26.0% [23.8, 28.3] | 31.9% [29.0, 34.7] | 44.0% [40.3, 47.7] | 50.6% [46.2, 55.1] |
| macos-candidates | 0.1% [0.0, 0.2] | 1.7% [1.1, 2.2] | 1.6% [1.0, 2.2] | 2.5% [1.8, 3.4] | 3.9% [2.7, 5.1] |
| macos-completions | 0.1% [0.0, 0.2] | 1.7% [1.2, 2.3] | 1.9% [1.2, 2.5] | 3.5% [2.7, 4.4] | 5.2% [4.0, 6.5] |
| **Windows** |  |  |  |  |  |
| edge-text-prediction | 0.0% [0.0, 0.1] | 0.0% [0.0, 0.0] | 0.0% [0.0, 0.0] | 0.1% [0.0, 0.2] | 0.1% [0.0, 0.2] |
| windows-hardware-keyboard (approximate) | n/a | n/a | n/a | n/a | n/a |
| windows-text-prediction | 5.1% [4.2, 6.0] | 10.7% [9.3, 12.1] | 13.1% [11.6, 14.7] | 20.8% [18.7, 23.0] | 25.9% [23.3, 28.6] |
| **Linux** |  |  |  |  |  |
| ibus-typing-booster | 0.1% [0.0, 0.2] | 0.1% [0.0, 0.3] | 0.3% [0.1, 0.5] | 1.5% [0.9, 2.1] | 5.6% [4.2, 6.9] |
| presage | 1.6% [1.0, 2.2] | 1.3% [0.8, 1.8] | 0.8% [0.5, 1.3] | 1.2% [0.6, 1.8] | 0.5% [0.2, 1.0] |

## Differences from Grayling with the space after Tab (as it comes)

Keys saved, in percentage points: Grayling with the space after Tab, as it comes minus the row, paired bootstrap over the texts both have. Above 0: Grayling saves more.

**messages, English**

| against | saved@1 | saved@3 |
|---|---:|---:|
| **Grayling** |  |  |
| grayling, Tab without a space, as it comes (0.2) | +7.5 [+7.0, +8.0] | +7.5 [+7.0, +8.0] |
| grayling, Tab without a space, Surer (0.5) | +20.6 [+19.3, +22.0] | +20.6 [+19.3, +22.0] |
| grayling, Tab without a space, always | +6.7 [+6.0, +7.4] | +6.7 [+6.0, +7.4] |
| grayling, space after Tab, Surer (0.5) | +13.3 [+11.8, +14.8] | +13.3 [+11.8, +14.8] |
| grayling, space after Tab, always | -0.8 [-1.4, -0.4] | -0.8 [-1.4, -0.4] |
| grayling-small, Tab without a space, as it comes (0.2) | +16.7 [+14.9, +18.6] | +16.7 [+14.9, +18.6] |
| grayling-small, Tab without a space, Surer (0.5) | +29.7 [+28.0, +31.5] | +29.7 [+28.0, +31.5] |
| grayling-small, Tab without a space, always | +14.4 [+12.6, +16.2] | +14.4 [+12.6, +16.2] |
| grayling-small, space after Tab, as it comes (0.2) | +9.2 [+7.3, +11.1] | +9.2 [+7.3, +11.1] |
| grayling-small, space after Tab, Surer (0.5) | +24.1 [+22.2, +26.1] | +24.1 [+22.2, +26.1] |
| grayling-small, space after Tab, always | +6.5 [+4.6, +8.3] | +6.5 [+4.6, +8.3] |
| **Android** |  |  |
| aosp | +28.6 [+26.4, +30.7] | +17.6 [+15.4, +19.8] |
| futo (approximate) | +11.2 [+9.2, +13.1] | -0.7 [-2.8, +1.4] |
| gboard | +8.4 [+6.2, +10.5] | -0.1 [-2.6, +2.2] |
| heliboard | +26.6 [+24.5, +28.5] | +13.5 [+11.1, +15.7] |
| **iPhone and macOS** |  |  |
| ios-inline | +29.3 [+27.6, +30.9] | +29.3 [+27.6, +30.9] |
| ios-quicktype | +9.3 [+7.1, +11.5] | -3.1 [-5.2, -0.8] |
| macos-candidates | +8.4 [+5.9, +10.8] | -2.7 [-5.0, -0.6] |
| macos-completions | +18.4 [+16.2, +20.6] | +9.5 [+7.4, +11.5] |
| **Windows** |  |  |
| edge-text-prediction | +32.9 [+30.7, +35.1] | +32.9 [+30.7, +35.1] |
| windows-hardware-keyboard (approximate) | +11.5 [+9.0, +13.8] | -0.4 [-3.0, +2.1] |
| windows-text-prediction | +17.3 [+15.1, +19.4] | +17.2 [+15.0, +19.4] |
| **Linux** |  |  |
| ibus-typing-booster | +38.9 [+37.0, +40.8] | +35.1 [+33.1, +36.9] |
| presage | +32.1 [+29.7, +34.5] | +18.6 [+15.8, +21.2] |

**sentences, English**

| against | saved@1 | saved@3 |
|---|---:|---:|
| **Grayling** |  |  |
| grayling, Tab without a space, as it comes (0.2) | +7.4 [+7.0, +7.7] | +7.4 [+7.0, +7.7] |
| grayling, Tab without a space, Surer (0.5) | +20.4 [+19.0, +21.9] | +20.4 [+19.0, +21.9] |
| grayling, Tab without a space, always | +6.4 [+5.8, +7.0] | +6.4 [+5.8, +7.0] |
| grayling, space after Tab, Surer (0.5) | +13.5 [+12.1, +15.0] | +13.5 [+12.1, +15.0] |
| grayling, space after Tab, always | -1.0 [-1.5, -0.6] | -1.0 [-1.5, -0.6] |
| grayling-small, Tab without a space, as it comes (0.2) | +21.0 [+19.3, +22.8] | +21.0 [+19.3, +22.8] |
| grayling-small, Tab without a space, Surer (0.5) | +34.7 [+33.0, +36.4] | +34.7 [+33.0, +36.4] |
| grayling-small, Tab without a space, always | +18.3 [+16.7, +20.1] | +18.3 [+16.7, +20.1] |
| grayling-small, space after Tab, as it comes (0.2) | +14.2 [+12.4, +16.1] | +14.2 [+12.4, +16.1] |
| grayling-small, space after Tab, Surer (0.5) | +30.2 [+28.4, +32.1] | +30.2 [+28.4, +32.1] |
| grayling-small, space after Tab, always | +10.9 [+9.2, +12.8] | +10.9 [+9.2, +12.8] |
| **Android** |  |  |
| aosp | +28.4 [+26.2, +30.4] | +15.8 [+13.5, +18.0] |
| futo (approximate) | +14.5 [+12.7, +16.4] | +2.9 [+1.1, +4.8] |
| gboard | +16.9 [+15.0, +18.8] | +7.3 [+5.4, +9.2] |
| heliboard | +27.5 [+25.3, +29.6] | +13.0 [+10.7, +15.2] |
| **iPhone and macOS** |  |  |
| ios-inline | +28.9 [+26.9, +30.9] | +28.9 [+26.9, +30.9] |
| ios-quicktype | +10.5 [+8.4, +12.5] | -2.1 [-4.2, +0.0] |
| macos-candidates | +11.0 [+8.8, +13.2] | -1.3 [-3.5, +0.9] |
| macos-completions | +20.2 [+18.1, +22.3] | +10.5 [+8.3, +12.6] |
| **Windows** |  |  |
| edge-text-prediction | +35.6 [+33.4, +37.8] | +35.6 [+33.4, +37.8] |
| windows-hardware-keyboard (approximate) | +20.0 [+17.8, +22.1] | +6.7 [+4.3, +9.1] |
| windows-text-prediction | +25.8 [+23.6, +28.0] | +25.7 [+23.5, +27.8] |
| **Linux** |  |  |
| ibus-typing-booster | +40.2 [+37.9, +42.5] | +35.3 [+32.7, +37.8] |
| presage | +35.2 [+33.1, +37.3] | +25.9 [+23.8, +27.8] |

**sentences, the 8 other languages together**

| against | saved@1 | saved@3 |
|---|---:|---:|
| **Grayling** |  |  |
| grayling, Tab without a space, as it comes (0.2) | +6.1 [+5.8, +6.4] | +6.1 [+5.8, +6.4] |
| grayling, Tab without a space, Surer (0.5) | +19.5 [+18.6, +20.5] | +19.5 [+18.6, +20.5] |
| grayling, Tab without a space, always | +4.7 [+4.2, +5.1] | +4.7 [+4.2, +5.1] |
| grayling, space after Tab, Surer (0.5) | +15.1 [+14.2, +16.1] | +15.1 [+14.2, +16.1] |
| grayling, space after Tab, always | -1.5 [-1.9, -1.3] | -1.5 [-1.9, -1.3] |
| grayling-small, Tab without a space, as it comes (0.2) | +19.6 [+18.4, +20.8] | +19.6 [+18.4, +20.8] |
| grayling-small, Tab without a space, Surer (0.5) | +29.6 [+28.1, +31.1] | +29.6 [+28.1, +31.1] |
| grayling-small, Tab without a space, always | +16.4 [+15.2, +17.7] | +16.4 [+15.2, +17.7] |
| grayling-small, space after Tab, as it comes (0.2) | +14.8 [+13.6, +16.0] | +14.8 [+13.6, +16.0] |
| grayling-small, space after Tab, Surer (0.5) | +27.3 [+25.9, +28.7] | +27.3 [+25.9, +28.7] |
| grayling-small, space after Tab, always | +10.9 [+9.7, +12.1] | +10.9 [+9.7, +12.1] |
| **Android** |  |  |
| aosp | n/a | n/a |
| futo (approximate) | n/a | n/a |
| gboard | +8.1 [+6.6, +9.6] | -1.6 [-3.1, -0.1] |
| heliboard | n/a | n/a |
| **iPhone and macOS** |  |  |
| ios-inline | n/a | n/a |
| ios-quicktype | +4.4 [+2.6, +6.2] | -4.1 [-6.1, -2.0] |
| macos-candidates | +31.4 [+29.7, +33.1] | +27.3 [+25.5, +29.0] |
| macos-completions | +31.6 [+29.8, +33.4] | +27.4 [+25.6, +29.2] |
| **Windows** |  |  |
| edge-text-prediction | +34.9 [+33.1, +36.7] | +34.9 [+33.1, +36.7] |
| windows-hardware-keyboard (approximate) | n/a | n/a |
| windows-text-prediction | +20.0 [+18.4, +21.5] | +19.9 [+18.3, +21.4] |
| **Linux** |  |  |
| ibus-typing-booster | +31.6 [+29.9, +33.3] | +27.6 [+25.8, +29.4] |
| presage | +33.2 [+31.5, +35.0] | +30.8 [+28.8, +32.7] |

## Differences from Grayling, Tab without a space (as it comes)

Keys saved, in percentage points: Grayling with Tab without a space, as it comes minus the row, paired bootstrap over the texts both have. Above 0: Grayling saves more.

**messages, English**

| against | saved@1 | saved@3 |
|---|---:|---:|
| **Grayling** |  |  |
| grayling, Tab without a space, Surer (0.5) | +13.1 [+11.8, +14.4] | +13.1 [+11.8, +14.4] |
| grayling, Tab without a space, always | -0.8 [-1.4, -0.4] | -0.8 [-1.4, -0.4] |
| grayling, space after Tab, as it comes (0.2) | -7.5 [-8.0, -7.0] | -7.5 [-8.0, -7.0] |
| grayling, space after Tab, Surer (0.5) | +5.8 [+4.3, +7.3] | +5.8 [+4.3, +7.3] |
| grayling, space after Tab, always | -8.4 [-9.0, -7.8] | -8.4 [-9.0, -7.8] |
| grayling-small, Tab without a space, as it comes (0.2) | +9.2 [+7.4, +11.0] | +9.2 [+7.4, +11.0] |
| grayling-small, Tab without a space, Surer (0.5) | +22.2 [+20.5, +23.9] | +22.2 [+20.5, +23.9] |
| grayling-small, Tab without a space, always | +6.8 [+5.1, +8.5] | +6.8 [+5.1, +8.5] |
| grayling-small, space after Tab, as it comes (0.2) | +1.6 [-0.2, +3.6] | +1.6 [-0.2, +3.6] |
| grayling-small, space after Tab, Surer (0.5) | +16.6 [+14.7, +18.6] | +16.6 [+14.7, +18.6] |
| grayling-small, space after Tab, always | -1.1 [-2.9, +0.7] | -1.1 [-2.9, +0.7] |
| **Android** |  |  |
| aosp | +21.1 [+18.8, +23.1] | +10.1 [+7.7, +12.3] |
| futo (approximate) | +3.6 [+1.6, +5.5] | -8.3 [-10.4, -6.1] |
| gboard | +0.9 [-1.4, +3.0] | -7.7 [-10.2, -5.3] |
| heliboard | +19.0 [+16.9, +21.0] | +5.9 [+3.5, +8.2] |
| **iPhone and macOS** |  |  |
| ios-inline | +21.7 [+20.1, +23.4] | +21.7 [+20.1, +23.4] |
| ios-quicktype | +1.8 [-0.4, +4.0] | -10.6 [-12.9, -8.3] |
| macos-candidates | +0.9 [-1.7, +3.3] | -10.3 [-12.6, -8.1] |
| macos-completions | +10.9 [+8.6, +13.0] | +2.0 [-0.2, +4.0] |
| **Windows** |  |  |
| edge-text-prediction | +25.4 [+23.1, +27.5] | +25.4 [+23.1, +27.5] |
| windows-hardware-keyboard (approximate) | +3.9 [+1.4, +6.4] | -7.9 [-10.7, -5.4] |
| windows-text-prediction | +9.7 [+7.4, +12.0] | +9.7 [+7.4, +11.9] |
| **Linux** |  |  |
| ibus-typing-booster | +31.4 [+29.5, +33.2] | +27.5 [+25.6, +29.4] |
| presage | +24.6 [+22.1, +27.0] | +11.0 [+8.2, +13.7] |

**sentences, English**

| against | saved@1 | saved@3 |
|---|---:|---:|
| **Grayling** |  |  |
| grayling, Tab without a space, Surer (0.5) | +13.1 [+11.8, +14.4] | +13.1 [+11.8, +14.4] |
| grayling, Tab without a space, always | -1.0 [-1.4, -0.6] | -1.0 [-1.4, -0.6] |
| grayling, space after Tab, as it comes (0.2) | -7.4 [-7.7, -7.0] | -7.4 [-7.7, -7.0] |
| grayling, space after Tab, Surer (0.5) | +6.2 [+4.8, +7.6] | +6.2 [+4.8, +7.6] |
| grayling, space after Tab, always | -8.4 [-8.9, -7.9] | -8.4 [-8.9, -7.9] |
| grayling-small, Tab without a space, as it comes (0.2) | +13.7 [+12.0, +15.4] | +13.7 [+12.0, +15.4] |
| grayling-small, Tab without a space, Surer (0.5) | +27.3 [+25.6, +29.0] | +27.3 [+25.6, +29.0] |
| grayling-small, Tab without a space, always | +11.0 [+9.4, +12.6] | +11.0 [+9.4, +12.6] |
| grayling-small, space after Tab, as it comes (0.2) | +6.9 [+5.0, +8.8] | +6.9 [+5.0, +8.8] |
| grayling-small, space after Tab, Surer (0.5) | +22.8 [+21.0, +24.7] | +22.8 [+21.0, +24.7] |
| grayling-small, space after Tab, always | +3.6 [+1.8, +5.4] | +3.6 [+1.8, +5.4] |
| **Android** |  |  |
| aosp | +21.0 [+18.9, +23.1] | +8.4 [+6.2, +10.6] |
| futo (approximate) | +7.2 [+5.4, +8.9] | -4.4 [-6.2, -2.6] |
| gboard | +9.6 [+7.6, +11.5] | -0.0 [-2.0, +1.8] |
| heliboard | +20.1 [+17.9, +22.3] | +5.6 [+3.3, +7.8] |
| **iPhone and macOS** |  |  |
| ios-inline | +21.5 [+19.6, +23.5] | +21.5 [+19.6, +23.5] |
| ios-quicktype | +3.1 [+1.1, +5.2] | -9.5 [-11.5, -7.3] |
| macos-candidates | +3.7 [+1.4, +5.9] | -8.7 [-10.9, -6.5] |
| macos-completions | +12.9 [+10.8, +14.9] | +3.1 [+1.0, +5.2] |
| **Windows** |  |  |
| edge-text-prediction | +28.2 [+26.1, +30.4] | +28.2 [+26.1, +30.4] |
| windows-hardware-keyboard (approximate) | +12.6 [+10.5, +14.8] | -0.7 [-3.1, +1.8] |
| windows-text-prediction | +18.4 [+16.3, +20.6] | +18.3 [+16.2, +20.4] |
| **Linux** |  |  |
| ibus-typing-booster | +32.9 [+30.6, +35.1] | +28.0 [+25.5, +30.5] |
| presage | +27.9 [+25.7, +29.9] | +18.5 [+16.4, +20.5] |

**sentences, the 8 other languages together**

| against | saved@1 | saved@3 |
|---|---:|---:|
| **Grayling** |  |  |
| grayling, Tab without a space, Surer (0.5) | +13.4 [+12.6, +14.3] | +13.4 [+12.6, +14.3] |
| grayling, Tab without a space, always | -1.4 [-1.7, -1.2] | -1.4 [-1.7, -1.2] |
| grayling, space after Tab, as it comes (0.2) | -6.1 [-6.4, -5.8] | -6.1 [-6.4, -5.8] |
| grayling, space after Tab, Surer (0.5) | +9.0 [+8.2, +9.9] | +9.0 [+8.2, +9.9] |
| grayling, space after Tab, always | -7.6 [-8.0, -7.3] | -7.6 [-8.0, -7.3] |
| grayling-small, Tab without a space, as it comes (0.2) | +13.5 [+12.4, +14.6] | +13.5 [+12.4, +14.6] |
| grayling-small, Tab without a space, Surer (0.5) | +23.5 [+22.2, +24.8] | +23.5 [+22.2, +24.8] |
| grayling-small, Tab without a space, always | +10.3 [+9.2, +11.5] | +10.3 [+9.2, +11.5] |
| grayling-small, space after Tab, as it comes (0.2) | +8.7 [+7.6, +9.8] | +8.7 [+7.6, +9.8] |
| grayling-small, space after Tab, Surer (0.5) | +21.2 [+20.0, +22.5] | +21.2 [+20.0, +22.5] |
| grayling-small, space after Tab, always | +4.8 [+3.7, +6.0] | +4.8 [+3.7, +6.0] |
| **Android** |  |  |
| aosp | n/a | n/a |
| futo (approximate) | n/a | n/a |
| gboard | +2.0 [+0.7, +3.4] | -7.7 [-9.1, -6.3] |
| heliboard | n/a | n/a |
| **iPhone and macOS** |  |  |
| ios-inline | n/a | n/a |
| ios-quicktype | -1.7 [-3.4, +0.1] | -10.2 [-12.2, -8.1] |
| macos-candidates | +25.3 [+23.8, +26.8] | +21.2 [+19.6, +22.8] |
| macos-completions | +25.5 [+23.9, +27.2] | +21.3 [+19.7, +22.9] |
| **Windows** |  |  |
| edge-text-prediction | +28.8 [+27.2, +30.4] | +28.8 [+27.2, +30.4] |
| windows-hardware-keyboard (approximate) | n/a | n/a |
| windows-text-prediction | +13.9 [+12.4, +15.3] | +13.8 [+12.3, +15.2] |
| **Linux** |  |  |
| ibus-typing-booster | +25.5 [+23.9, +27.0] | +21.5 [+19.9, +23.1] |
| presage | +27.1 [+25.5, +28.8] | +24.7 [+22.9, +26.5] |

## Speed

The time of each answer in ms, where the records have one: for Grayling the HTTP API on this computer (CPU only; the engine's own time beside it), for ibus-typing-booster and Presage the program's own call, for the iPhone the time from the end of the touch to the last change of the bar. These are not key-to-screen times and are not comparable across platforms (each ran on another machine, loaded with other jobs).

| system | answers | median | p90 | p99 | max | engine median |
|---|---:|---:|---:|---:|---:|---:|
| grayling | 31141 | 47 | 246 | 636 | 1650 | 46 |
| grayling-small | 31141 | 23 | 66 | 138 | 218 | 22 |
| ibus-typing-booster | 30862 | 24 | 101 | 253 | 598 | – |
| ios-inline | 11507 | 192 | 589 | 6076 | 55509 | – |
| ios-quicktype | 31141 | 157 | 347 | 4457 | 45184 | – |
| presage | 16590 | 2 | 3 | 5 | 42 | – |

## What each system is, and what was shown

### Grayling

#### Grayling (both models)

The `grayling` program (release build, version in the header) and its local HTTP API: a 49-million-parameter model of its own that runs on the CPU (grayling-49m, Hugging Face algoprog/grayling-49m), mixed word piece by word piece with Qwen3.5-0.8B-Base (Q8_0, through llama.cpp's llama-server), as the desktop app runs it. Learning is off and no personal model is used. From the second letter of a word on it also weighs the commonest words of the language that begin with the letters typed (its word list, `words.bin`: 183 languages, 23 MB, counted in the model's pretraining text), as the program does by default from 0.1.6.

- Record: `runs/grayling/2026-12-01.jsonl.gz`: 280 texts, 31241 states, 25755 with something shown
- Version: grayling 0.1.6 (protocol 1); grayling-49m@db7f41395e51 (small model, marg word confidence); word list words.bin@bc27b489a638 (183 languages, 23 MB) ON; Qwen3.5-0.8B-Base Q8_0@12458f0e52ed through llama.cpp b12498 llama-server
- Device: AMD Ryzen Threadripper PRO 9955WX 16-Cores, CPU only (CUDA_VISIBLE_DEVICES empty), 8 threads, nice 10; Linux-6.8.0-147-generic-x86_64-with-glibc2.39
- Run: 2026-12-01; `auto_space` False; read after 0 ms
- Settings: surface: text; context: none (no earlier text, nothing after the caret); learning: off (personalise false); personal_model: none; llm: auto; threads: 8; fix: False; next_word: True; word_list: on: the host loads words.bin from the release folder and asks for it in every request that is not inside a text (min_prefix 2, m 20, lam 0.25, weigh 4, budget 3, time guard 25 ms; docs/suggestions.md); the rows after a path are kept from one request to the next of the same context; default_precision: 0.2; precisions: [0.2, 0.3, 0.4, 0.5]; show: at the default precision 0.2: the engine's default (Request.precision) and the desktop app's More (grayling-app settings.rs precision 0.2); the app's Surer is 0.5, Balanced 0.4 (apps/desktop/ui/src/logic.ts); accept: Tab (the desktop app's default); -> is not used; http: grayling http (docs/http-api.md); thresholds: crates/grayling-pins calibration_marg per plan (no judged guesses: none fitted to a person)
- What it shows: One suggestion as grey text after the caret: the rest of the word being typed (often with the punctuation that follows it), and the next word, dimmer. It is shown when the engine is sure enough: the default asks that 20% of what it shows be right (the app's More); Surer is 0.5. In the engine's records the next word comes with the space it begins with (a second Tab takes it); how Tab is scored, with and without the space Grayling adds after a word, is below. In the "always" row every guess is shown. Two ways of scoring Tab: *Tab without a space* (Grayling up to 0.1.2: no space is added after a word) and *space after Tab* (Grayling since 0.1.3, which adds a space after a word that Tab takes: after text that ends in a letter, a digit or . , ! ? ; : a space is added; the next word then shows without its leading space; if the next character of the text is . , ; : ! ? ) ] } … % ' ’ - the person types it and the app removes the space, in French the space stays before ; : ! ?; otherwise a Backspace). Same engine records, scored again.
- Notes: Every n is asked at precision 0.2 (the record's own fields: word, next, conf, conf_next, theta, show, show_next), then at 0.3, 0.4 and 0.5 (`p`: the same fields of each; `theta` holds the threshold of each precision). `ms` is the client's wall time of the 0.2 request in ms (HTTP on this computer included), `engine_ms` the engine's own.

#### Grayling (the small model alone)

The same program with the language model turned off in its settings: only the 49-million-parameter model, which needs about 150 MB of memory and answers in a few milliseconds on one or two threads of an ordinary processor. From the second letter of a word on it also weighs the commonest words of the language that begin with the letters typed (its word list, `words.bin`: 183 languages, 23 MB, counted in the model's pretraining text), as the program does by default from 0.1.6.

- Record: `runs/grayling-small/2026-12-01.jsonl.gz`: 280 texts, 31241 states, 20765 with something shown
- Version: grayling 0.1.6 (protocol 1); grayling-49m@db7f41395e51 (small model, marg word confidence); word list words.bin@bc27b489a638 (183 languages, 23 MB) ON
- Device: AMD Ryzen Threadripper PRO 9955WX 16-Cores, CPU only (CUDA_VISIBLE_DEVICES empty), 8 threads, nice 10; Linux-6.8.0-147-generic-x86_64-with-glibc2.39
- Run: 2026-12-01; `auto_space` False; read after 0 ms
- Settings: surface: text; context: none (no earlier text, nothing after the caret); learning: off (personalise false); personal_model: none; llm: off; threads: 8; fix: False; next_word: True; word_list: on: the host loads words.bin from the release folder and asks for it in every request that is not inside a text (min_prefix 2, m 20, lam 0.25, weigh 4, budget 3, time guard 25 ms; docs/suggestions.md); the rows after a path are kept from one request to the next of the same context; default_precision: 0.2; precisions: [0.2, 0.3, 0.4, 0.5]; show: at the default precision 0.2: the engine's default (Request.precision) and the desktop app's More (grayling-app settings.rs precision 0.2); the app's Surer is 0.5, Balanced 0.4 (apps/desktop/ui/src/logic.ts); accept: Tab (the desktop app's default); -> is not used; http: grayling http (docs/http-api.md); thresholds: crates/grayling-pins calibration_marg per plan (no judged guesses: none fitted to a person)
- What it shows: As Grayling: grey text, shown when sure enough (0.2 as it comes, Surer 0.5, or always); Tab takes the word, then the next word. Two ways of scoring Tab: *Tab without a space* (Grayling up to 0.1.2: no space is added after a word) and *space after Tab* (Grayling since 0.1.3, which adds a space after a word that Tab takes: after text that ends in a letter, a digit or . , ! ? ; : a space is added; the next word then shows without its leading space; if the next character of the text is . , ; : ! ? ) ] } … % ' ’ - the person types it and the app removes the space, in French the space stays before ; : ! ?; otherwise a Backspace). Same engine records, scored again.
- Notes: Every n is asked at precision 0.2 (the record's own fields: word, next, conf, conf_next, theta, show, show_next), then at 0.3, 0.4 and 0.5 (`p`: the same fields of each; `theta` holds the threshold of each precision). `ms` is the client's wall time of the 0.2 request in ms (HTTP on this computer included), `engine_ms` the engine's own.

### Android

#### The AOSP keyboard (Android)

The plain keyboard of the AOSP Android 17 image (LatinIME) as it comes, with its own English dictionary. English only. It shows no next-word suggestions (its strip is empty after a space).

- Record: `runs/aosp/2026-11-30.jsonl`: 120 texts, 11607 states, 9381 with something shown
- Version: 17 (versionCode 30)
- Device: Android emulator (Pixel 6 profile, 1080x2400 at 420 dpi, 4 cores, 4 GB, KVM, swiftshader_indirect), headless, in Docker; Android 17 (API 37), Android/sdk_phone64_x86_64/emu64x:17/CE2A.260420.051.A3/16571990:userdebug/test-keys
- Run: 2026-11-30; `auto_space` True; read after 200 ms
- Settings: auto-correction off; auto-capitalisation off; double-space full stop off; personalised suggestions (learning) off; contact name suggestions off (as shipped); key sound, popup and vibration off; correction suggestions on; next-word suggestions on; offensive-word block on (as shipped); the test field sets IME_FLAG_NO_PERSONALIZED_LEARNING
- What it shows: A strip of three, the best in the middle; the space after a taken word comes with the next letter.
- Notes: The plain AOSP keyboard (LatinIME of the Android 17 AOSP image 'default' x86_64, build CE2A.260420.051.A3 userdebug), as it comes, with its own English dictionary; network off. It draws no keyboard unless 'show_ime_with_hard_keyboard' is 1 and its process restarted (the emulator reports a hardware keyboard). English only. Its strip is empty after a space (no next-word suggestions). Strip read from the accessibility tree after clearing the accessibility cache; 20 states checked by eye against screenshots, all agree. The stability wait was 200 ms. auto_space: the space is put in with the next letter typed ('I things' then x gives 'I things x'; a space is pending). typed exactly: 120 texts, errors: 0. run stats: {"ao_en": {"typed": 120, "errors": 0, "taps": 12067, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 4392, "key_event_at": []}}

#### FUTO Keyboard (Android; read by OCR)

**Approximate:** its strip is read from screenshots by OCR: right to within about 2% (a random sample of 160 strip pictures had no misread word; 4.7% of the strip pictures may be read short).

FUTO Keyboard 0.1.30 (release APK from FUTO), which predicts with a transformer model that comes in the APK, on the AOSP Android 17 image. English only. It draws its strip without accessibility nodes, so the strip of every state was saved as a picture and read afterwards by two OCR engines, with 55 readings corrected by hand.

- Record: `runs/futo/2026-11-30.jsonl`: 120 texts, 11607 states, 11607 with something shown
- Version: 0.1.30 (versionCode 11751)
- Device: Android emulator (Pixel 6 profile, 1080x2400 at 420 dpi, 4 cores, 4 GB, KVM, swiftshader_indirect), headless, in Docker; Android 17 (API 37), Android/sdk_phone64_x86_64/emu64x:17/CE2A.260420.051.A3/16571990:userdebug/test-keys
- Run: 2026-11-30; `auto_space` True; read after 300 ms
- Settings: auto-correction off; personalised suggestions off; emoji suggestions off; auto-capitalisation off; double-space full stop off; automatic spaces mode: 'Immediate space after suggestions' (not '... and punctuation'); popup on key press off; inline autofill off; suggestion bar on; transformer language model on (as shipped, English v1); smart key-hit detection on (as shipped); the test field sets IME_FLAG_NO_PERSONALIZED_LEARNING
- What it shows: A strip of three, the best in the middle; a tap puts in the word and a space.
- Notes: FUTO Keyboard 0.1.30 (keyboard-0.1.30.apk, github.com/futo-org/android-keyboard release, sha256 0f7bca8365a13cea1cb2c21fb3c96b6fd73fbd64c3b7bd247b764f3e11ed8eba), installed with adb on the AOSP Android 17 image; it predicts with the transformer model that comes inside the APK ('English v1' in its settings), nothing downloaded; network off. English only. THE STRIP'S WORDS COME FROM OCR: FUTO draws them without accessibility nodes (and its key tree is stale after a page change, so the page is found from a screenshot and the symbols page uses measured key positions). The strip of every state was saved as a picture and read afterwards by two OCR engines (RapidOCR ONNX models, Tesseract 5.3.4) that vote, a check against a word list (the words of the other keyboards' strips and of the texts), a height rule for capitals (capital 33-34 px, lower case 25 px) and 'a lone stroke is I, with a dot i'. ACCURACY, CHECKED BY EYE, IN ORDER: (1) first version, RapidOCR alone with Tesseract for single letters: 5 of the first 50 pictures of a random sample had a misread word (10%); stopped, voting added. (2) Second version (two engines vote, word list): random sample of 160 strip pictures (seed 7777): 2 with a misread word (1.25%), both 'so' read as 'SO'. (3) The two engines disagreed on 561 of the 9,859 different slot pictures (5.7%); all 561 were looked at and 55 wrong readings were corrected by hand (evals/android/ocr/fu_corrections.json); the capital-height rule was added. (4) Final version, a new random sample of 160 strip pictures (seed 99): 0 with a misread word (rule of three: under 1.9% with 95% confidence). (5) The later screenshot check found one lower-case letter read as a capital; a single-letter height rule was added and the 11 slots it changed were checked by eye. NOT CHECKED: slots on which both engines agreed, beyond the 160 pictures; long words that fill the slot (467 of the 9,859 slot pictures, 4.7%, touch the picture's edge) may be cut short. Read FUTO's numbers as right to within about 2%. The stability wait was 300 ms (a change of the strip's pixels). auto_space: tapping a suggestion puts in the word and a space at once. 20 states checked by eye against screenshots: all agree. typed exactly: 120 texts, errors: 0. run stats: {"fu_en": {"typed": 70, "errors": 0, "taps": 7698, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 3922, "key_event_at": []}}

#### Gboard (Android)

Google's keyboard, as it comes in Google's Android 17 emulator image (Google Play image), typed by an instrumentation test that taps the keyboard's own keys; the strip is read through the accessibility service after its cache is cleared. Nine languages (the keyboard's own layout and dictionary of each, added without an account); network off while the texts were typed.

- Record: `runs/gboard/2026-11-30.jsonl.gz`: 280 texts, 31241 states, 30155 with something shown
- Version: 17.2.2.895242737-preload-x86_64 (versionCode 175753756)
- Device: Android emulator (Pixel 6 profile, 1080x2400 at 420 dpi, 4 cores, 4 GB, KVM, swiftshader_indirect), headless, in Docker; Android 17 (API 37), google/sdk_gphone64_x86_64/emu64xa:17/CE2A.260420.051.A2/16418371:user/release-keys
- Run: 2026-11-30; `auto_space` True; read after 200 ms
- Settings: auto-correction off; auto-capitalisation off; double-space full stop off; automatic space after punctuation off (as shipped); key sound off (as shipped); key pop-up off; dedicated emoji key off; emoji fast-access row off; emoji in the symbols keyboard off; text-to-emoji off; GIF category suggestions off; emoji and sticker suggestions on the strip off; stickers and explore on emoji-key tap off; clipboard suggestions (copied text, addresses) off; saving screenshots in the clipboard off; contact suggestions off (as shipped); multilingual typing off in every language; suggestion strip, word suggestions and next-word suggestions on; learning off (the test field sets IME_FLAG_NO_PERSONALIZED_LEARNING: Gboard shows its incognito icon); no inline suggestions (smart compose) appear in the test field, so no gboard-inline system
- What it shows: A strip of three: the middle suggestion is the likeliest (listed first), then left, then right; the typed word that Gboard shows on its left is left out. A tap on a suggestion puts in the word and a space (`auto_space`).
- Notes: Gboard 17.2.2.895242737-preload-x86_64 (versionCode 175753756) as it comes in Google's emulator image system-images;android-37.0;google_apis_playstore;x86_64 (Android 17 / API 37.0, the newest stable Android with a Play image). On first start and when languages were added it fetched, without an account, from www.gstatic.com: the English next-word model (tflite-nwp zips, two versions of about 2 MB), spell-check packs for en, es, fr, pt (13-14 MB each), emoji, expression and concept models, language-id models, emoticon descriptions, dynamic art (45 different URLs; the keyboard's word lists are in the image itself). Network was switched off (airplane mode) while the texts were typed. Languages: English (US) QWERTY; Espanol (Latinoamerica) QWERTY (N); Deutsch (Deutschland) QWERTZ; Francais (France) AZERTY; Portugues (Brasil); Italiano (Italia); Greek (Ellada); Polski (Polska); Turkce (Kibris) Turkce-Q (the Turkish layout offered by the picker is the Cyprus one). Each language was added alone and selected through the system's keyboard switcher. Accented letters were typed with a long press and a touch on the popup key, Turkish accent keys directly. Strip read from the accessibility tree after clearing the accessibility cache (without it the left and right items are stale: found by comparing with screenshots); 20 English states checked by eye against screenshots, all agree. The stability wait was 200 ms. auto_space: tapping a suggestion puts in the word and a space at once (next-word suggestions too). typed exactly: 280 texts, errors: 0. run stats: {"gb_en": {"typed": 120, "errors": 0, "taps": 12045, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 3584, "key_event_at": []}, "gb_es": {"typed": 20, "errors": 0, "taps": 2667, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 836, "key_event_at": []}, "gb_de": {"typed": 20, "errors": 0, "taps": 2579, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 794, "key_event_at": []}, "gb_fr": {"typed": 20, "errors": 0, "taps": 2743, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 913, "key_event_at": []}, "gb_pt": {"typed": 20, "errors": 0, "taps": 2469, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 839, "key_event_at": []}, "gb_it": {"typed": 20, "errors": 0, "taps": 2558, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 785, "key_event_at": []}, "gb_el": {"typed": 20, "errors": 0, "taps": 2563, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 1064, "key_event_at": []}, "gb_pl": {"typed": 20, "errors": 0, "taps": 2454, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 881, "key_event_at": []}, "gb_tr": {"typed": 20, "errors": 0, "taps": 2193, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 665, "key_event_at": []}}

#### HeliBoard (Android)

HeliBoard 4.2 (AOSP's engine with its bundled English dictionary), release APK from the project, on the AOSP Android 17 image. English only.

- Record: `runs/heliboard/2026-11-30.jsonl`: 120 texts, 11607 states, 11124 with something shown
- Version: 4.2 (versionCode 4201)
- Device: Android emulator (Pixel 6 profile, 1080x2400 at 420 dpi, 4 cores, 4 GB, KVM, swiftshader_indirect), headless, in Docker; Android 17 (API 37), Android/sdk_phone64_x86_64/emu64x:17/CE2A.260420.051.A3/16571990:userdebug/test-keys
- Run: 2026-11-30; `auto_space` True; read after 200 ms
- Settings: auto-correction off; auto-capitalisation off; double-space full stop off; automatic space after punctuation off; personalised suggestions (learning) off; clipboard suggestions off; emoji suggestions off; inline emoji search off; contact and app name look-up off (as shipped); writing to the personal dictionary off (as shipped); correction suggestions on; next-word suggestions on; offensive-word block on (as shipped); the test field sets IME_FLAG_NO_PERSONALIZED_LEARNING
- What it shows: A strip of three, the best in the middle; the space after a taken word is put in with the next letter (a pending space), which is `auto_space` for the score.
- Notes: HeliBoard 4.2 release APK from github.com/HeliBorg/HeliBoard (HeliBoard_4.2-release.apk, sha256 69b2b2fb349934371b1ed2d3569541cc0bda987f8aaf5eb5f5b157961f76de86), installed with adb on the AOSP Android 17 image (default, no Google apps); its bundled English (US) main dictionary (assets/dicts/main_en-US.dict), nothing downloaded; network off (airplane mode). English only. Strip read from the accessibility tree after clearing the accessibility cache; 20 states checked by eye against screenshots, all agree. The stability wait was 200 ms. auto_space: after a tapped suggestion the space is put in with the next letter typed ('I think' then x gives 'I think x'; a space is pending). typed exactly: 120 texts, errors: 0. run stats: {"hb_en": {"typed": 120, "errors": 0, "taps": 12067, "key_event_chars": 0, "retapped": 0, "timeouts": 0, "seconds": 4404, "key_event_at": []}}

### iPhone and macOS

#### iPhone inline predictions (grey text, iOS simulator; English only)

The grey text of the iPhone keyboard's inline predictions in a UITextView (iOS 26.5 simulator), English texts only (119 of the 120; one text could not be typed and is left out for every system). One suggestion at most; much less often than the bar. Space takes the grey text in (and in one text a quotation mark did).

- Record: `runs/ios-inline/2026-12-01.jsonl`: 119 texts, 11507 states, 2210 with something shown; 1 text(s) could not be typed (left out for every system)
- Version: iOS 26.5 simulator, Xcode 26.6 Build version
- Device: iPhone 17 (Simulator, GitHub-hosted macOS runner); iOS 26.5
- Run: 2026-12-01; `auto_space` True; read after 150 ms
- Settings: grey_text: what follows the caret in the box after every change: UITextView.inlinePredictionType = .yes, the switch Show Predictions Inline on (KeyboardInlinePrediction, KeyboardInlineCompletion); keyboards: en_US QWERTY; languages: {'en': 'en_US'}; off: ['auto-correction', 'auto-capitalisation', 'full stop shortcut', 'smart punctuation', 'check spelling']; on: ['predictive text (KeyboardPrediction)', 'inline predictions']; typing: touches on the keys of the software keyboard, one character at a time (the same typist as ios-quicktype)
- What it shows: One grey suggestion: the typed part of the word plus the grey text.
- Notes: s holds the grey text as the text it would leave in the box in place of the word being typed: the typed part of the word and the grey text after it, the whole phrase when there are several words (`has been`); one suggestion at most. Only English was run (whether the simulator offers grey text in the other languages was not tried). Texts that could not be typed exactly are error lines (in one, a quotation mark typed after a space took the grey text in first). Each text starts in a fresh launch of the app and a reset of the keyboard, as for ios-quicktype.

#### iPhone keyboard, the QuickType bar (iOS simulator)

The suggestion bar of the iPhone keyboard in the iOS 26.5 simulator (iPhone 17) on a GitHub macOS runner, typed by UI tests that touch the software keyboard's keys; no Apple ID, no device. The language data in the simulator covers some languages only: Turkish shows only a quoted copy of what is typed, Greek words in 63% of the states. Nothing learnt: the keyboard process is restarted and its files removed before every text.

- Record: `runs/ios-quicktype/2026-11-30.jsonl`: 280 texts, 31241 states, 25503 with something shown
- Version: iOS 26.5 simulator, Xcode 26.6 Build version
- Device: iPhone 17 (Simulator, GitHub-hosted macOS runner); iOS 26.5
- Run: 2026-11-30; `auto_space` True; read after 150 ms
- Settings: bar: QuickType, the element `Typing Predictions` of the keyboard (accessibility tree), read before every character; keyboards: one keyboard enabled per run: en_US QWERTY; es_ES QWERTY-Spanish; de_DE QWERTZ; fr_FR AZERTY; pt_BR QWERTY-Portuguese; it_IT QWERTY-Italian; el_GR Greek; pl_PL QWERTY-Polish; tr_TR Turkish-Q (AppleKeyboards of the simulator, AppleLanguages and AppleLocale set to the language); off: ['auto-correction', 'auto-capitalisation', 'full stop shortcut', 'smart punctuation', 'check spelling', 'inline predictions']; on: ['predictive text (KeyboardPrediction)']; typing: touches on the keys of the software keyboard (hardware keyboard off), one character at a time; shift for capitals; a layer switch for digits and punctuation
- What it shows: A strip of three: the middle first, then left, then right; a quoted copy of the typed word and emoji are left out. With auto-capitalisation off (as the SPEC asks) the bar of an empty box is empty.
- Notes: Items of the bar: the one in the middle first, then left, then right; the quoted copy of the typed word and emoji are left out. 'ms' of a state: from the end of the touch to the last change of the bar. Each text starts in a fresh launch of the app and an emptied Library/Keyboard of the simulator; see evals/apple/README.md for what was checked about learning.

#### macOS text candidates (NSSpellChecker.requestCandidates)

The candidates macOS gives for text being typed (`NSSpellChecker.requestCandidates` with correction, replacement and reference types), the first three, language set per text. For Greek and Polish the call returns nothing at all.

- Record: `runs/macos-candidates/2026-11-30.jsonl`: 280 texts, 31241 states, 22952 with something shown
- Version: macOS 26.7.2 (25G332)
- Device: GitHub-hosted macOS runner, arm64; macOS 26.7.2 (25G332)
- Run: 2026-11-30T11:42:32Z; `auto_space` True; read after 0 ms
- Settings: api: NSSpellChecker.requestCandidates(forSelectedRange:in:types:options:inSpellDocumentWithTag:completionHandler:), types correction|replacement|reference, option orthography; first 3 replacement strings (their trailing space dropped; copies of the typed word and non-words left out); languages: {'de': 'de', 'el': 'el', 'en': 'en', 'es': 'es', 'fr': 'fr', 'it': 'it', 'pl': 'pl', 'pt': 'pt_BR', 'tr': 'tr'}; partial_word: trailing run of letters, digits and apostrophes; spell_document_tag: fresh, one for the run; text_before_caret_only: True
- What it shows: Words with a space after them (`auto_space` true).
- Notes: Direct NSSpellChecker calls, no window, nothing learnt (a fresh tag, no user dictionary entries).

#### macOS word completions (NSSpellChecker.completions)

The list of F5 / Esc completions of macOS 26.7.2, from `NSSpellChecker.completions(forPartialWordRange:…)` for the text before the caret, the first three, language set per text. A program calling the system's own API, not a typed keyboard.

- Record: `runs/macos-completions/2026-11-30.jsonl`: 280 texts, 31241 states, 26221 with something shown
- Version: macOS 26.7.2 (25G332)
- Device: GitHub-hosted macOS runner, arm64; macOS 26.7.2 (25G332)
- Run: 2026-11-30T11:42:32Z; `auto_space` False; read after 0 ms
- Settings: api: NSSpellChecker.completions(forPartialWordRange:in:language:inSpellDocumentWithTag:), first 3; languages: {'de': 'de', 'el': 'el', 'en': 'en', 'es': 'es', 'fr': 'fr', 'it': 'it', 'pl': 'pl', 'pt': 'pt_BR', 'tr': 'tr'}; partial_word: trailing run of letters, digits and apostrophes; spell_document_tag: fresh, one for the run; text_before_caret_only: True
- What it shows: A list of words (the first three are used); no space after a taken word is added by itself in this API (`auto_space` false).
- Notes: Direct NSSpellChecker calls, no window, nothing learnt (a fresh tag, no user dictionary entries).

### Windows

#### Microsoft Edge text prediction (grey text, read by OCR)

The grey text of Edge's text prediction in a plain textarea (Edge 158 on Windows Server 2025, a fresh profile, no account), typed with SendInput; a picture is taken 1 s after each key and the grey text read by OCR (0.6% of 158 checked crops misread; 36 places with unreadable grey text are recorded as nothing shown). In practice it predicts in English only (2,113 of 11,607 English places; 0 to 37 of 2,400 to 2,700 in each other language).

- Record: `runs/edge-text-prediction/2026-11-30-windows-2025.jsonl`: 280 texts, 31241 states, 2248 with something shown
- Version: Microsoft Edge 158.0.4370.33
- Device: win25-vs2026 20261123.321.1; Windows Server 2025 Datacenter 24H2 build 26100.33828 (AMD64)
- Run: 2026-11-30; `auto_space` False; read after 1000 ms
- Settings: Edge as it comes (no policy, a fresh profile, no account, no sync, no flags): the grey text of its text prediction in a plain textarea, typed with SendInput as a person types (nothing pressed but the letters); 1 s after each key a picture of the box is taken, and what is grey in it is read with Windows' own OCR
- What it shows: One grey suggestion after the caret.
- Notes: 36 places had grey text in the picture that OCR could not read (recorded as nothing shown); records also hold "grey" (the number of grey pixels right of the typed text); reading by OCR: 1 of 158 random crops looked at by hand (96 of them not English) had a word misread (0.6 %), see evals/windows/NOTES.md

#### Windows 11 suggestion strip for the physical keyboard (approximate)

**Approximate:** the strip is read from pictures by OCR: 3.1% of 320 checked crops had a word misread or missing, and 199 places showed a strip cut by the picture that could not be read (recorded as nothing shown).

The strip of 'Show text suggestions when typing on the physical keyboard' (Windows 11 Enterprise 25H2 ARM, TextInputHost), typed with SendInput into Notepad. English only; the strip is drawn as a picture, so its candidates are read by Windows' own OCR.

- Record: `runs/windows-hardware-keyboard/2026-11-30-windows-11-arm.jsonl`: 120 texts, 11607 states, 10757 with something shown
- Version: TextInputHost 2609.28000.0.0
- Device: win11-vs2026-arm64 20261123.225.2; Windows 11 Enterprise 25H2 build 26200.9974 (ARM64) (the registry names it Windows 10; the build is Windows 11 25H2)
- Run: 2026-11-30; `auto_space` True; read after 700 ms
- Settings: Settings > Time & language > Typing: 'Show text suggestions when typing on the physical keyboard' on; autocorrect, highlighting of misspelled words, capitalising of sentences, the full stop after two spaces, multilingual suggestions off; typing insights and personalisation off; typed with SendInput into Notepad
- What it shows: A strip of three candidates, the left slot the first suggestion; a candidate can be a phrase; taking one puts a space after it (measured).
- Notes: reading by OCR is approximate: 10 of 320 random crops looked at by hand had a word misread or missing (3.1 %; 11.3 % with the first reader), see evals/windows/NOTES.md; auto_space measured: taking the first candidate (Up arrow, Enter; or a click) puts a space after the word (evals/windows/check/autospace.json); 199 places showed a strip that was cut by the edge of the picture and could not be read (recorded as nothing shown); the strip is read from pictures with OCR; candidates are left to right as shown (the left slot is the strip's first suggestion, the one Windows takes), the typed word (which the strip shows in the middle) left out; a candidate can be a phrase ("need to"); the text is typed on the 13th line of Notepad (12 empty lines before it) zoomed out to avoid wrapping; a lost key is pressed again

#### Windows text prediction (TextPredictionGenerator)

`Windows.Data.Text.TextPredictionGenerator`, the API behind the touch keyboard's suggestion strip, asked with the partial word and up to four previous words for three candidates (or the next-word call where nothing of a word is typed), on GitHub's Windows Server 2025 (the Windows 11 ARM run has the same records). Nine languages. Not a typed keyboard: the API is called directly.

- Record: `runs/windows-text-prediction/2026-11-30-windows-2025.jsonl`: 280 texts, 31241 states, 25983 with something shown
- Version: msTextPrediction.dll 10.0.26100.5074 (WinBuild.160101.0800)
- Device: win25-vs2026 20261123.321.1; Windows Server 2025 Datacenter 24H2 build 26100.33828
- Run: 2026-11-30; `auto_space` True; read after 0 ms
- Settings: Windows.Data.Text.TextPredictionGenerator (the API of the touch keyboard's suggestion strip), asked with GetCandidatesAsync(partial word, 3, Predictions, previous words of the sentence, at most 4) and, where nothing of a word is typed, GetNextWordCandidatesAsync(3, previous words); no learning (the API has none and the person's typing is never given to Windows)
- What it shows: Up to three candidates; `auto_space` true is the strip's behaviour (not measured for the API).
- Notes: every call asks for 3; the typed word itself is left out of s; the other languages needed Install-Language and the language in the user language list (the language feature alone gave empty lists)

### Linux

#### ibus-typing-booster (Linux, IBus)

A completion input method for IBus (Debian's package). Its candidates come from the hunspell dictionary of the language and from what the person has typed before; nothing had been typed before here (an empty user database), so they are dictionary words and spelling corrections of the typed letters. It does not predict the next word from a dictionary: with nothing typed of the word the table is empty.

- Record: `runs/ibus-typing-booster/2026-11-30.jsonl`: 280 texts, 31241 states, 25788 with something shown
- Version: hunspell-de-de 20161207-15; hunspell-de-de-frami ; hunspell-dictionary ; hunspell-dictionary-de ; hunspell-dictionary-el ; hunspell-dictionary-en ; hunspell-dictionary-en-us ; hunspell-dictionary-es ; hunspell-dictionary-fr ; hunspell-dictionary-it ; hunspell-dictionary-pl ; hunspell-dictionary-pt-br ; hunspell-dictionary-pt-pt ; hunspell-dictionary-tr ; hunspell-el 1:25.2.3-1; hunspell-en-us 1:2020.12.07-4; hunspell-es 1:25.2.3-1; hunspell-fr 1:7.0-3; hunspell-fr-classical 1:7.0-3; hunspell-fr-comprehensive ; hunspell-fr-modern ; hunspell-fr-revised ; hunspell-it 1:25.2.3-1; hunspell-pl 1:25.2.3-1; hunspell-pt-br 1:25.2.3-1; hunspell-pt-pt 1:25.2.3-1; hunspell-tr 1:25.2.3-1; ibus 1.5.32-2; ibus-typing-booster 2.27.46-1; python3-gi 3.50.0-4+b1; (Debian 13 trixie, apt)
- Device: docker debian:trixie; Debian GNU/Linux 13 (trixie) in a container on 6.8.0-147-generic
- Run: 2026-11-30; `auto_space` True; read after 200 ms
- Settings: how: TypingBoosterEngine (hunspell_table.py) in its unit-test mode, keys by do_process_key_event, candidates from its lookup table; suggestions: the first page of the lookup table (6), in table order, when the table is shown; the typed word itself left out; dictionary: the text's language: en=en_US, es=es_ES, de=de_DE, fr=fr_FR, pt=pt_BR, it=it_IT, el=el_GR, pl=pl_PL, tr=tr_TR; changed: auto-capitalisation off, emoji predictions off, off the record (nothing learnt, empty user database); all else as shipped (minimum 1 letter before candidates, candidate delay 200 ms, inline completion off, add space on commit on, no candidate auto-selected); take: F1..F6 (or the digit) takes a candidate: it is put in and a space is added (auto_space)
- What it shows: A lookup table of six candidates (first page) when at least one letter of the word is typed; a candidate is taken with F1 to F6 (or its digit), which puts a space after it.
- Notes: `ms` is the time of do_process_key_event for the key that made the state (the candidates are made inside it in unit-test mode); the display of the lookup table is not included. The shipped setting delays the table by 200 ms (`candidatesdelaymilliseconds`); in the engine's unit-test mode the candidates are made at once, and the states are read without that delay (`wait_ms` 200 says where a person's would be).

#### Presage (Linux, library and tools)

A predictive text platform (libpresage, Debian's package, version in the header) with n-gram databases of English, Spanish and Italian, a recency predictor and abbreviation expansion. Used by Linux front ends and on-screen keyboards; here through its own C++ API as `presage_demo` uses it. For the other languages it has no database and shows nothing.

- Record: `runs/presage/2026-11-30.jsonl`: 280 texts, 31241 states, 11435 with something shown
- Version: libpresage-data 0.9.1-2.6+deb13u1; libpresage1v5 0.9.1-2.6+deb13u1; presage 0.9.1-2.6+deb13u1 (Debian 13 trixie, apt)
- Device: docker debian:trixie; Debian GNU/Linux 13 (trixie) in a container on 6.8.0-147-generic
- Run: 2026-11-30; `auto_space` True; read after 0 ms
- Settings: api: libpresage C++ API (Presage::predict, Presage::completion), driven by drive_presage.cpp; 6 suggestions in the order returned; config: /etc/presage.xml of the Debian package: predictors DefaultAbbreviationExpansionPredictor, DefaultSmoothedNgramPredictor, UserSmoothedNgramPredictor, DefaultRecencyPredictor; ONLINE_LEARNING changed to no; HOME is an empty scratch folder (no user database); databases: /usr/share/presage/database_{en,es,it}.db for the text's language; other languages: nothing shown (no database); learning: off; new_engine_per_text: True
- What it shows: Six suggestions: the completion of the word being typed, or the next word after a space. Its completions end with a space of its own.
- Notes: A suggestion is the typed beginning of the word + Presage's completion of the prediction (case of what was typed kept). Suggestions equal to what is typed are left out. Time: predict() + completion() inside the program, not a key to the screen. The completion Presage gives ends with a space of its own: it is taken off the suggestion and `auto_space` is true.

## What was not measured

**All platforms**
- What a person sees on screen, how long the suggestion takes to appear from the key press on a phone or in a graphical program, and how a suggestion is read: only the time of the program's own answer (in ms) is given where it could be measured, and it is not the time from the key to the screen.
- Slips and corrections: a person's mistakes, the keyboard's correction of a typed word and its autocorrect were turned off; every text is typed exactly as it stands.
- The same texts in every language for every program: a program that has no dictionary or database of a language shows nothing in it (Presage: only English, Spanish and Italian), which is what a person would see.
- Grayling's `→` (the word and the next one together) is not used; its fix of a word typed wrong is turned off; it was not given the text of the conversation or the document around the text (none of them is there in a plain box).
- Programs that need an account, a network or the person's history (cloud suggestions, a keyboard's personal dictionary, an assistant's writing suggestions) were not measured; nor were programs that learn only from the person, because nothing had been learnt.

**Android**
- SwiftKey and Samsung's keyboard: they could not be had from their makers without an account or a shop.
- HeliBoard, FUTO and the AOSP keyboard in languages other than English were not run (the SPEC's English); Gboard was run in all nine.
- The speed of a phone: the emulator is slower than a phone (software graphics, four cores shared with other jobs), and FUTO's time includes a screenshot per read; none is reported here.
- FUTO's strip is read by OCR (right to within about 2%): approximate.

**iPhone and macOS**
- A real iPhone: the iPhone keyboard is the iOS simulator's (iOS 26.5, iPhone 17), whose language data covers some languages only (Turkish shows almost nothing, Greek in 63% of the states).
- macOS inline predictions (grey text): not available on GitHub's macOS runner (no grey text appeared in an NSTextView, and no typing model is in the image), so no record. iOS inline predictions were recorded in English only; whether the simulator shows grey text in other languages was not tried.
- The macOS keyboard's own strip and Apple Intelligence writing tools: the two macOS records call the system's spell checker APIs, which is what a program offering completions gets, not a typed keyboard; `candidates` returns nothing for Greek and Polish.
- With auto-capitalisation off (as the SPEC asks) the bar of an empty box is empty: no state at n = 0 has a suggestion on the iPhone.

**Windows**
- Windows Server 2022: the prediction API answers every call with an empty list and no strip comes up: nothing recorded.
- The hardware keyboard's strip on Windows Server 2025 (no TextInputHost) and in languages other than English: the strip was driven on Windows 11 ARM in English only; the API was driven in all nine languages.
- The strip's candidates (OCR, 3.1% of crops misread) and Edge's grey text (OCR, 0.6%) are read from pictures: approximate.
- Speed: not measured (the strip and Edge need the SPEC's 700 ms and 1 s waits; the API answers in about 1 ms a call).
- Word and Outlook: not on the runners.

**Linux**
- LibreOffice Writer's word completion: it suggests words it has collected from the open document only (its own word list is learnt from the text), so with an empty document it offers nothing: left out.
- fcitx5's keyboard hint: its suggestions come from the spell checker (enchant) through the spell module of a running fcitx5 inside a graphical session, with no entry point for a script; it was not driven here.

## Where the comparison is unfair
- Phones' keyboards are made for thumbs and slips; they learn from their person, and so does Grayling, but nothing had been learnt: the numbers are those of a person with a new keyboard, not of one who has used it for months.
- Suggestions on a strip are three; grey text is one. The tables give both the first suggestion alone and the first three, and Grayling has one in both.
- Grayling's larger model needs a computer's memory (about 1 GB beside the small model's 150 MB) and its time is a computer's, not a phone's; the small model alone is given on its own.
- A keyboard always shows something; Grayling shows only when it is sure enough, so its "right@1" is of what it shows, and it has three rows (as it comes, Surer, always) that trade what is shown for how often it is right.
- The best case for the others: the dictionary of each text's language was set for ibus-typing-booster and the database for Presage. Neither is asked to find out the language, which Grayling does by itself.
- A person who "knows what they want to type and takes a suggestion as soon as it is right" is an upper bound: it ignores the time of reading three suggestions. Keys saved are not time saved.
- The texts are the same for every program but are short (40 to 140 characters), with no earlier text and, for the sentences, no topic: the numbers are of the first sentence of a message to a person's assistant and of Wikinews, Wikivoyage and Wikibooks sentences; the program that has seen a lot of such text has the advantage.
- The computer was shared with other jobs while the runs were made, so times are noisier than on a quiet one.
- Where a record comes from a simulator or an emulator (Android, the iPhone simulator) or from an API called directly (Windows text prediction, the two macOS APIs), it is what that software shows, not necessarily what a phone or a computer in a person's hand shows; the Windows strip and FUTO are read from pictures and are approximate.
- Each platform ran on a different machine and day, with its own wait before a state is read (`wait_ms` in each header: 0 to 1000 ms), so no time is compared across platforms.

## How it is scored

evals/SPEC.md has the definitions. A suggestion is right at n characters when putting it in place of the word being typed gives the text up to a boundary (no letter or digit follows); one that would change a letter already typed is wrong. A person who knows what to type takes a suggestion that adds two characters or more as soon as it is right, for one key; where the program puts in a space by itself (`auto_space`) and the text goes on with a space, that space is free; saved = 1 - keys / characters. For Grayling the keys are those of the Tab key as the app handles it (evals/score.py `walk_tab`): the word, and a second Tab for the next word when it was shown and is right. The bounds (Trnka and McCoy, 2008) are a program that completes every word right after its first letter and one that predicts every word before it is typed, with one key each.
