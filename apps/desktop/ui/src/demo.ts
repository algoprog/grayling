import { language, t } from './i18n';

/**
 * The line the pages type to show what it does. One sentence with parts between bars, so that a translation keeps the letters together:
 * what is typed (ending inside a word), the rest of that word, and then the words that follow, one by one. The program shows the rest of
 * the word in grey and ONE next word, dimmer; Tab takes the grey word, and the next one comes.
 */
export function demoParts(): { typed: string; rest: string; words: string[] } {
  const [typed = '', rest = '', ...words] = t('Thanks for the invitation, I would love to co|me|to|your|party').split('|');
  // Words are set apart by a space, except in the languages that write without one.
  const joiner = language.value === 'ja' || language.value === 'zh' ? '' : ' ';
  return { typed, rest, words: words.map((w) => joiner + w) };
}

/** What the line shows after `taken` presses of Tab: the text, the grey word, and the one dimmer word after it (never more than one). */
export function demoFrame(taken: number): { text: string; grey: string; next: string } {
  const { typed, rest, words } = demoParts();
  if (taken <= 0) return { text: typed, grey: rest, next: words[0] ?? '' };
  const text = typed + rest + words.slice(0, taken - 1).join('');
  return { text, grey: words[taken - 1] ?? '', next: words[taken] ?? '' };
}

/** How many presses of Tab take the whole line. */
export const demoPresses = () => demoParts().words.length + 1;
