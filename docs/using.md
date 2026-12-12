# Using Grayling

## The keys

- **Tab** takes the grey word, **→** takes the next word shown with it too, and **Esc** hides it.
- **A space after the word**, as a phone keyboard does: after a word Tab takes, Grayling puts a space, and a comma, a full stop or another
  mark typed next takes it back. One switch in Settings turns the space off.
- **Inside a text as well.** In the middle of a sentence the word shows on a small label over the cursor. Your text does not move.
- **Words typed wrong.** `definately` gets a dotted line and the right word on a label: Tab puts it in, Esc keeps yours for good. There
  is no spelling dictionary: the same models judge from the context, in any language they know.
- **Whole sentences (a preview, off until you switch it on).** Settings → Suggestions → **Fix whole sentences (preview)**, where the language model runs. When you finish a
  sentence, each word it would change gets the dotted line, and a label shows the corrected sentence: **Tab puts every change in at once**, Esc leaves your sentence as it was
  (and it is not offered again), and typing on hides it. While it shows, Tab and Esc are its; the next-word suggestion comes back when it is gone.
- **One Tab for a whole sentence.** A sentence with a mix of typos and grammar or wording mistakes, one or more of each, is fixed all at once: the words typed wrong that
  still wait in it join the label, so Tab puts in the corrected sentence with every one of them and Esc leaves them all as you wrote them (none of them comes back as a label of its own).
  Where the model changed a word itself, its change is the one taken. This holds with **Fix whole sentences** off as well, for typos alone: when you finish a sentence with
  **two or more** words typed wrong, the label shows the sentence with all their fixes and one Tab takes them all. With one word typed wrong it is the label of that word, as always.
- **Improve the last sentence**, only when you ask: press the shortcut (**⌃⇧⌘G** on a Mac, **Windows+Shift+G** on Windows, **Super+Shift+G** on Linux; Settings changes it) or choose it in the
  menu of the Grayling icon, and the label shows the sentence you just wrote, reworded. Tab puts it in, Esc leaves yours.

## What else it does

- **It fits what you are answering.** On macOS and Windows it also reads the text shown before the box, such as the message you are
  replying to or the question above a field. One switch turns that off: Settings → Suggestions → **Text around the box**.
- **Words finished from a list** of each language's common words, once you have typed two letters.
- **The program's own font and size** for the grey text.
- **Quiet.** It shows a word only when it is sure enough, and you choose how sure in Settings.
- **It learns how you write**, on your computer: your names, terms and phrases. You can read and delete what it keeps, or turn learning
  off.
- **One engine** for every program that uses Grayling on your computer, so it never runs twice and a box shows one set of suggestions.

## Where it works

Most text boxes of most programs. Every version is tried in:

| | |
|---|---|
| **macOS** | TextEdit, Notes, Safari, Chrome |
| **Windows** | Notepad, WordPad, Chrome, Firefox, .NET programs |
| **Linux** (with IBus, on X11 and on GNOME with Wayland) | GTK and Qt programs, Firefox, Chrome, Electron programs, GNOME's editors |

**Left alone, always:** password fields, password managers, system password prompts and the lock screen.

**Left alone until you let them in:** terminals, code editors, remote desktops, virtual machines, spreadsheets, and programs that
suggest words themselves (Edge, Word, Outlook, Google Docs).

**Not yet:** Japanese, Chinese and Korean input methods on macOS and Windows while they are on, and fcitx5 on Linux.

## The numbers

Settings → General shows how much Grayling has helped: **words taken**, **keystrokes saved**, and how many of the words it showed were
**right**. A switch above them chooses the period: **Today**, **7 days**, **30 days**, **12 months** or **All time** (with the date the counting began). The
periods are counted in calendar days of your computer's clock, today included, and Grayling keeps the counts of each day for a year. The
window remembers your last choice. They are counts only, never any text. Settings → About → **Reset** starts them all again from zero.

## What it needs

- **macOS** 12 or later, **Windows** 10 or 11, or **Linux** with IBus (X11, or GNOME on Wayland). No graphics card.
- **Downloads**, once: 0.3 GB of models, or 1.1 GB with the larger one, Qwen3.5-0.8B, which it uses on computers with 8 GB of memory or
  more (Settings can turn it on or off).
- **Speed and memory:** about 20 ms a key and under 0.5 GB with the small model on an ordinary 4-core processor; about 50 ms a key and
  1.1 to 2.0 GB more with the larger one. After 10 minutes without typing it lets go of the models and holds a few tens of MB. Every
  computer's numbers: [results](results.md#speed-and-memory).
- **Learning** runs about once a day, after 10 minutes without typing, at the lowest priority on half of the processor's cores (at most
  8), and only when 3 GB of memory are free. For a month of heavy typing (100,000 words) a run takes about 4 to 12 minutes on 4 cores of
  a recent processor, two to three times as long on one without bfloat16, and about 2.3 GB of memory; each run reads all you have
  written by the sources currently available, so it grows with that. Hydor is optional: if it or another source is away or fails, learning
  continues with the sources that answer. The model is rebuilt from their available history; when a source returns, its earlier history
  can be included again. A graphics card, or Apple silicon, is used when there is one. The first time, it downloads PyTorch:
  150 to 300 MB, depending on the system, about 1 GB on disk. Intel Macs do not learn. Numbers: [evals/learn-0.1.8](../evals/learn-0.1.8/results.md).
- **Updates** install themselves while you are not typing (Settings → General → **Update automatically**). The deb and rpm packages are
  updated by your system instead.

## When a download fails

The models are downloaded once, from [Hugging Face](https://huggingface.co). A dropped connection, a stall or a busy server does not end
the download: Grayling tries five more times by itself, waiting 2, 5, 15, 30 and 60 seconds, each time going on from where it stopped.
When it still fails, it tries again later (after 10 minutes, then twice as long each time, at most a day), and you need not wait:

- **Try again**: Settings → **Model** (or the banner in Settings → General) starts it at once. From a terminal: `grayling retry`.
- **Another address**: Settings → Model → **Download from** takes a mirror of Hugging Face, such as `https://hf-mirror.com`, when
  huggingface.co is slow or blocked where you are (`grayling settings mirror https://hf-mirror.com`; the `HF_ENDPOINT` variable does the
  same, and the setting wins over it). Every file is checked against its size and SHA-256, so a mirror cannot change what you run. It
  covers the models, not llama.cpp, which comes from GitHub (`GRAYLING_LLAMA_SERVER` names a `llama-server` of your own).

### Using a file you downloaded yourself

Get the language model with a browser, a download manager or
`hf download ggml-org/Qwen3.5-0.8B-Base-GGUF Qwen3.5-0.8B-Base-Q8_0.gguf --revision 12458f0e52ed1ac94c072952ff8d7dd4f3388fa7 --local-dir .`:

| Size (Settings → Model) | File, with its name left as it is | SHA-256 |
|---|---|---|
| 8-bit (the usual), 834 MB | [Qwen3.5-0.8B-Base-Q8_0.gguf](https://huggingface.co/ggml-org/Qwen3.5-0.8B-Base-GGUF/resolve/12458f0e52ed1ac94c072952ff8d7dd4f3388fa7/Qwen3.5-0.8B-Base-Q8_0.gguf) | `02fbcf13dd07601e5801cdef73ace47426c422742fa68fd0c607a8b88eea0790` |
| 4-bit, 563 MB | [Qwen3.5-0.8B-Base-Q4_0.gguf](https://huggingface.co/ggml-org/Qwen3.5-0.8B-Base-GGUF/resolve/12458f0e52ed1ac94c072952ff8d7dd4f3388fa7/Qwen3.5-0.8B-Base-Q4_0.gguf) | `0dabf7f08793293d999ea306cee8c9caa3d76099e791ea2b0ce8f555f4e4098d` |

Put it, once it is whole, in this folder (Settings → Model → **Open the models folder** opens it when the download has failed):

| | |
|---|---|
| **Windows** | `%USERPROFILE%\.grayling\cache\qwen3.5-0.8b-base-12458f0e52ed\` |
| **macOS** | `~/Library/Caches/Grayling/qwen3.5-0.8b-base-12458f0e52ed/` |
| **Linux** | `~/.cache/grayling/qwen3.5-0.8b-base-12458f0e52ed/` (under `$XDG_CACHE_HOME` when that is set) |

Then press **Try again** (or run `grayling retry`). Grayling checks the file's size and SHA-256 once and uses it without downloading
anything; a file that is not the right one is renamed to `….wrong` and the download starts. With `GRAYLING_HOME` set, the folder is
`cache/qwen3.5-0.8b-base-12458f0e52ed` under it. A newer Grayling may use another file, with another folder name.

A model file anywhere else can be named with the `GRAYLING_GGUF` environment variable: it is used as it is, unchecked.

## Your words stay yours

Reading what you type is what a keylogger does, so Grayling is built not to be one: no keyboard hook and no key log. It reads the text
box you are in through the system's accessibility interface (on Linux, the input method), takes Tab, Esc and → only while a suggestion
shows, and the part that sees your text opens no connection outside your computer. What it learns from is encrypted and stays on your
computer. [PRIVACY.md](../PRIVACY.md) says all of it, with where to look in the code. While a screen reader is on, Grayling stays quiet
unless you ask it to speak: [accessibility](accessibility.md).
