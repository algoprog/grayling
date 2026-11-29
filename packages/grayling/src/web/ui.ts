// What the text-box code shows: the strings (so that an app can translate them), the class names (so that an app can give
// its own), and the one class a box carries while suggestions are on in it.

/** The class a text box carries while suggestions are on in it (and loses when they are off). Programs that read a page's accessibility tree see it and leave that box alone. */
export const BOX_CLASS = 'grayling-box';

/** Every visible string and aria-label, as functions so that a word can go anywhere in a sentence. */
export interface Labels {
  /** The fix chip's button: its accessible name. */
  replace: (word: string) => string;
  /** The fix chip's ×: its accessible name. */
  keep: () => string;
  /** The chip over a text: its button's accessible name. */
  complete: (word: string) => string;
  /** The key shown beside a word on a chip. */
  tab: () => string;
  /** What a screen reader hears for a suggestion that has stood for 1.2 s (a polite live region); `key` is `tab()`. `announce: false` turns it off. */
  suggestion: (word: string, key: string) => string;
  /** What it hears for a word typed wrong: the right word, what was typed, and the key. */
  correction: (word: string, typed: string, key: string) => string;
}

export const DEFAULT_LABELS: Labels = {
  replace: (word) => `Replace with ${word}`,
  keep: () => 'Keep as typed',
  complete: (word) => `Complete with ${word}`,
  tab: () => 'Tab',
  suggestion: (word, key) => `Suggestion: ${word}. ${key} takes it.`,
  correction: (word, typed, key) => `Correction: ${word} for ${typed}. ${key} takes it.`,
};

/** The class names of every element drawn (one string each, with spaces for several). The defaults are the ones of style.css. */
export interface Classes {
  /** The layer laid over a box that holds the grey words and the marks. */
  mirror: string;
  /** The rest of the word being typed (grey). */
  grey: string;
  /** The next word (dimmer). */
  greyNext: string;
  /** The layer of marks (the box's text, unseen, with the words typed wrong marked). */
  marks: string;
  /** A word typed wrong. */
  mark: string;
  /** The wrapper fixed in the page's body that places a chip. */
  layer: string;
  /** Inside it: what fades in. */
  chip: string;
  /** The chip's box. */
  chipBox: string;
  /** The coloured bar on the fix chip's left edge. */
  chipBar: string;
  /** A chip's button. */
  chipPart: string;
  /** The letters of the right word that differ from the typed word. */
  chipStrong: string;
  /** The letters of the word already typed (on the chip over a text). */
  chipTyped: string;
  /** The rest of the word (on the chip over a text). */
  chipRest: string;
  /** A key shown dim (Tab is the grey word's, not this fix's). */
  chipDim: string;
  /** The key shown beside a word (when no `kbd` render function is given). */
  kbd: string;
  /** The × that keeps a word as typed. */
  chipClose: string;
}

export const DEFAULT_CLASSES: Classes = {
  mirror: 'grayling-mirror',
  grey: 'grayling-grey',
  greyNext: 'grayling-grey-next',
  marks: 'grayling-marks',
  mark: 'grayling-mark',
  layer: 'grayling-chip-layer',
  chip: 'grayling-chip',
  chipBox: 'grayling-chip-box',
  chipBar: 'grayling-chip-bar',
  chipPart: 'grayling-chip-part',
  chipStrong: 'grayling-chip-strong',
  chipTyped: 'grayling-chip-typed',
  chipRest: 'grayling-chip-rest',
  chipDim: 'grayling-chip-dim',
  kbd: 'grayling-kbd',
  chipClose: 'grayling-chip-close',
};

/** Extra attributes for some elements (an app's own hooks: a tip, an editing marker). */
export interface Attributes {
  /** On the layer of grey words. */
  grey?: Record<string, string>;
  /** On the chip's wrapper in the page's body. */
  chip?: Record<string, string>;
  /** On the layer of marks. */
  marks?: Record<string, string>;
}

/** The inline X of the fix chip (no icon library needed). */
export const CLOSE_ICON = '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8"/></svg>';
