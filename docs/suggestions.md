# Word suggestions: how they are made

What the engine does, and why. It was first built as part of [Hydor](https://github.com/algoprog/hydor), in Python; the engine here is a
port that gives the same answers (engine.md). Both models read the same Qwen3.5 tokens.

## The model release (one folder, one Hugging Face repo)

The small model is [algoprog/grayling-49m](https://huggingface.co/algoprog/grayling-49m) ([docs/model.md](model.md) has the results and
the training); the language model is [Qwen3.5-0.8B-Base](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base), as the GGUF files of
[ggml-org/Qwen3.5-0.8B-Base-GGUF](https://huggingface.co/ggml-org/Qwen3.5-0.8B-Base-GGUF). Both are pinned to one revision
(crates/grayling-pins). The small model's release folder holds:

- `config.json`: `{"format": "hydor-suggest/1", "slm": {SLMConfig fields: arch, vocab, d, n_layers, ffn, heads,
  kv_heads, kernel, window, sandwich, qk_norm, rotary, rope_theta, max_len, norm_eps, emb_rank}, "specials": ["<unk>",
  "<bos>", "<eos>", "<agent>", "<user>", "<doc>"], "llm_vocab": <rows of Qwen3.5's output>, "max_ctx_tokens": 256,
  "llm": {"repo": "Qwen/Qwen3.5-0.8B-Base", "gguf_repo": "ggml-org/Qwen3.5-0.8B-Base-GGUF"}}`. The small model's ids
  are the specials (0–5), then every Qwen3.5 id shifted by 6.
- `model.safetensors`: the small model's weights, float32, the research model's state_dict names.
- `tokenizer.json`: Qwen3.5's tokenizer (Apache-2.0, its notice in the card); both models read the same ids.
- `gate.json`: the learned gate (research format: features, w, b, mu, sd), fitted on FLORES-200 dev with this model.
- `switch.json`: per language, `llm` or `mix`, chosen on FLORES-200 dev; `default`.
- `lid.json` + `lid.bin`: the language guess: per language (FLORES codes, as `switch.json`), log-probabilities of the
  tokens it uses most (from the pretraining text), and a floor; naive Bayes over the context's token ids.
- `calibration.json`: for each plan (`mix`, `llm`, `slm`), the confidence threshold θ that gives 30%, 40% and 50% of
  shown suggestions right in the research's real decoding (FLORES-200). The host's pin of the release
  (`crates/grayling-pins/src/lib.rs`) adds the thresholds for 20% (the app's More), 25%, 55% and 60%
  (the most an agent can set), measured the same way on the same events (the small model alone never reaches 60%: its
  60% is the lowest threshold where it is surest, about 56% right); the release's own points come first, so a release that lists them needs none.
- `replay/`: public pretraining text (FineWeb-2 and the OpenAssistant / Aya chats only), already tokenised
  (`replay.u32` little-endian token ids, `index.json` with the sequences' offsets, kinds and languages): personalising
  replays it 1:1 beside the person's text, or the other languages are forgotten.
- `README.md` (the card: what it is, data and licences, results, how Hydor uses it), `LICENSE`.


## What a suggestion does

1. **Split the text**: `R` = the word being typed with the whitespace before it (the research's `lead + word[:k]`:
   at a word boundary right after a space, `R` = that space); the context = everything before `R`, its last
   `typed words` (100) words. Chat: `agent_ctx` = the last 100 words of `reply`, `user_ctx` = "" (the typed text is the
   target's earlier part), as in the research's chat examples; `prev` (the person's previous message) goes in the
   session cache only. Doc: `doc_ctx` = the last 100 words of `doc` (the text before the caret's paragraph) and the
   paragraph's text before the word as the target's earlier part. Text: no context but the typed text. **A `reply` is read on every
   surface** (the desktop app sends the text shown before the box as `reply` wherever the box is): in a text, and in a document that has no
   `doc` of its own, it is the agent context in the chat form, `<bos> <agent> reply <user>` (the form the trainer learns a user line with a
   `reply` in), cut to the last `context_words` (100) words; a document that is given is read as before.
2. **Token ids**: the LLM reads `build_prefix(plain)` tokenised, then the target's earlier part tokenised on its own
   (as the research did); the small model reads `prefix_from_ids(surface, agent, user, doc)` then the same target
   ids shifted. Both kept from one request to the next: the small model's state is extended when the new context
   only adds tokens (else run again: it is about 300 tokens at most).
3. **The plan** (the distribution suggestions are decoded from):
   - `doc` → `llm` (Qwen3.5 alone; `slm` when the LLM is not running).
   - `chat` and `text` → `slm` when the LLM is not running; else the language guess on the context (posterior ≥ 0.9
     over at least 8 tokens, else no language) decides the small model and the plan together. The personal model is
     used where the guess is a language it was trained on with at least 2,000 of the person's own tokens
     (`PERSONAL_LANG_TOKENS`, from `meta.json`'s `languages`), and where no language was guessed: the plan is `mix`
     (personalisation is what helps there, and the switch would turn it off: it gives English, Greek and every major
     language to the LLM). Every other language keeps the published model (personalising costs the languages the person
     does not write in: in the simulation of 96 nights the loss on public text rose to 6.26 even after one run): with `switch` on the
     switch's choice (`llm`, Qwen3.5 alone, or `mix` with the published model), else `mix`. A document keeps `llm`
     (or `slm` without the LLM, then with the personal model when there is one).
   - Both small models are loaded when there is a personal one (`Slot` in `engine.py`: the model, its own incremental
     state and its gate; one ONNX graph, two weight sets); the answer says which one was used (`model`). A personal
     model that cannot be loaded leaves the published one alone (`personal_error` in the load answer).
   - `mix` = per step `λ·P_llm + (1 − λ)·P_slm` (λ is the LLM's weight, as in the research's gate), λ from the gate (the personal gate when personalisation made one,
     else the release's).
4. **The LLM's distribution**: llama-server's `/completion` with the prompt as token ids, `n_predict: 1`,
   `n_probs: k` (1000), `temperature: 0`, `cache_prompt: true`: the top k ids with their log-probabilities (about
   27 ms a step at 4 threads, Backspace included: the server keeps snapshots of the recurrent state). The rest of the
   mass, `r = 1 − Σ top-k`, is spread over the other ids in proportion to the small model's probabilities (plan
   `mix`; plan `llm`: a step whose allowed set has no id in the top k ends the suggestion with confidence 0). The gate's
   LLM features (entropy, top probability) come from the same sparse distribution.
5. **Decoding** (the research's, unchanged): greedy inside the allowed set of the typed bytes `R`, then unconstrained,
   until the word ends (the next arg max begins with whitespace or is end-of-text, or the token carries the whitespace)
   or 8 tokens; the confidence `conf` = the product of the renormalised step probabilities inside the allowed sets ×
   the mass of the word-ending tokens at the end. `word` = what it decoded past `R`'s typed letters. With `next` on and
   the word ended, the following word is decoded the same way with nothing typed: `next` (with its leading space) and
   `conf_next`. Session cache (with `cache` on, chat): `P = (1 − μ)·P_plan + μ·P_cache` as the research's E9.
6. **Showing**: `theta` = calibration.json's θ for the plan at the asked precision, with the pin's points added (between the
   listed precisions: linear); `show = conf ≥ theta`; `show_next = show and conf_next ≥ theta`.

A suggestion takes about 100–150 ms with the LLM at 4 threads; with the small model alone, median 20 ms and 90th percentile 53 ms at 4 threads
(32 and 80 ms at 1; PyTorch took 59 and 150 ms), a worker of about 610 MB (PyTorch: 905 MB) that is ready to answer in about 2 s. With a personal model both small models stay loaded (a second set of weights, 250 MB): the worker is then about 830 MB, as against about 575 MB with one.

## Finishing the word from a word list (`words.rs`)

The models have no dictionary: they find the words the typed letters allow by reading, and a rare word they have not read often is
never among them. A phone keyboard completes from a list of words with their frequencies, and its first suggestion climbs from about 30%
right to 60% once a letter or two are typed (the comparison in `evals/`); Grayling's stayed at about 30%. So the engine can be given a
list (`Engine::load_word_list`, `Engine.load(..., words=FILE)` in Python) and a request can ask for it (`words`). The host has the list
beside the small model (`words.bin`, fetched with it, the pin in `crates/grayling-pins`) and asks for it in every request that is not inside a
text, unless the request says `words: false`; the engine alone does nothing with a list unless the request asks.

1. **The lists** (`training/scripts/build_wordlist.py`): for each language the commonest words of the pretraining text, counted by their
   lower-case form with the casing seen most often, kept from a count that is the same for all languages, at most 150,000 a language, in one
   file of 23 MB for 183 languages (a language's words are sorted and front-coded, one byte of log-frequency each). It is made, not committed.
2. **The choice**: once `min_prefix` (2) letters of the word are typed, the `m` (20) commonest listed words that begin with them (without
   regard to case; the typed letters keep the person's case), and the word the models decoded, are weighed by `ln P(word) + lam * ln f(word)`
   (`lam` 0.25): P is the models' chance of the whole word after the context over all its spellings (`decode::spelled_many`, the search of
   `marginal` for words nobody decoded), and f is the word's share of the frequency of all listed words with these letters. The `weigh` (4)
   likeliest words by what the first row allows them at most are read, together: their rows are made in one batch (the small model reads its
   weights once for a few: 4 rows cost about what 2 do alone), and a word that cannot beat the decoded one is not read. Each word may follow
   `budget` (3) spellings beyond those already made, counted the same for every word whoever made a row first, so that the picks do not depend on
   the order. The language is the one guessed (else the likeliest, whatever its chance).
3. **The confidence stays the models'**: the chosen word's whole-word chance is `conf`, so the thresholds keep their meaning (the next word
   is decoded after the chosen word's likeliest spelling). Not used inside a text. A time guard (`cap_ms` 25 and `cap_ratio` 1: as long as the
   rest of the request took, at least 25 ms) stops reading words on a slow computer.
4. **Rows kept across keystrokes**: the rows after a path do not depend on the letters typed, so while the text before the word is the same
   (the next letter of the word) the small model keeps its steps (at most 24) and the engine the language model's answers (at most 64):
   the candidates of the next letter that were weighed already, and the rows the decoding of the word asks for, cost nothing. Exact (the answers
   are the same, place by place, with and without), and it halves the time of a suggestion with or without the list.

Settings (`WordsOptions`) were tuned on FLORES-200 dev and typed development messages only (280 texts, the comparison's counts and filter).
`lam` 0.5 and 1, `m` 10 and 50, `min_prefix` 1 and 3 differ by 1 point of keys saved at most. Against a budget of 8 (the first version's, on a third of the development texts) 3 loses 0.0 to 0.2 points of keys saved, 2 loses
0.1 to 0.5, 1 loses 0.2 to 0.8, and none 2.6 to 3.2. Tried and not kept: ranking the words by the small model alone when both models run (0.5 to 1 point of keys
saved lost for 8 to 17% of the time), an early exit when the decoded word is sure (nothing measurable), and concurrent requests to
llama-server with 2 or 4 slots (no change in the engine's time, 70 MB more memory a slot).

On the comparison's own texts (held out; keys saved at precision 0.2 with the space after Tab, messages / English sentences / the 8 other
languages; the same pipeline with and without the list; the language model answered in both-models runs):

| | without | with the list |
|---|---|---|
| small model alone | 29.4 / 25.3 / 15.1 | 34.2 / 30.9 / 20.2 |
| both models | 40.8 / 41.4 / 31.2 | 43.4 / 45.1 / 35.0 |

The differences are +4.8 / +5.6 / +5.2 and +2.7 / +3.7 / +3.8 points (95% intervals over texts, all above zero; at precision 0.5 +1.5 / +0.9 /
+0.7 and +1.2 / +1.1 / +1.0). `first@4` (the first suggestion right after four letters) goes from 41 / 30 / 17% to 61 / 44 / 27% (small model) and
from 59 / 54 / 41% to 68 / 64 / 49% (both). The precision targets hold: at 0.5 the first suggestion is right 58 to 76% of the time it is
shown (before: 57 to 75%), at 0.2 26 to 31%.

Time for a suggestion at two letters or more, typing a text a key at a time (one engine, 4 threads, a computer under load of 7 to 8; median
and 90th percentile in ms):

| | no list, rows made again each time | no list, rows kept | list, rows made again | list, rows kept |
|---|---|---|---|---|
| small model alone | 19.5 / 53 | 8.9 / 29 | 35.6 / 75 | 19.1 / 55 |
| both models | 144 / 275 | 5.3 / 136 | 247 / 451 | 40.6 / 244 |

So the list's gain costs about what a suggestion took before (small model alone), or far less (both models: the words' rows of the first
letters are the language model's, and are made once for a context). With the host's 2 threads the small model alone takes 26.9 ms with the list
(30.5 before, without it), with 8 threads 17.4.

## Inside a text (`infill.py`)

The request carries `after` (the text after the caret) when something stands there on the caret's line. Both models read left to right
and were not trained to fill a gap (Qwen3.5-0.8B-Base has the fill-in-the-middle tokens but answers them with line breaks), so the word
is chosen in two steps: the likely words are listed from the left as decoding does (`nbest`: best first, 6 rows at most, about 5 words
with their chances), then each is weighed by the chance that the text after the caret follows it (its first token, read from the row
already computed for the word's end, so this costs nothing). The word typed is not always the last one before the text (people put in
phrases), so the two are mixed: `P(w) = 0.6 P(w | left) + 0.4 P(w | left, right)`. On 2,629 places inside chat messages (the person's own
and OpenAssistant's) with 1 to 6 words taken out, half of them one word, the first guess was right 46.9% of the time from the left alone
and 49.8% so (the last word before the text 47.7% and 55.7%, the words before that 46.1% and 44.2%); a second token of the text would
add 1.4 points for five more rows. A suggestion inside a text must be as sure as
precision 0.4 asks (or the setting, when it is higher): it interrupts more than grey at the end does. No next word, no session cache, and it is
not judged for the fitted thresholds.

## Words typed wrong (`chars.py`, `fixes.py`)

A noisy channel: the right word is the one the models find likely there and that a slip of the fingers turns into what was typed. The
tokens themselves are the words, so there is no word list and no rule of any language; only common English misspellings are listed
(`misspellings.json`, 4,950 of them: from the same corrections, and Wikipedia's list of common misspellings without the ones that are words
of another language the engine corrects or that begin longer English words), because the models have read them so often that they find
them likely. The list is used for English text and text of no known language.

1. **Which word** (`word_at`, `worth`): the one at the caret (with its letters after the caret), else the one just before it (only spaces or
   closing punctuation between). Never: code (a token with a digit, `_`, `/`, `.`, `@`, `#`… inside, text between backticks), ALL CAPS,
   camelCase, one letter or more than 24, scripts written without spaces, and a word that also stands in the reply or what the agents wrote
   in the session, or twice more in what the person wrote (a name, a term: `known`). A word that only lacks an accent is right in a text
   without accents.
2. **The typed word's chance**: its tokens' product and the chance of what follows it (the first token of the text after it when it is known,
   else what ends a word), by the small model. Above `e^-8` nothing within reach could beat it: done (two or three rows of the small model; the
   contexts of the last few words are kept, so the text is not read again).
3. **Candidates** (`candidates`): the tokens that could be the word by their letters (`CharTable.words`: a 64-bit mask of letters and the
   length, about a millisecond over 222,000 tokens), each with its weighted edit distance (`advance`, over all of them at once) and its
   chance; when none is good, words of several tokens, best first, at most 8 more rows. The slips' costs are minus the log of how often people
   make them (22,720 corrections committed on GitHub). The right word is among the first four for 4 typos in 5.
4. **Scoring**: the best two by both models (about 6 rows of Qwen3.5, only for the 2% of right words, and nearly all wrong ones, that get this
   far), then a logistic regression (`typo.json`, one for both models and one for the small model alone; the log odds of the channel, the
   tokens of both words, the length, the lead over the next candidate, a capital) gives the chance that the word is wrong and the candidate
   right. Shown from 0.35 (0.55 with the small model alone; at least 0.5 for a word with a capital inside a sentence).
5. **A word still being typed** (`check_open`, at least 4 letters) is checked too when no word beginning with exactly those letters is likely
   (`beginning_mass`): the candidate is then the whole word, and Tab puts all of it in.
6. **Someone who types fast** finishes words while a request is out, so the word before the one being typed is looked at too, once, and what was
   found is remembered for the last 256 words (`Engine._looked`): it is told again with each answer until there is something newer to tell.

On words the fit never saw (7,703 of them): of 1,558 corrections people committed on GitHub, 60% get the right word and 5.5% a wrong one (92% of
the fixes shown are right); of 692 synthetic slips in 20 languages, 64% and 9% (English 85% right, French 80%, German 75%, Greek 57%, Finnish
46%, Swahili 17%). Of 5,453 right words (the same texts, OpenAssistant messages, Enron email, the person's own messages) 11 were marked, 9 of
them typos people had left in. With the small model alone: 47% and 4% of the GitHub corrections, 10 of 5,453 right words marked. For a word
still being typed: a third of the typos get the right word by its last letter, a quarter before it. A request took 88 ms at the median with
the checks (86 without them), 119 at the 90th percentile (113); the small model alone 12 (12) and 30 (18).



The answer's `fix` says where the word begins, how it stands in the text, and the right word; the host leaves out words the person kept.


## The space after a word Tab takes

A phone's keyboard puts a space after a word it puts in, and a comparison of keys saved showed that this space is most of its lead over Grayling
in English. Tab and → do the same (the setting `space_after`, on by default; `spaceAfter` in `grayling/web` and `grayling/react`). The rules are
the same in `crates/grayling-typing` and in `packages/grayling/src/web` (`logic.ts`: `take`, `wantsSpace`, `takesBack`); one table of cases
(`crates/grayling-typing/tests/golden/space_after_cases.json`, 130 steps) is run by the tests of both, and random scenarios that the
TypeScript ran (`typing_traces_space.json`) are replayed by the Rust one event for event.

- **Added** when Tab or → puts in text, the setting is on, and all of these hold: what is put in ends in a letter, a digit or one of `. , ! ? ; :`
  (not in a space, an opening bracket or a quote); the character right after the caret, if there is one on the line, is not whitespace and not
  one of `. , ; : ! ? ) ] } … % ' ’ -` (so a word put in before ` is Berlin.` gets none, one put in before `Berlin` gets one); the text is written
  with spaces between words: the language the engine answered with (`lang`) is not Chinese, Japanese, Thai, Lao, Khmer or Burmese, what is put in
  does not end in a character of those scripts, and the text before the caret has a space in it (with the word put in) unless the word is the first
  of the box.
- **The next word** then shows without the space it begins with (`questions ` and grey `about`), and Tab takes it with the same rule. → takes the
  word, a single space, the next word, and the space after it.
- **Taken back**: when the very next character typed, with the caret still right after the added space and nothing else changed, is one of
  `. , ; : ! ? ) ] } … % ' ’ -`, the space is removed (`questions ,` becomes `questions,`), through the path a typo's fix takes
  (`Effect::Replace`; `adapter.replace` in TypeScript). A system that sees the keys before the program (the Linux input method) may do it itself as it commits the key, and the box is then read with the space gone (`Suggester::take_back_chars` says which characters). In French (`lang` begins with `fra`) the space stays before `; : ! ?`. Backspace right
  after the space removes the space only. Where nothing can be deleted safely (the Linux input method's boxes whose text it puts together from keys,
  and programs whose deleting around the caret is wrong) no space is added.
- **Counts**: the added space counts as a character the suggestion put in (keystrokes saved) once it has stayed, that is when anything but a
  taking back comes next; a space taken back is never counted.

## What it counts 

- A **suggestion** is one grey word shown at the caret (the `word` part; the next word becoming the grey word, after a
  Tab or after the word was typed through, is a new one; → also counts the next word, dimmer, as shown when it takes it).
- **Taken**: inserted with Tab or → (→ with a next word: two). **Typed through**: the person typed the whole grey word
  (its last letter, or the space after it) without Tab. **Right** = taken + typed through. **Wrong**: something else
  typed while it showed (a letter that differs, Backspace). Hidden with Esc, a blur, a caret move or sending: neither.
- **Keystrokes saved**: for each Tab or →, the characters it inserted (with the space after the word, once it has stayed) minus 1. **Characters typed**: the growth of the
  text before the caret in boxes where suggestions are on, only for growth of 1 to 4 characters at once (more is a paste
  or dictation), never what Tab or → inserted, and not an input method's text. **Share saved** = saved / (typed + saved).
- The controller counts (`suggester.ts`, with the pure rules in `logic.ts`); `usage.ts` batches them for the tab and
  sends them every 15 s while there is something to send and when the page is hidden (`keepalive`).


## Whole sentences (a preview)

Besides the next word, the language model can correct a whole sentence the person has just finished (`correct` in docs/protocol.md; the
apps offer it as "Fix whole sentences (preview)", off until it is switched on, and "Improve" on request). Nothing leaves the computer: it is
the same llama-server.

- **The model**: a LoRA adapter (rank 16, `grayling-0.8b-v2-adapter-f16.gguf`, 20 MB) for Qwen3.5-0.8B-Base, trained on corrected
  sentences of fifteen languages (en de es fr el it pt pl tr cs nl sv ru uk ro) ([`algoprog/grayling-0.8b`](https://huggingface.co/algoprog/grayling-0.8b) on Hugging Face; how it was made and measured: [correction.md](correction.md)). The
  release holds the adapter, `gate.json` (the first gate's thresholds: the engine now uses its own, below) and `vocab.bin` (the word list the gate needs, see below). They are fetched
  with the language model, only where it is used, pinned like it (repository, revision, size, SHA-256: `crates/grayling-pins`, `CORRECT_*`;
  with an empty revision nothing is downloaded and the status says "not published yet"). `GRAYLING_CORRECT_DIR` names a folder of
  one's own that holds them (the adapter's `.gguf`, `gate.json`, `vocab.bin`) and is used as it is.
- **llama-server** starts with `--lora <adapter> --lora-init-without-apply -np 2 -c 4096` (two slots, 2048 tokens each; one slot is the
  suggestions', one the corrections', so a correction never makes a suggestion wait for a slot). In llama.cpp b12498 a request without a
  `lora` field does **not** default to scale 0, so **every** request says it: `"lora": [{"id": 0, "scale": 0}]` for a suggestion (the
  word guesses are exactly the base model's: the golden and end-to-end tests of the suggestions are run with the adapter loaded and
  stay the same) and `scale 1` for a correction. If the server does not start with the adapter (a file that is not one, a build that does
  not take it) it is started once more without it: suggestions go on, the status says why there is no correction.
- **The request**: the prompt and decoding of the research (an instruction, `Text: <sentence>`, `Corrected:`; greedy; at most
  characters + 24 tokens, 300 at most; it stops at the new line), the answer's token log-probabilities are kept (4 decimals, as the research's runs kept them). Fix and Improve have
  their own instruction header; the sentence is at most 400 characters and a language the adapter was not trained on is `nothing to fix`
  (the fifteen above, `LANGUAGES` in `correct/mod.rs`; the part of `lang` before the first `-` or `_` is read).
- **The gate** (`crates/grayling/src/correct/gate.rs`, a port of the research's `ft/edit_gate.py` and `ft/sgate.py`): the answer and the
  sentence are split into words and aligned (`diff.rs`, `difflib.SequenceMatcher` with no junk), each difference is an edit with a kind:
  `case`, `punct`, `slip_nonword` (a word that is not a word of the language, changed to one: a typing slip), `slip_word`, `word_ins`,
  `word_del`, `other`. An edit's confidence is the sum of the log-probabilities of the answer's tokens that overlap it. A rewrite that
  fails the guard (Levenshtein ratio at most 0.5, length between 0.5 and 1.5, trigram cosine at least 0.6, the same dominant script) is
  dropped whole. What is shown follows the **hybrid rule**, so that **no clause is left half fixed**:
  1. the **whole answer** when every edit reaches the *whole-answer* threshold of its kind;
  2. else the edits that reach their *per-edit* threshold, **only when no edit held back is of a grammar kind** (`other`, `word_ins`,
     `word_del`, `slip_word`: they depend on the words around them) **in a clause that has a shown edit** (a clause ends at a word whose
     last mark, before closing quotes, is one of `, ; : . ! ? … ) ]`); a held-back case, punctuation or non-word slip does not stop them;
  3. else nothing.

  The first gate (Grayling up to 0.1.14, `gate.json` of the release) showed every edit that reached its threshold, and sentences came out
  half fixed: "I has went to the store yesterday and buyed three apple." became "… buyed three apples.", "She dont like when people talks
  during the movie." became "… people talk …". The thresholds of the hybrid rule are pinned in the engine (`crates/grayling/src/data/correct-gate.json`,
  `SENTENCE_GATE` in `correct/mod.rs`, in the format of `gate.json` with `"rule": "hybrid"`, ready to be published in its place); the
  release's `gate.json` as published is recognised and replaced by it (`GateFile::in_use`), and any other `gate.json` (one that names its
  `rule`, a folder of one's own) is used as it is. Settings `1%`, `2%`, `3%`, `5%` (**5% by default**) keep their names: each was fitted at
  the dev false-alarm rate of the first gate's setting of that name and changes about as many human-corrected test sentences (1.01, 2.01,
  2.99, 4.88%). `slip_nonword` against `slip_word` needs the word list: `vocab.bin`, 981,033 words (the ones that occur at least twice in
  the sentences the adapter was made from), as sorted 40-bit FNV-1a hashes of the lower-cased words (`tools/correct/make_vocab.py` makes
  it from the research's `vocab.json`; a hash clash can only make a rare non-word look like a word, and the golden test shows it changes
  no edit on 231,000 words). Counting put common misspellings in it ("recieve", "untill", "seperate", "teh"), so **the words of the
  engine's misspellings list** (`data/misspellings.json`, the word fixer's) **are not words for the gate**: their fixes are slips into
  non-words. Not the 109 of its 4,950 that are words of another language the engine corrects (its `elsewhere`, such as "wich", German):
  they stay words in every language.
- **How it was measured** (research `runs/sentence_gate/RESULTS.md`; thresholds fitted on dev only, tested once; paired 95% intervals
  against the first gate at the 5% setting, which is reproduced exactly):

  | 5% setting | first gate (0.1.14) | sentence gate |
  |---|---|---|
  | real typing (1,200 typed sentences with errors): fixed completely | 45.5% | 46.0% [-0.6, +1.7] |
  | made worse | 1.33% | 1.00% [-0.67, -0.08] |
  | left partly fixed (changed, still wrong, and the model's own full answer was closer) | 3.25% | 1.50% [-2.50, -1.08] |
  | typed right, changed | 2.25% | 2.00% [-0.75, +0.00] |
  | human-corrected test sentences changed (7 sets) | 4.97% | 4.88% [-0.22, +0.04] |
  | FLORES devtest, correct sentences changed (9 languages) | 3.57% | 3.48% [-0.20, +0.02] |
  | learner sentences fixed completely: BEA / CoNLL-2014 / de / cs / es / uk | 5.3 / 3.3 / 7.8 / 11.9 / 3.6 / 16.7% | 5.3 / 3.1 / 8.2 / 11.9 / 3.9 / 16.5% (none lower beyond noise) |
  | learner sentences left partly fixed | 8.6 / 6.9 / 19.4 / 14.3 / 8.0 / 2.8% | 2.3 / 1.5 / 6.2 / 2.2 / 1.4 / 2.2% (all lower) |
  | learner F0.5 | 31.6 / 34.5 / 45.3 / 50.3 / 26.7 / 55.0 | 24.3 / 26.3 / 34.9 / 42.0 / 20.5 / 54.0 |

  FLORES devtest per language at 5%: en 5.14 -> 4.55, de 4.45 -> 4.45, es 3.16 -> 3.36, fr 1.68 -> 1.68, el 6.13 -> 5.93% (none higher
  beyond noise). The F0.5 drop is the price: right edits that used to be shown inside half-fixed sentences are not shown. At 1%, 2% and
  3% real typing is fixed more often than with the first gate (16.8 against 15.7%, 28.2 against 24.8%, 38.0 against 33.7%, intervals
  above zero). Tried and not taken: showing the whole answer or nothing (real typing level, but fewer learner sentences
  fixed completely: CoNLL-2014 3.3 -> 2.2%, Spanish 3.6 -> 2.8%), and holding back on any grammar edit in the whole sentence (Ukrainian
  16.7 -> 16.3%). The misspellings list (its first 1,547 words) adds 0.75 points of real typing fixed [+0.3, +1.2] and changes nothing
  else; growing it to 4,950 changes nothing beyond noise at any setting (real typing fixed at 5% 46.0 -> 46.0% [-0.2, +0.2], 1% 16.5 ->
  16.8%, 3% 37.8 -> 38.0% [-0.2, +0.6]; no false alarm more; research `runs/sentence_gate2/RESULTS.md`).
  The sentences above now show nothing rather than half a fix: the model's grammar edits there ("has" deleted, "buyed" -> "bought",
  "dont" -> "doesn't", "the the", "was" -> "were" beside "Teh" -> "The") are below the 5% thresholds, which were fitted to typing slips
  and leave grammar edits nearly closed. **Opening them where the model is sure was tried and not taken**: thresholds fitted on learner
  dev sets that are not test sets (Falko-MERLIN dev, AKCES-GEC dev, COWS-L2H validation, 1,000 W&I train sentences held out of the
  adapter's training) with an objective that also counts complete learner fixes, at the same dev false-alarm rate, fixed more learner
  sentences completely on test (macro 8.1 -> 9.3% [+0.9, +1.4]; BEA 5.3 -> 7.1%) and more real typing (46.0 -> 47.0% [+0.5, +1.6]), but
  changed more correct text: human-corrected targets 4.88 -> 5.32% [+0.30, +0.64], FLORES devtest 3.48 -> 3.93% [+0.30, +0.61] (English
  4.55 -> 5.93%), made worse 1.00 -> 1.58% [+0.08, +1.08]. Fitting on half of each dev set and measuring on the other half shows the same:
  the dev false-alarm sets (150 FLORES sentences a language, about 290 targets a set) are too small to hold 14 thresholds to the budget.
  None of the five sentences shows anything with those thresholds either.
- **Improve** is the rewrite as a whole, no per-edit gate: it must keep the language and a length between 0.5 and 1.6 times the sentence's,
  else it is `nothing to fix`. Its edits (word level, with kinds) are still given, so that a client can mark what changed. (The research gave no
  gate for it; the limits are wide on purpose: on the research's recorded Improve answers (JFLEG test 747, held-out CoEdIT 1,211) every one passes,
  the length being 0.74 to 1.15 times the sentence's (1st to 99th percentile) and the trigram cosine at least 0.71 (1st percentile), so the
  guard only stops an answer in another language or script, an empty one, or a runaway.)
- **Scheduling**: the worker has a second queue, behind the suggestions. A correction runs only when no suggestion waits; a suggestion
  that comes while one decodes stops it (closing its connection: llama-server stops decoding at once) and the correction is `busy`
  (`dropped` when the same box asked for the suggestion); a correction that waited more than 2 s is `busy`. A new request from the same
  `tab` drops the one before.
- **Held to the research**: `crates/grayling/tests/correct_golden.rs` runs the Rust gate on 473 recorded answers of the model with their
  log-probabilities (typing slips, learner corpora in seven languages, FLORES, informal text; made by `tools/golden/correct_make.py`
  from the research's runs) and compares every guard verdict, edit (kind, confidence, words) and the sentence shown at each of the four
  settings with the Python gate's, with no model; the same test takes a bigger file (`GRAYLING_CORRECT_GOLDEN`), on which it matches all
  15,992 answers recorded. Another test (ignored: it needs a llama-server with the adapter) runs the whole path with the first gate.
  The hybrid rule is held to the research's Python the same way (`the_hybrid_gate_gives_the_pythons_sentences_on_every_recorded_answer`:
  560 recorded answers, 310 of them where the two rules show different sentences at some setting; `tools/golden/correct_hybrid_make.py`),
  and the five sentences that showed the half fixes are a test of their own with the adapter's recorded answers (`tests/data/correct_five.json`).
