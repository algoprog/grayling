// Words: the English sentence is the key, `{name}` marks a place for a value, and a plural is `one|other` (or as many forms as the
// language's plural categories, in the order zero, one, two, few, many, other: see `forms`). A sentence with no translation shows in English.
import { computed, signal } from '@preact/signals';
import de from './de.json';
import el from './el.json';
import es from './es.json';
import fr from './fr.json';
import ja from './ja.json';
import pt from './pt.json';
import zh from './zh.json';

export const LANGUAGES = ['en', 'de', 'es', 'fr', 'pt', 'el', 'ja', 'zh'] as const;
export type Lang = (typeof LANGUAGES)[number];

/** Each language in its own name (never translated, so that a person who lost the way can find theirs). */
export const LANGUAGE_NAMES: Record<Lang, string> = {
  en: 'English',
  de: 'Deutsch',
  es: 'Español',
  fr: 'Français',
  pt: 'Português (Brasil)',
  el: 'Ελληνικά',
  ja: '日本語',
  zh: '简体中文',
};

export type Dict = Record<string, string>;
export const DICTS: Record<Exclude<Lang, 'en'>, Dict> = { de, es, fr, pt, el, ja, zh };

/** The locale that Intl gets for each language. */
const LOCALES: Record<Lang, string> = { en: 'en', de: 'de', es: 'es', fr: 'fr', pt: 'pt-BR', el: 'el', ja: 'ja', zh: 'zh-Hans' };
const RTL = new Set(['ar', 'he', 'fa', 'ur']);

/** The language for a setting (`""`: the system's) and the languages the system lists, first match wins. */
export function pickLanguage(setting: string, system: readonly string[]): Lang {
  const find = (code: string): Lang | null => {
    const base = code.toLowerCase().split(/[-_]/)[0];
    return (LANGUAGES as readonly string[]).includes(base) ? (base as Lang) : null;
  };
  if (setting) {
    const l = find(setting);
    if (l) return l;
  }
  for (const s of system) {
    const l = find(s);
    if (l) return l;
  }
  return 'en';
}

export const language = signal<Lang>('en');
export const locale = computed(() => LOCALES[language.value]);
export const direction = computed<'ltr' | 'rtl'>(() => (RTL.has(language.value) ? 'rtl' : 'ltr'));

export function setLanguage(setting: string, system: readonly string[] = typeof navigator !== 'undefined' ? navigator.languages : []) {
  language.value = pickLanguage(setting, system);
}

const ORDER = ['zero', 'one', 'two', 'few', 'many', 'other'];
const categories = new Map<string, string[]>();
/** The plural categories of a locale, in the order the forms of a plural are written. */
export function pluralCategories(loc: string): string[] {
  let c = categories.get(loc);
  if (!c) {
    const have = new Intl.PluralRules(loc).resolvedOptions().pluralCategories as string[];
    c = ORDER.filter((x) => have.includes(x));
    categories.set(loc, c);
  }
  return c;
}

/** What a sentence says in the language now (or in `lang`), the English one when it has no translation. */
export function lookup(key: string, lang: Lang = language.value): string {
  if (lang === 'en') return key;
  return DICTS[lang][key] ?? key;
}

export function format(text: string, vars: Record<string, string | number> | undefined, loc: string): string {
  if (!vars) return text;
  return text.replace(/\{(\w+)\}/g, (m, name: string) => {
    const v = vars[name];
    if (v === undefined) return m;
    return typeof v === 'number' ? new Intl.NumberFormat(loc).format(v) : v;
  });
}

/** Say a sentence. Reading `language` here is what makes a page that calls `t` draw again when the language changes. */
export function t(key: string, vars?: Record<string, string | number>): string {
  return format(lookup(key), vars, locale.value);
}

/** The form of a plural for n: `tn(3, '{n} sentence|{n} sentences')`. `n` is given to the sentence as {n}, and as the number it is. */
export function tn(n: number, key: string, vars?: Record<string, string | number>): string {
  const lang = language.value;
  return plural(n, lookup(key, lang), LOCALES[lang], { ...vars, n });
}

export function plural(n: number, text: string, loc: string, vars?: Record<string, string | number>): string {
  const forms = text.split('|');
  const cat = new Intl.PluralRules(loc).select(n);
  const i = pluralCategories(loc).indexOf(cat);
  return format(forms[Math.min(i < 0 ? forms.length - 1 : i, forms.length - 1)], vars, loc);
}

/** Marks a sentence that is said later (`t(why)`) so that it is found as one of the keys. */
export const lit = <T extends string>(s: T): T => s;
