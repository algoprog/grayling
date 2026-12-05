# Accessibility

How Grayling behaves for people who use a screen reader, only the keyboard, a high-contrast theme, larger text or less motion.

## Screen readers

A suggestion is something to see, and while one shows, Tab takes it. For someone who does not see it, that would be a Tab key that types
words. So:

- **The desktop app stays quiet while a screen reader runs**: VoiceOver, Narrator, NVDA, JAWS and others that tell Windows they run, Orca.
  It reads no box, shows nothing, holds no key and keeps nothing. The tray and Settings say "Quiet while a screen reader is on".
  Settings → Suggestions → **Suggest while a screen reader is on** (`with_screen_reader` in `desktop.json`, off) changes that.
- **With that on, a suggestion is spoken**: when it has stood unchanged for 0.7 s, the whole word and the key, after whatever the screen
  reader is saying: "questions, Tab". A word typed wrong, in the same way: "definitely, for definately, Tab". A corrected sentence (Fix whole sentences, a preview) is spoken whole, the same way: "Corrected: I will definitely receive the message., Tab", and a rewrite from Improve "Reworded: …, Tab". Nothing is spoken while the
  typing goes on, and nothing twice.
- **Text boxes of web apps** (`grayling/web`, `grayling/react`) cannot tell whether a screen reader runs. A suggestion that has stood for
  1.2 s is put in a polite live region that cannot be seen ("Suggestion: questions. Tab takes it."); `announce: false` turns that off, and
  `labels.suggestion(word, key)` and `labels.correction(word, typed, key)` are its words. The grey text and the chips themselves are hidden
  from screen readers, since the box's own text is what is being read.

## Keyboard

- Esc hides a suggestion, and Tab then moves the focus as always. The key that takes a word is a setting: Tab, → or Ctrl+Space.
- Suggestions never take the focus; everything a click does in a chip has a key.
- The welcome and Settings windows work with the keyboard alone, in the order they are read.

## Contrast, size, motion

- The grey text takes the box's own font and size. Its size and strength are settings (Settings → Suggestions).
- With **Increase contrast** (macOS) or a **contrast theme** (Windows) the grey text is drawn at no less than 0.85 of the text's strength, and
  chips are drawn in the system's own colours with a full border.
- With **Reduce motion** nothing fades or slides.

## The app's windows

Every control has a name, states and progress are live regions, and colour is never the only sign. They are checked with axe in both themes in
every test run, and are in eight languages; text boxes in right-to-left languages get their suggestions on the left.

Something that does not work for you is a bug: please [say so](https://github.com/algoprog/grayling/issues).
