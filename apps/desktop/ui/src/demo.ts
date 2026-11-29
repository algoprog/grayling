import { language, t } from './i18n';

/** The line the pages type to show what it does: what is typed, the rest of the word (grey), and the next word (dimmer). Said as one sentence with two bars, so that a translation keeps the letters together. */
export function demoParts(): { typed: string; rest: string; next: string } {
  const [typed = '', rest = '', next = ''] = t('Thanks for the invitation, I would love to co|me|to your party').split('|');
  // Words are set apart by a space, except in the languages that write without one.
  const joiner = language.value === 'ja' || language.value === 'zh' ? '' : ' ';
  return { typed, rest, next: joiner + next };
}
