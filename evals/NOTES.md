# Notes and open questions

## Open questions (nothing here blocked the work; the choice made is stated)

1. **Raw runs in git.** Grayling's runs hold the answers at four precisions for every n (18 and 21 MB as text), so they are committed gzipped
   (`runs/grayling*/2026-12-01.jsonl.gz`, 1.4 MB each) and `score.py` reads `.jsonl` and `.jsonl.gz` (a folder's newest file). The Linux runs
   are plain. Or should the runs stay out of git?
2. **The next word in the "always" row.** The engine works out the next word only when the word clears the threshold of precision 0.2 (the
   lowest it has: a precision below 0.2 is the same as 0.2), so where the word is below it there is no next word to show even when every guess
   is shown. "Always" therefore shows the word everywhere and the next word only where the engine made one. A request that would make the
   next word everywhere needs a change in the engine.
3. **Spanish questions** that begin with `¿`, and sentences with other punctuation than the SPEC's list (en dashes, guillemets), do not pass the
   filter; Spanish therefore has fewer questions than it would. The SPEC's list was kept as it is.

## Choices where the SPEC leaves room

- **Texts.** Order by SHA-256 of the message id (messages) or of the sentence (FLORES), filter, first 60 or 20, no text twice. A text over
  140 characters is cut at the last word that fits and the punctuation that is not a full stop, question mark or exclamation mark is taken
  off its end, so many of them end in the middle of a sentence (the messages have no final full stop in any case). Brackets and quotes must be
  paired; a letter glued to a digit is "code" and out. `data/README.md` has the rest.
- **The word being typed** is the last run of letters and digits with `'` and `-` inside it or at its end (`cur_word`); a suggestion
  is read as the text that stands in its place. Grayling's `word` is what to add, so its suggestion is that word's beginning plus `word` (or plus
  `next` when the word is whole and only the next word is shown).
- **The person takes** a suggestion that adds two characters or more as soon as it is right; of several that are right at once, the one
  that adds most. "Adds" does not count the free space after it (`auto_space`). A suggestion that adds one character is right (it counts in
  `right@1`) but is not taken.
- **Moments** for `right@1` and `shown` are the places the walk of the person stands on (every n they type through, and the n where they
  take a suggestion), so what is skipped by taking a suggestion is not counted.
- **Grayling's saved@1 and saved@3** are the same number: the Tab walk of `walk_tab`. The first suggestion alone (without the second Tab) is
  `saved_word_only` in `results.json`. `right@1`, `shown` and `first@k` are of the first suggestion alone.
- **Bounds** are given with and without the free space; the SPEC says "one key each".

## Putting the platforms together (score.py)

- The runs of Android, iPhone and macOS, Windows and Linux are read as they are (`runs/<system>/`, the newest file of each folder; `raw/` folders
  and `evals/<platform>/` hold what each platform adds). A system has every text of a set and language or none (an English-only keyboard has
  no number for the 8 other languages: n/a); a group it has in part is a problem.
- **One text is left out for every system**, as SPEC.md says: `eng_Latn-devtest-48` (`ios-inline` could not type it), so English sentences are
  59 texts (6,646 characters) in every table, and the numbers of the other systems differ a little from those of 60 texts (Grayling's
  English-sentence saved@1 20.0% became 20.1%).
- `windows-text-prediction` has two files (Windows Server 2025 and Windows 11 ARM) whose records are identical; the newest by name is read
  (windows-2025). The headers of the first Grayling runs (0.1.0, 30 November) named the model `grayling-49m` (the Hugging Face repository was renamed; same
  revision); those runs were replaced on 1 December by runs of the final engine (see "Grayling's runs" below).
- The totals each run file holds (texts, states, states with something shown) are in `results.json` (`systems.<name>.totals`) and agree with
  the notes of every platform: iPhone bar 25,503 of 31,241 states, completions 26,221, candidates 22,952, inline 2,210 of 11,507 (119 texts, one
  error line), Edge 2,248 places with grey text, the Windows strip and the three English-only keyboards 11,607 states each, 280 texts and
  31,241 states for the rest.

## What was odd

- **"Always" does not show everywhere.** It shows every guess the engine made; where the engine returned nothing at all (no word and no next
  word: 8% of the moments in the 8 other languages with both models, 3% in English messages) there is nothing to show.
- **Both models beat the small one in the 8 other languages** (22.9% against 11.3% saved) and in English messages (28.8% against 22.8%), but not in
  English sentences (20.1% against 19.8%, difference +0.3 [0.0, +0.8]).
- **ibus-typing-booster's first@k is near 0 for k < 3**: with no frequencies it lists the typed letters and short dictionary words first.
- **Threads.** The first scoring run let numpy's matrix products use every core (2.5 CPU minutes in 8 s); `score.py` now sets 4 threads.

- **The precision changes more than the threshold.** Asking for 0.5 gives a different confidence than asking for 0.2 for the same text
  (the word's probability over its spellings is worked out with a budget that depends on the precision; I saw 0.34 at 0.2 and 0.80 at 0.5 for
  the same word), and the next word is worked out only when the word clears the threshold. So every n is asked at all four precisions and each
  answer is kept (`p`), instead of one answer and the thresholds of a table. This is also why Grayling's runs take four times longer.
- **n = 0** (an empty box): the engine answers with a full stop of confidence 0.01 (not shown).
- **Typing through the grey word** (the apps do not ask again while what is typed is what the grey text shows) is not simulated: every n is a
  fresh answer. The two differ only after a person has typed through a suggestion that was right and was not taken (adds one character or less).
- **ibus-typing-booster** lists the typed letters themselves first, hunspell's spelling suggestions (`err or`, `err-or`) and dictionary words
  shortest first, then alphabetical: with an empty user database it has no frequencies. It never offers the next word (the table is empty with
  nothing typed). It adds a space after a candidate whatever follows, which is `auto_space` here. All 280 texts were typed exactly (the box was
  the typed text at every n).
- **Presage** is lowercase only (the context tracker is), so the capital letters of a text are kept by this driver's rule (typed beginning
  + completion) and strictly "right" only where the prediction would have been the same word; its small English corpus database (about
  3800 counts for "the") means short, common words. 289 records have a broken character: the Spanish and Italian databases hold words in
  Latin-1 (`perché` is stored as bytes that are not UTF-8). Presage shows nothing in the languages it has no database for (5 of the 9).
- **A shared computer.** Other jobs ran at the same time (load average 20 to 35 on 32 cores, an Android emulator, indexing); times are
  noisier than on a quiet computer, and Grayling's CPU time was shared with the Docker runs of the Linux programs for part of the small
  model's run.
- **Not done.** fcitx5's keyboard hint (no entry point for a script outside a graphical session); LibreOffice Writer (learnt from the document
  only). Both are named in `about.json`.

## Grayling's runs, replaced on 1 December

The first Grayling runs (30 November, version 0.1.0, no word list) are not in the folder any more (they are in the history of the branch). The
both-models run was wrong: llama-server was down while the English sentences were typed, so the engine answered them with the small model
alone (plan `slm` for 99% of the English-sentence states and half of the messages'). The runs of `runs/grayling*/2026-12-01.jsonl.gz` are of the
final engine (`grayling` 0.1.6, `grayling-49m` db7f41395e51, the word list `words.bin` at bc27b489a638 on, Qwen3.5-0.8B-Base Q8_0, llama.cpp b12498),
made by `run_grayling.py` as before (the real program through its HTTP API, the 280 texts, all four precisions at every n, 8 threads, nice 10). In the
both-models run every state was answered by the language model (plan `mix` or `llm`) but 9 states in two Greek texts (`ell_Grek-devtest-270` n=29,
`ell_Grek-devtest-768` n=18 to 25), for which llama-server returns no probabilities and the engine falls back to the small model, as it always
did. The header line says the version, the settings and that the word list was on. The run took 70 minutes (both models) and 31 minutes (the small
model alone), as the engine keeps the rows of one key for the next: it took about 4 hours before (README.md of this folder said so).
