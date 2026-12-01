# Word suggestions: how they are made

What the engine does, and why. It was first built as part of [Hydor](https://github.com/algoprog/hydor), in Python; the engine here is a
port that gives the same answers (engine.md). Both models read the same Qwen3.5 tokens.

## The model release (one folder, one Hugging Face repo)

The small model is [algoprog/grayling-49m](https://huggingface.co/algoprog/grayling-49m) (its card has the results and the
training); the language model is [Qwen3.5-0.8B-Base](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base), as the GGUF files of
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
   paragraph's text before the word as the target's earlier part. Text: no context but the typed text.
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
tokens themselves are the words, so there is no word list and no rule of any language; only the commonest English misspellings
(`misspellings.json`, 1,547 of them, from the same corrections) are listed, because the models have read them so often that they find
them likely.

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

