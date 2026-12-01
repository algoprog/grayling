# Changes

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
