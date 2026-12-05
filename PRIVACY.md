# Privacy

Grayling suggests words, so it has to read the text box you are typing in. This page says what it reads, what it keeps, what leaves your
computer (nothing you type), and where in the code to check it.

## What it reads

- The text box that has the focus: up to 2,000 characters before the cursor and 300 after it, the box's place on the screen and its font,
  and the program's name. macOS and Windows: through the accessibility interface (`crates/grayling-macos`, `crates/grayling-windows`).
  Linux: what the program tells its input method (`apps/ibus`); from a program that tells it no text (Chrome and what is built on it,
  Electron) it puts the text together from the letters that pass, in memory only, for that box only, up to 2,000 characters, forgotten
  when you leave the box, click, press an arrow key, paste, press Return or pause, and nothing is suggested from it before a word is
  typed from its first letter.
- **Whole sentences** (a preview, off when you install; Settings → Suggestions → Fix whole sentences): the sentence you have just finished (at most 400
  characters) and what stood before it (at most 300) go to the engine on this computer to be corrected, once per sentence, and are not kept by it or by the
  app; the same exclusions as above hold (no password box, no program you left out). A correction you take with Tab is learned as the fix of a word is (the
  words you typed in its place are dropped from what is followed and the corrected ones come in, as typed by you); a rewrite from "Improve the last sentence" is
  not learned, and dismissing one teaches nothing.
- **No keyboard hook.** It does not watch the keyboard. It takes Tab, Esc and → (Ctrl+Space if you choose it), only while a suggestion
  shows, as hotkeys; with whole sentences on it also holds the shortcut of Improve (Ctrl+Shift+Command+G, Windows+Shift+G or Super+Shift+G, which you can change)
  as a hotkey while a text box has the focus. On Linux every key passes through the input method on to the program; it looks only at those keys, at the shortcut of Improve (when whole sentences are on), at dead keys and
  Compose, and at the letters of a box whose program tells it no text (above), and keeps none.
- **The text before the box**, when the program tells it (the message you are answering, the question above a field): at most its last 100
  words, only while the setting **Text around the box** is on (Settings → Suggestions; on when you install). It is read as the box itself is,
  through the same accessibility interface, handed to the models on this computer as the text your words answer, and kept only as the next
  paragraph says. Off, it is not read at all.
- Window titles are looked at only to notice private browser windows, and are never kept.

It leaves alone, always: password boxes, password managers, system password prompts, the lock screen, and anything while the system says
input is secure. By default also terminals, remote desktops, virtual machines and code editors; you can change those, and leave out any
program (`crates/grayling-app/src/policy.rs`).

## What it keeps on your computer

| What | Where, and how to delete it |
|---|---|
| The models it downloads | a cache folder; `grayling uninstall-data` |
| Counts: suggestions shown, taken, right, keystrokes saved. Numbers only | Settings → About → Reset |
| Words you kept as you typed them (Esc on a typo) | Settings → Suggestions → Forget |
| Sentences to learn from, if learning is on, each with the text it answered, if Text around the box is on | Settings → Learning: read them, delete one (its text goes with it), or all |
| A personal copy of the small model | Settings → Learning → Forget what it learned |

The data folder is `~/.local/share/grayling` (Linux), `~/Library/Application Support/Grayling` (macOS) and `%USERPROFILE%\.grayling` (Windows: your own folder, not
AppData, so that the Store copy and the setup program's copy of the app, Hydor and the command line all use the same one); the models are in the cache
folder beside it (`%USERPROFILE%\.grayling\cache` on Windows). `GRAYLING_HOME` moves both.

**Learning is on when you install Grayling**; the first screen says so, with the switch beside it. What it keeps for that
(`crates/grayling-app/src/bag.rs`): sentences you typed and finished, of three words or more. They are kept shuffled, with no time,
no program and no window, encrypted with a key in your system's keychain (or in a file only you can read, where there is none; the settings
say which). Left out: anything from the boxes above or from a private browser window, text that was pasted or already there, and every
sentence with a run of four digits, a mail address, a link, a word that mixes letters and digits, or a very long word. At night, or when
you press Learn now, a copy of the small model is trained on them, on your computer.

**With Text around the box on (it is, when you install), each sentence is kept with the text that was shown before its box when you
finished it** (at most its last 100 words, the same cut the models read): what you were answering, which is what lets Grayling learn how
you answer. It goes into the same encrypted bag, under the same key, and the same text for many sentences is kept once. It is cut by the
same rules: whatever has a run of four digits, a mail address, a link, a word that mixes letters and digits or a very long word is left
out of it too, and nothing is kept from the boxes above or from a private window. Settings → Learning shows it beside the sentence and
deleting the sentence deletes it. Turn the setting off and nothing is read, nothing more is kept with a sentence, and the texts already
kept are not used to learn from (delete them if you want them gone). Like your sentences it is never sent anywhere.

## What leaves your computer

Nothing you type, no counts, no identifier, no telemetry. The program opens these connections, all from processes of their own that never
see text (`grayling fetch`, crates/grayling-fetch; for a newer version of the app, `grayling-desktop --updates`,
apps/desktop/src-tauri/src/updates.rs):

- huggingface.co: the models, once (about 0.3 GB, or 1.1 GB with the language model).
- github.com: llama.cpp, once; uv, the first time it learns; and, every four hours (and a minute after the app starts), a look for a newer version of the app and, when there is one, its download, which you can turn off (Settings → General → Updates → Update automatically, `check_updates` in `desktop.json`; then the app looks only when you press Check for updates). A new version is installed, and the app starts again, only when you have not typed for five minutes, which the app knows from the text boxes it already reads (no keyboard hook, no key log; nothing about it leaves your computer). The Microsoft Store and the Linux packages bring new versions themselves, and the app looks for none there.
- pypi.org, files.pythonhosted.org, download.pytorch.org (which serves from download-r2.pytorch.org) and releases.astral.sh (the Python
  that uv installs): PyTorch and its Python, the first time it learns.

The process that sees your text talks only to llama.cpp on your own computer (127.0.0.1).

## Programs that use Grayling

Apps on your computer that use Grayling share one engine. Each sees only its own requests and counts; the words you kept, the
settings and the personal model are shared. The engine listens on a socket only you can open.
