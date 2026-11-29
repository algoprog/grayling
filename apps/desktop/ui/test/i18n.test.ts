import { describe, expect, it } from 'vitest';
import { check, sentences, LANGS } from '../scripts/i18n-check.mjs';
import { fmtGB, fmtMonth, fmtNum, fmtPercent, fmtSpan, fmtWhen } from '../src/format';
import { DICTS, LANGUAGES, language, pickLanguage, plural, pluralCategories, setLanguage, t, tn } from '../src/i18n';

describe('the words', () => {
  it('has every sentence in every language, and no sentence that is not said (npm run i18n lists them)', () => {
    const { problems } = check();
    expect(problems).toEqual([]);
  });
  it('has the languages of the contract', () => {
    expect([...LANGUAGES].sort()).toEqual(['de', 'el', 'en', 'es', 'fr', 'ja', 'pt', 'zh']);
    expect(Object.keys(DICTS).sort()).toEqual([...LANGS].sort());
  });
  it('is found by the script: a sentence missing from a language is reported', () => {
    const { found } = sentences();
    expect(found.size).toBeGreaterThan(250);
    expect(found.has('Your words stay yours')).toBe(true);
    expect(found.get('{n} sentence|{n} sentences')?.[0].plural).toBe(true);
  });
  it('keeps the same letters in the three parts of the typing line and the three examples', () => {
    for (const l of LANGS) {
      const d = DICTS[l as keyof typeof DICTS];
      const parts = d['Thanks for the invitation, I would love to co|me|to your party'].split('|');
      expect(parts).toHaveLength(3);
      expect(parts[0].length).toBeGreaterThan(3);
      expect(d['Thank you very |mu'].split('|')).toHaveLength(2);
      expect(d['I would like to  you tomorrow.']).toContain('  '); // the gap, where the caret goes
    }
  });
});

describe('language', () => {
  it('is the setting, else the system’s', () => {
    expect(pickLanguage('', ['de-AT', 'en'])).toBe('de');
    expect(pickLanguage('', ['pt-PT'])).toBe('pt');
    expect(pickLanguage('', ['zh-Hans-CN'])).toBe('zh');
    expect(pickLanguage('ja', ['de'])).toBe('ja');
    expect(pickLanguage('', ['sv', 'fr-CA'])).toBe('fr');
    expect(pickLanguage('', ['sv'])).toBe('en');
    expect(pickLanguage('xx', ['es'])).toBe('es');
  });
  it('says a sentence in the language, or in English when it has no translation', () => {
    setLanguage('de');
    expect(t('Cancel')).toBe('Abbrechen');
    expect(t('Not a sentence of the app')).toBe('Not a sentence of the app');
    expect(t('Paused until {time}', { time: '14:30' })).toBe('Pausiert bis 14:30');
    setLanguage('en');
    expect(t('Cancel')).toBe('Cancel');
  });
  it('puts numbers in by the locale', () => {
    setLanguage('de');
    expect(t('Step {n} of {total}', { n: 1234, total: 4 })).toBe('Schritt 1.234 von 4');
    setLanguage('en');
  });
});

describe('plurals', () => {
  it('has the categories each language needs', () => {
    expect(pluralCategories('en')).toEqual(['one', 'other']);
    expect(pluralCategories('de')).toEqual(['one', 'other']);
    expect(pluralCategories('el')).toEqual(['one', 'other']);
    expect(pluralCategories('ja')).toEqual(['other']);
    expect(pluralCategories('zh-Hans')).toEqual(['other']);
    expect(pluralCategories('fr')).toEqual(['one', 'many', 'other']);
    expect(pluralCategories('es')).toEqual(['one', 'many', 'other']);
    expect(pluralCategories('pt-BR')).toEqual(['one', 'many', 'other']);
  });
  it('picks the form', () => {
    expect(plural(1, '{n} sentence|{n} sentences', 'en', { n: 1 })).toBe('1 sentence');
    expect(plural(0, '{n} sentence|{n} sentences', 'en', { n: 0 })).toBe('0 sentences');
    expect(plural(2, '{n} sentence|{n} sentences', 'en', { n: 2 })).toBe('2 sentences');
    expect(plural(1_000_000, '{n} frase|{n} de frases|{n} frases', 'es', { n: 1_000_000 })).toBe('1.000.000 de frases');
    expect(plural(1, '{n} frase|{n} de frases|{n} frases', 'es', { n: 1 })).toBe('1 frase');
    expect(plural(5, '{n} frase|{n} de frases|{n} frases', 'es', { n: 5 })).toBe('5 frases');
    expect(plural(0, '{n} phrase|{n} de phrases|{n} phrases', 'fr', { n: 0 })).toBe('0 phrase'); // French counts 0 as one
    expect(plural(7, '{n}件の文', 'ja', { n: 7 })).toBe('7件の文');
  });
  it('is said in the language shown', () => {
    setLanguage('es');
    expect(tn(1240, '{n} sentence kept|{n} sentences kept')).toBe('1240 frases guardadas'.replace('1240', new Intl.NumberFormat('es').format(1240)));
    expect(tn(1, '{n} sentence kept|{n} sentences kept')).toBe('1 frase guardada');
    setLanguage('ja');
    expect(tn(2, '{n} sentence kept|{n} sentences kept')).toBe('2件の文を保存中');
    setLanguage('en');
    expect(language.value).toBe('en');
  });
});

describe('numbers, sizes, dates', () => {
  it('follow the locale', () => {
    setLanguage('de');
    expect(fmtNum(1240)).toBe('1.240');
    expect(fmtGB(0.3)).toMatch(/^0,3\s?GB$/);
    expect(fmtPercent(0.4)).toMatch(/^40\s?%$/);
    setLanguage('en');
    expect(fmtNum(1240)).toBe('1,240');
    expect(fmtGB(1.1)).toBe('1.1 GB');
    setLanguage('fr');
    expect(fmtNum(1240)).toMatch(/^1\s240$/);
    setLanguage('en');
  });
  it('says a span in the unit that fits, and a month in words', () => {
    expect(fmtSpan(20)).toBe('under a minute');
    expect(fmtSpan(7 * 60)).toBe('7 minutes');
    expect(fmtSpan(3 * 3600)).toBe('3 hours');
    expect(fmtSpan(3 * 86400)).toBe('3 days');
    expect(fmtMonth('2026-11')).toBe('November 2026');
    setLanguage('ja');
    expect(fmtMonth('2026-11')).toContain('2026');
    expect(fmtSpan(7 * 60)).toContain('7');
    setLanguage('en');
  });
  it('says today and tomorrow in words', () => {
    const now = new Date(2026, 10, 29, 12, 0).getTime();
    expect(fmtWhen(new Date(2026, 10, 29, 3, 0).getTime(), now)).toMatch(/^Today, /);
    expect(fmtWhen(new Date(2026, 10, 30, 3, 0).getTime(), now)).toMatch(/^Tomorrow, /);
    expect(fmtWhen(new Date(2026, 10, 28, 3, 0).getTime(), now)).toMatch(/^Yesterday, /);
    expect(fmtWhen(new Date(2026, 10, 20, 3, 0).getTime(), now)).toMatch(/2026/);
  });
});
