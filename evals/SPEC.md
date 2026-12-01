# Grayling beside other programs that suggest words: how the comparison is made

What is compared: what a person is shown while typing, and how many keys that would save them. Each system is driven as a person would
drive it (its own keyboard, its own suggestion strip or grey text), as it comes, with nothing learnt. Everything needed to repeat a run is
in this folder: the texts, the drivers, the raw suggestions, the scoring.

## Texts (`data/texts.jsonl`)

One JSON object a line: `{"id", "set", "lang", "text"}`.

- `messages`: English messages people typed to an assistant (OpenAssistant oasst2, validation split, Apache-2.0), 60 of them, the first
  that pass the filter, in the order of their ids' SHA-256.
- `sentences`: FLORES-200 devtest (CC BY-SA 4.0): 60 in English, 20 each in Spanish, German, French, Portuguese, Italian, Greek, Polish
  and Turkish, in the order of SHA-256 of the sentence.

Filter: NFC; one line; 40 to 140 characters (a longer text is cut at the last word that fits); single spaces; only letters of the language,
digits, spaces and `. , ? ! ' - : ; ( ) "` (curly quotes made straight); no address, link, code, emoji, or word over 25 letters. The texts
are the same for every system. A text is typed into an empty box of its own, letter by letter, exactly as it stands (its capitals
included), with every automatic change turned off in the system (correction, capitals, the full stop after two spaces, smart quotes).

## What is recorded (`runs/<system>/<date>.jsonl`)

Before each character of the text, so for n = 0 … len − 1 (n characters typed), what the system shows: `{"id", "n", "s": [...]}`. `s`
holds the suggestions in the order of importance to a person (the one in the middle of a strip first, then left, then right; a system
with one suggestion has one), each as **the text it would leave in the box in place of the word being typed**, or the next word when
nothing of it is typed yet: `"questions"` for `any ques`. What the strip shows that is not a word (emoji, a quoted copy of what is typed,
a tool icon, a clipboard entry) is left out; a copy of what is typed stays out too. The first line is a header: `{"system", "version",
"device", "os", "settings", "date", "auto_space", "wait_ms", "notes"}`. A state is read when it has not changed for `wait_ms` (at most 1 s).
Texts that could not be typed exactly are recorded as `{"id", "error"}` and left out for every system.

Grayling's own records hold more: `{"id", "n", "word", "next", "conf", "theta": {...}, "show"}`.

## Scoring (`score.py`)

At n, a suggestion is **right** when putting it in gives the text up to a boundary: what it adds after the n typed characters is the text's
continuation, and the character after that is no letter and no digit (or the text ends). Letters are compared as they are; a second table
compares them without regard to capitals (a person may be happy with either). A suggestion that would change a letter already typed is
wrong.

**Keys saved.** A person who knows what they want to type and takes a suggestion as soon as it is right. Typing a character costs one key.
Taking a suggestion costs one key, and puts in what it adds; where the system then puts in a space by itself (`auto_space`) and the text
goes on with a space, that space is free. A person does not take a suggestion that adds one character or less. `saved` = 1 − keys pressed /
characters. It is an upper bound: reading three words on a strip costs time that keys do not show, so it is given for the first suggestion
alone (`saved@1`) and for the first three (`saved@3`).

**Two tables of keys saved, because the free space decides the ranking.** Phone keyboards and some other programs put in a space by themselves
after an accepted suggestion (`auto_space`); Grayling's Tab does not, and in English the free space is worth 8 to 10 points to the programs that
have it, enough to change which program saves more. So every score is reported twice: *as each program works* (the rule above, each header's
`auto_space`), and *the space typed by the person, for every program*, as if no program put in a space by itself: each accepted suggestion is one
key, every space is typed (Grayling's next word still brings the space it begins with, as one Tab puts it in). The second set is in `results.json`
(`tables.<group>.nospace`, `diffs_nospace`) and has its own summary table and the paired differences from Grayling's row in `report.md`.

**How often it is right.** `right@1`: of the moments where something is shown, the share whose first suggestion is right, up to the moment
it is taken. `shown`: the share of moments where something is shown. A keyboard always shows; Grayling shows when it is sure enough, so it
has three rows: as it comes (its default), **Surer**, and always (every guess shown).

**By letters typed.** `first@k`: the first suggestion is right after k letters of the word (k = 0 is the next word), for k = 0 … 4, over
the words of at least k + 2 letters.

Intervals: 95%, bootstrap over texts (10,000 draws, seed 0). Differences between two systems: paired bootstrap over the texts both typed.

**Bounds** (after Trnka and McCoy, 2008, "Evaluating word prediction: framing keystroke savings"): a system that completes every word
right after its first letter, and one that predicts every word before it is typed, with one key each.

## Systems

What people use where it can be driven without an account, as it comes with the system or as its makers publish it; never a build of ours.
For each, the exact version, how it was installed and what was turned off are in the header of its run. What could not be measured, and why,
is listed in the report too.

## The report (`report.md`, made by `score.py`)

Tables by set and language with intervals, the bounds, what each system is and shows, its speed where it can be measured (from the key to the
changed suggestion), what was not measured, and the ways in which the comparison is unfair to one or the other (phones' keyboards are made
for thumbs and slips; they learn from their person, and so does Grayling, but nothing had been learnt; suggestions on a strip are three
where grey text is one; Grayling's larger model needs a computer's memory).
