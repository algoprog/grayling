# The texts

`texts.jsonl`: 280 texts, one JSON object a line (`id`, `set`, `lang`, `text`). Made by `../make_texts.py` (standard library only;
`python3 -I evals/make_texts.py --src DIR`), which reads two public data sets and nothing else; the top of that file says what DIR must hold.

| set | language | texts | source |
|---|---|---|---|
| messages | English | 60 | OpenAssistant oasst2, validation split |
| sentences | English | 60 | FLORES-200 devtest |
| sentences | Spanish, German, French, Portuguese, Italian, Greek, Polish, Turkish | 20 each | FLORES-200 devtest |

## Where they come from and the licences

- **Messages**: [OpenAssistant oasst2](https://huggingface.co/datasets/OpenAssistant/oasst2), validation split, the messages typed by
  people (role "prompter") with `lang_src` = "en" (Apache-2.0). They are what people typed to an assistant. `id` is `oasst2:<message id>`.
- **Sentences**: [FLORES-200](https://github.com/facebookresearch/flores/tree/main/flores200), the lines whose `split` is `devtest`
  (CC BY-SA 4.0; texts of Wikinews, Wikivoyage and Wikibooks, translated by professionals). `id` is `<lang>_<Script>-devtest-<line>`.
  The translations are not paired here: each language is picked on its own.

The texts are shared under the licence of their source (Apache-2.0 for the messages, CC BY-SA 4.0 for the sentences).

## How they were chosen

1. All candidates of a set (a language of FLORES) are put in the order of SHA-256: of the message id for the messages, of the sentence
   for FLORES (hex digest, UTF-8, ascending). No random numbers are involved, so anybody can repeat it.
2. The first that pass the filter are taken (60, or 20 for a language besides English in `sentences`).
3. The filter (SPEC.md): NFC; curly quotes made straight; one line; no double spaces (the text is trimmed at its ends); only letters of
   the language (English a-z; Spanish, German, French, Portuguese, Italian, Polish, Turkish and Greek with their own letters, capitals
   included), digits, space and `. , ? ! ' - : ; ( ) "`; no address or link (www., http, @, a domain ending), no letter glued to a digit;
   no word over 25 letters; 40 to 140 characters. A text over 140 characters is cut at the last word that fits and the punctuation at
   its end that is not a full stop, question mark or exclamation mark is taken off (so some texts end in the middle of a sentence: 114 of
   280 do not end in `.?!"`); brackets and quotes must be paired. A text that is the same as one taken (not regarding capitals) is skipped.
   Spanish questions that begin with `¿` do not pass (the character is not in the list).

A text is typed into an empty box of its own, character by character, exactly as it stands.

## Public texts for the README's numbers (`public_flores.jsonl`, `public_enron_ids.txt`)

Typing saved on public texts beyond the comparison (`make_public_texts.py`, `score_public.py`; the numbers are in `readme-0.1.6/`):

- `public_flores.jsonl`: FLORES-200 devtest (CC BY-SA 4.0), the 193 languages that are written with spaces (the 204 of the files, without Chinese,
  Japanese, Thai, Lao, Khmer, Burmese, Shan, Tibetan, Dzongkha and Cantonese), 5 sentences each in the order of the SHA-256 of the sentence (as
  above, with no filter of letters), each cut after its 16th word: 965 texts, 92,480 characters. `id` is `<lang>_<Script>-devtest-<line>`.
- `public_enron_ids.txt`: the ids of 200 of the 700 test emails of the model card (Enron emails by corbt/enron-emails: mail the US Federal
  Energy Regulatory Commission made public), in the order of the SHA-256 of the id, each cut after its 12th word (the card's rule): 13,277
  characters. The texts are not kept here (they are real people's mail); `make_public_texts.py --enron FILE` makes them from the data set.
