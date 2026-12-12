# Changes

## 0.1.15 · 12 December 2026

Whole-sentence fixes are never left half done, 4,950 common misspellings are known, and General shows more than today.

- **No sentence left half fixed.** With **Fix whole sentences (preview)** on, a sentence now gets either a fix that leaves no
  part of it half corrected, or nothing: before, a sure change could show while the grammar beside it stayed wrong ("She dont
  like when people talk"). On 1,200 sentences people typed with mistakes, half-fixed sentences fall from 3.3% to 1.5% and
  sentences made worse from 1.3% to 1.0%, with as many fixed completely as before. Grammar changes still show only when the model
  is very sure, so most of them do not show yet. [docs/correction.md](docs/correction.md) has the numbers.
- **4,950 common misspellings** (was 1,547), such as teh, alot and untill, from Wikipedia's list and the GitHub Typo Corpus,
  none of them a word of another language Grayling corrects. Words typed wrong get the right word a little more often, and no
  more correct words are marked. A whole-sentence fix now catches them too.
- **The numbers on General for more than today.** A switch above them chooses the period: Today, 7 days, 30 days, 12 months or All
  time (with the date the counting began). Grayling now keeps the counts of each day for a year instead of a month; the counts
  from before stay, and days it did not keep count as nothing. The window remembers your last choice.
- For developers: `usage` in the state has `month` and `year` beside `week` (older hosts leave them out; the Node client's
  `SuggestUsage` has them optional), and `SUGGEST_USAGE_DAYS` is 366.

## 0.1.14 · 10 December 2026

A failed model download recovers by itself, or with **Try again**.

- **Downloads try again by themselves.** When the connection drops, the server is busy or no data comes for a while, Grayling
  tries again up to five more times over about two minutes, each time from where the download stopped. A slow line that keeps
  moving is not given up on.
- **Try again** on Settings → Model when the language model could not be downloaded or started, beside **Open the models
  folder**. The Try again buttons on General and in the welcome now start the download at once too: before, they waited for the
  next scheduled try.
- **Download from**, on Settings → Model: a mirror of Hugging Face, such as https://hf-mirror.com, for places where huggingface.co
  is slow or blocked. Every file is still checked against its fixed checksum, so a mirror cannot send a different model.
- **Bring your own model file.** A language model file you download yourself and put in the models folder under its name is used
  without downloading it again, after one check of its checksum (a wrong file is set aside, not deleted).
  [docs/using.md](docs/using.md) has the folders, names and links.
- For developers: `grayling retry`, `POST /v1/retry`, `retry()` in the Rust, Node and Python clients, and the `mirror` setting.

## 0.1.13 · 6 December 2026

Grayling keeps learning when Hydor is closed.

- **Learn now** and scheduled learning use the writing sources that respond. If a source is unavailable, Grayling rebuilds its
  personal model from the writing it can read. When the source returns, Grayling can learn from its older writing again.

## 0.1.12 · 6 December 2026

- **Fix whole sentences**, a preview, off until you switch it on: Settings → Suggestions → **Fix whole sentences (preview)**, on
  computers that run the larger model (8 GB of memory or more). When you finish a sentence, each word Grayling would change gets the
  dotted line and a label shows the corrected sentence: **Tab puts every change in at once**, Esc leaves your sentence as it was.
  Typos, grammar and punctuation are fixed in one pass, in 15 languages, by [grayling-0.8b](https://huggingface.co/algoprog/grayling-0.8b),
  a 20 MB addition to the larger model that is downloaded with it (25 MB with its word list). It shows a change only when it is sure
  enough of it: on sentences people typed, it fixed almost half of those with mistakes completely, made about 1 in 100 worse, and
  changed about 2 in 100 of those without mistakes.
- **One Tab for a whole sentence**: in a sentence with several mistakes, typos and grammar mixed, the words typed wrong join the
  corrected sentence, so one Tab fixes them all. With Fix whole sentences off, a finished sentence with two or more words typed wrong
  also gets one label, and one Tab puts in all their fixes.
- **Improve the last sentence**, only when you ask: **⌃⇧⌘G** on a Mac, **Windows+Shift+G** on Windows, **Super+Shift+G** on Linux
  (Settings changes it), or in the menu of the Grayling icon. The label shows the sentence reworded, and Tab puts it in.
- What you accept is learned as the fix of a word is, the corrected words as yours; a rewrite by Improve is not learned as your
  writing.
- **Quit always quits**, within 8 seconds, whatever Grayling is waiting for.
- For developers: `grayling correct`, `POST /v1/correct`, `status.correct`, and `correct` in the Rust, Node and Python clients;
  [docs/correction.md](docs/correction.md) has the model's details.

## 0.1.11 · 4 December 2026

- **Grey text stays when a program is busy for a moment** (Windows): when a program such as Firefox, as it starts, did not answer for an
  instant, the suggestion vanished until the next key; Grayling now asks again. And a box it could not ask about is never taken for one
  you cannot type in, or for a password box that is not one.
- **Quit quits** (Windows), also while the tray menu is open.
- **Starting the engine never waits for ever** (macOS): a program that started the engine while it started another program at the same
  moment could wait without end; it now waits at most 15 seconds and says why.

## 0.1.10 · 3 December 2026

- **No more waiting at Getting ready after an update**: after 0.1.9 brought a new model, Grayling could stay at Getting ready and never
  download it, waiting for a request the app does not send while it says so. It now sets the new model up by itself as soon as an app is
  there.

## 0.1.9 · 3 December 2026

- **A better small model**, grayling-49m version 3 (downloaded once, about 0.2 GB). On its own it makes about twice as much use of the
  text before the box and saves more keys in most languages; beside Qwen3.5-0.8B, English and the other languages Qwen3.5 handles alone
  are as before, and 105 others gain a little. What it learned from your writing is learned again from the new model, by itself.
- **Learning takes a third of the memory**: a run peaked at up to 6.8 GB and now stays near 2.3 GB, for the same learning. It starts
  only with 3 GB of memory free (Learn now asks for the same, and says why when there is not), and uses at most 8 threads.
- **A Mac gives the memory back** when the models are let go after 10 minutes without typing.
- For developers: the model's card on Hugging Face is short, and [docs/model.md](docs/model.md) has the details; the trainer runs with
  `python -I -B -u`.

## 0.1.8 · 2 December 2026

- **Suggestions that fit what you are answering.** With **Text around the box** (Settings → Suggestions, on when you install), Grayling
  reads the text shown before the box, such as the message you are answering or the question above a field, gives it to the models,
  and keeps it with the sentences it learns from: encrypted, filtered as your sentences are, shown beside each sentence in Settings →
  Learning and deleted with it, never sent anywhere. On one person's messages, learning this way saved 5 to 6 more keys in 100. On macOS
  and Windows; Firefox, and text drawn as pictures, are not read. Turn it off and nothing is read.
- **Leaving a program out takes effect at once**, also while you are typing in it.
- **The language model is used as soon as it is ready**: when it was ready before the small model had loaded, it sat unused for a
  while.
- For developers: a request's `reply` is read on every kind of box, and learning cuts it to the same number of words as the engine.

## 0.1.7 · 2 December 2026

- **Updates install by themselves**, on by default: Grayling looks for a new version a minute after it starts and every 4 hours,
  downloads it, and installs it while you are not typing; it comes back in the menu bar, and Settings says once what was installed. The
  switch is **Update automatically** (General). The deb and rpm packages and the Microsoft Store's copy are updated by their own systems.
- **A web app's own font from the first letter**: in Gmail the grey text is in Arial from the first letter you type. A page's font found
  by the width of what you typed is used only when the width can tell it apart, so a short line never gets a font of another kind.
- For developers: a provider's texts can give each typed text the `reply` it answered, which learning puts before it.

## 0.1.6 · 1 December 2026

- **Words finished as a phone's keyboard does.** Once you have typed two letters of a word, Grayling also weighs the commonest words
  of your language that begin with them, so the word you mean shows more often: on the test texts, 3 to 6 keys in 100 more are saved,
  in every group of texts. The list of words (23 MB, 183 languages) is downloaded once beside the small model; without it, suggestions
  work as before.
- **Faster suggestions**, above all with the language model: what was worked out for a word is kept as you type its next letter, so
  most keys answer in a fraction of the time they took.
- For developers: `words: false` in a request leaves the list out.

## 0.1.5 · 1 December 2026

- **The grey text in the program's own font**, at its size and on its baseline, in web pages and in apps made of them, such as Slack:
  it was drawn in the system font there, a little large and about a point high. The app carries the fonts some of these programs use
  (Lato and Inter, under the SIL Open Font License), and a page's font it does not know is found by the width of the text you typed.
  On macOS and Windows; at a page's zoom too.
- **macOS: a Dock icon while a window is open.** The welcome and Settings show in the Dock and in Cmd+Tab; once you close them,
  Grayling is in the menu bar alone again, as at sign-in.
- **One engine, whatever started it.** A program whose surroundings differ from those of the one that started Grayling's engine (on
  Linux, a service beside your desktop session) finds that engine, where it was left without suggestions.
- **Windows**: reading `grayling suggest` through a pipe (`| jq`, a script) ends when the command does, not when the engine it started
  does, up to 10 minutes later.

## 0.1.4 · 1 December 2026

- **The app's try-it box**, in the last step of the welcome, shows the right word for a word typed wrong: its **A typo** example showed
  no label on any system, as the box never asked for one. The box now suggests as the app does everywhere else, with your settings:
  **Words typed wrong**, **Inside a text**, **The next word** and **How sure before showing**.
- **The app's numbers** (keys saved today, on the General page and in the menu) go up as you type: they stayed as they were until
  something else changed, such as a setting or a restart.

## 0.1.3 · 1 December 2026

- **Tab puts a space after the word**, as a phone's keyboard does, and takes it back when you type punctuation next (`.` `,` `!` `?`
  and the like; in French the space stays before `; : ! ?`). Backspace takes away the space alone. A switch on the Suggestions page,
  **Space after a word Tab takes**, turns it off. Not in Linux programs whose text the input method has to put together from the keys
  (Chrome and Electron apps there) or in LibreOffice, where it could not be taken back safely.
- For developers: `spaceAfter` on `grayling/web` and `grayling/react` (on unless you set it).

## 0.1.2 · 30 November 2026

- **Linux**: Firefox on a slow or busy computer no longer gets a grey word meant for the text of a moment before, and grey words keep
  showing as you type there.
- The small model is called **grayling-49m** on Hugging Face now ([algoprog/grayling-49m](https://huggingface.co/algoprog/grayling-49m));
  it was hydor-suggest-49m, and that address leads there, so earlier versions keep downloading it.

## 0.1.1 · 30 November 2026

- **Linux**: in a program that is slow to say what is in its box (Firefox on a slow computer), the grey word is never for an older text, and Tab
  puts a word in only where it belongs.
- **npm**: the first version there. The program comes in a package of the account's own scope for each system
  (`@algoprog/grayling-linux-x64` and the others); install `grayling`, as before.

## 0.1.0 · 30 November 2026

The first version.

- **The desktop app** for macOS, Windows and Linux: the rest of the word you are typing, and the next one, in grey in the programs you
  already use. Tab takes it. Words typed wrong get the right one on a label. In about 200 languages, on your own computer.
- **It learns how you write**, on your computer: a switch on the first screen, and you can read and delete what it keeps.
- **One engine** for everything that uses Grayling on a computer, and suggestions once in a box.
- **For developers**: `npm install grayling` (web, React, Node), `pip install grayling`, `cargo add grayling`, a local HTTP API
  (`grayling http`) and a command line (`grayling try`).
