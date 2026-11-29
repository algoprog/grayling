import { describe, expect, it } from 'vitest';
import { demoFrame, demoParts, demoPresses } from '../src/demo';
import { downloading, isEdge, plain, problemText, turnOffThere, visibleProblems, whyOff } from '../src/hostwords';
import { LANGUAGES, setLanguage } from '../src/i18n';

describe('what the host says, in the window’s language', () => {
  it('puts a known sentence in words, with the numbers by the locale', () => {
    setLanguage('en');
    expect(plain('Downloading the small model: 12 of 314 MB')).toBe('Downloading the small model: 12 MB of 314 MB');
    expect(plain('Downloading the language model: 800 of 1100 MB')).toBe('Downloading the language model: 800 MB of 1.1 GB');
    expect(plain('Not enough disk space for the small model (314 MB).')).toBe('Not enough disk space for the small model (314 MB).');
    expect(plain('Sets itself up the first time you type in a text box (it downloads about 1.2 GB)')).toContain('1.2 GB');
    setLanguage('de');
    expect(plain('Downloading the small model: 12 of 314 MB')).toBe('Das kleine Modell wird heruntergeladen: 12 MB von 314 MB');
    expect(plain("Grayling's engine stopped. It will start again.")).toBe('Die Grayling-Engine wurde beendet. Sie startet wieder.');
    expect(plain('Getting ready')).toBe('Wird vorbereitet');
    setLanguage('en');
  });
  it('shows anything else as it comes', () => {
    setLanguage('de');
    expect(plain('no space left on device')).toBe('no space left on device');
    expect(plain(undefined)).toBeUndefined();
    expect(whyOff('something new')).toBe('something new');
    expect(problemText({ kind: 'new-kind', text: 'The app’s own sentence' })).toBe('The app’s own sentence');
    setLanguage('en');
  });
  it('says every reason, problem and download in every language', () => {
    const whys = ['terminal', 'editor', 'remote', 'vm', 'passwords', 'prompt', 'lock', 'own_suggestions', 'spreadsheet', 'claimed', 'left_out', 'own'];
    const kinds = ['hotkey', 'elevated', 'secure-desktop', 'accessibility', 'hung', 'overlay', 'loop', 'autostart'];
    for (const l of LANGUAGES) {
      setLanguage(l);
      for (const w of whys) expect(whyOff(w), `${l} ${w}`).toBeTruthy();
      for (const k of kinds) {
        const x = problemText({ kind: k, name: 'Tab', text: 'x' });
        expect(x, `${l} ${k}`).not.toBe('x');
        if (['hotkey', 'elevated', 'hung'].includes(k)) expect(x, `${l} ${k}`).toContain('Tab');
      }
      for (const w of ['small', 'llm', 'llama', undefined] as const) expect(downloading(w)).toBeTruthy();
    }
    setLanguage('en');
    expect(whyOff('terminal')).toBe('Terminals are left alone');
    expect(whyOff('own_suggestions')).toBe('Has grey words of its own');
    expect(whyOff('spreadsheet')).toBe('Tab moves to the next cell in spreadsheets');
  });
  it('says what to do about a program with grey words of its own, and for Edge where, in each language', () => {
    for (const id of ['com.microsoft.edgemac', 'com.microsoft.edgemac.Beta', 'msedge', 'MSEdge', 'microsoft-edge', 'microsoft-edge-stable']) expect(isEdge(id), id).toBe(true);
    for (const id of ['com.microsoft.Word', 'WINWORD', 'OUTLOOK', 'com.google.Chrome', 'firefox']) expect(isEdge(id), id).toBe(false);
    setLanguage('en');
    expect(turnOffThere('WINWORD')).toEqual(['It has grey words of its own. Turn them off there before you let Grayling in.']);
    expect(turnOffThere('msedge')).toEqual(['It has grey words of its own. Turn them off there before you let Grayling in.', 'In Edge: Settings → Languages → Use text prediction.']);
    // Edge's own names of its menus, as Microsoft's pages write them.
    const menus: Record<string, string[]> = {
      de: ['Einstellungen', 'Sprachen', 'Textvorhersage verwenden'],
      es: ['Configuración', 'Idiomas', 'Usar predicción de texto'],
      fr: ['Paramètres', 'Langues', 'Utiliser la prédiction de texte'],
      pt: ['Configurações', 'Idiomas', 'Usar previsão de texto'],
      el: ['Ρυθμίσεις', 'Γλώσσες', 'Χρήση πρόβλεψης κειμένου'],
      ja: ['設定', '言語', 'テキスト予測の使用'],
      zh: ['设置', '语言', '使用文本预测'],
    };
    for (const l of LANGUAGES.filter((l) => l !== 'en')) {
      setLanguage(l);
      const lines = turnOffThere('com.microsoft.edgemac');
      expect(lines, l).toHaveLength(2);
      for (const name of menus[l]) expect(lines[1], `${l} ${name}`).toContain(name);
      expect(turnOffThere('WINWORD'), l).toHaveLength(1);
    }
    setLanguage('en');
  });
  it('lists the problems to show: not what has a banner, nor what is by design', () => {
    const list = [{ kind: 'permission', text: '' }, { kind: 'input', text: '' }, { kind: 'host', text: '' }, { kind: 'secure-desktop', text: '' }, { kind: 'hung', text: '' }, { kind: 'hotkey', name: 'Tab', text: '' }];
    expect(visibleProblems(list).map((p) => p.kind)).toEqual(['hotkey']);
  });
});

describe('the line that shows what the program does', () => {
  it('shows the rest of the word and ONE next word, a word at a time, in every language', () => {
    for (const l of LANGUAGES) {
      setLanguage(l);
      const { typed, rest, words } = demoParts();
      expect(typed.length, l).toBeGreaterThan(3);
      expect(rest.length, l).toBeGreaterThan(0);
      expect(words.length, l).toBeGreaterThanOrEqual(3);
      const first = demoFrame(0);
      expect(first).toEqual({ text: typed, grey: rest, next: words[0] });
      // Tab takes the rest of the word: the next word is the grey one now, and one more is dimmer.
      const second = demoFrame(1);
      expect(second).toEqual({ text: typed + rest, grey: words[0], next: words[1] });
      expect(demoFrame(2)).toEqual({ text: typed + rest + words[0], grey: words[1], next: words[2] });
      // Never more than one word beyond the grey one: `next` is a single unit of the sentence.
      for (let k = 0; k <= demoPresses(); k++) {
        const f = demoFrame(k);
        if (l !== 'ja' && l !== 'zh') {
          expect(f.grey.trim().split(/\s+/).length, `${l} grey ${k}`).toBeLessThanOrEqual(1);
          expect(f.next.trim().split(/\s+/).length, `${l} next ${k}`).toBeLessThanOrEqual(1);
        }
      }
      // After the last Tab everything is taken and nothing is grey.
      const last = demoFrame(demoPresses());
      expect(last.grey).toBe('');
      expect(last.next).toBe('');
      expect(last.text).toBe(typed + rest + words.join(''));
    }
    setLanguage('en');
  });
  it('joins words with a space, except where the language writes without one', () => {
    setLanguage('en');
    expect(demoFrame(1).grey).toBe(' to');
    expect(demoFrame(demoPresses()).text).toBe('Thanks for the invitation, I would love to come to your party');
    setLanguage('ja');
    expect(demoFrame(1).grey).not.toMatch(/^\s/);
    setLanguage('en');
  });
});
