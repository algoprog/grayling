// What a screen reader is told: the live region of `grayling/web` (docs/accessibility.md), with a fake clock.
import assert from 'node:assert/strict';
import { afterEach, beforeEach, describe, it, mock } from 'node:test';
import type { SuggestRequest, SuggestResponse } from '../src/index.js';
import { ANNOUNCE_MS, Announcer, spokenOf } from '../src/web/announce.js';
import { attach, type Attached } from '../src/web/attach.js';
import type { View } from '../src/web/logic.js';
import { DEBOUNCE_MS } from '../src/web/suggester.js';
import { openPage, press, typeInto, type Page } from './dom.js';

let page: Page;
let at: Attached | null = null;
beforeEach(() => {
  page = openPage();
  mock.timers.enable({ apis: ['setTimeout'] });
});
afterEach(() => {
  at?.detach();
  at = null;
  mock.timers.reset();
  page.close();
});

const live = () => page.document.querySelector('[data-grayling-live]') as HTMLElement | null;
const said = () => live()?.textContent ?? '';
const view = (o: Partial<View>): View => ({ grey: null, mid: false, marks: [], fix: null, ...o });

describe('what a view says to a screen reader', () => {
  it('is the whole word: the letters typed and the rest of it', () => {
    assert.deepEqual(spokenOf(view({ grey: { word: 'tions', next: ' about' } }), 'Hello ques'), { kind: 'word', word: 'questions' });
    // A suggestion after a space is the word itself.
    assert.deepEqual(spokenOf(view({ grey: { word: 'and', next: '' } }), 'Hello '), { kind: 'word', word: 'and' });
    assert.equal(spokenOf(view({}), 'Hello'), null);
    assert.equal(spokenOf(view({ grey: { word: '', next: '' } }), 'Hello '), null);
  });
  it('is the right word and the wrong one for a fix that Tab takes; a fix that Tab does not take is not announced', () => {
    const fix = { start: 6, end: 9, typed: 'teh', word: 'the', tab: true };
    assert.deepEqual(spokenOf(view({ fix, marks: [fix] }), 'I saw teh '), { kind: 'fix', word: 'the', typed: 'teh' });
    // The grey word's Tab is the box's: that is what is said.
    assert.deepEqual(spokenOf(view({ fix: { ...fix, tab: false }, grey: { word: 'ld', next: '' } }), 'teh wor'), { kind: 'word', word: 'world' });
    assert.equal(spokenOf(view({ fix: { ...fix, tab: false } }), 'I saw teh '), null);
  });
});

describe('the live region', () => {
  it('says a suggestion that has stood for 1.2 s, in a polite live region that cannot be seen but is not display:none', () => {
    const a = new Announcer(page.document);
    a.show({ kind: 'word', word: 'questions' });
    const r = live()!;
    assert.ok(r, 'the region is in the page');
    assert.equal(r.getAttribute('aria-live'), 'polite');
    assert.equal(r.getAttribute('role'), 'status');
    assert.equal(r.getAttribute('aria-atomic'), 'true');
    for (const [k, v] of Object.entries({ position: 'absolute', width: '1px', height: '1px', overflow: 'hidden', whiteSpace: 'nowrap' })) assert.equal((r.style as unknown as Record<string, string>)[k], v, k);
    assert.match(r.style.clip.replace(/,/g, ''), /rect\(0(px)? 0(px)? 0(px)? 0(px)?\)/);
    assert.notEqual(r.style.display, 'none');
    assert.notEqual(r.style.visibility, 'hidden');
    assert.ok(!r.hasAttribute('hidden'));
    mock.timers.tick(ANNOUNCE_MS - 1);
    assert.equal(said(), '', 'not before 1.2 s');
    mock.timers.tick(1);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
    a.destroy();
  });

  it('says a word typed wrong with the right one', () => {
    const a = new Announcer(page.document);
    a.show({ kind: 'fix', word: 'definitely', typed: 'definately' });
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'Correction: definitely for definately. Tab takes it.');
    a.destroy();
  });

  it('says nothing twice: the same suggestion standing on does not come again, a new one does', () => {
    const a = new Announcer(page.document);
    const w = { kind: 'word', word: 'questions' } as const;
    a.show(w);
    mock.timers.tick(ANNOUNCE_MS);
    const r = live()!;
    let changes = 0;
    new page.window.MutationObserver(() => changes++).observe(r, { childList: true, characterData: true, subtree: true });
    a.show({ ...w });
    mock.timers.tick(ANNOUNCE_MS * 3);
    a.show({ ...w });
    mock.timers.tick(ANNOUNCE_MS * 3);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
    assert.equal(r.textContent, 'Suggestion: questions. Tab takes it.');
    // Another word: said after its own 1.2 s.
    a.show({ kind: 'word', word: 'question' });
    mock.timers.tick(ANNOUNCE_MS - 1);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.', 'the old one stays until the new one is said');
    mock.timers.tick(1);
    assert.equal(said(), 'Suggestion: question. Tab takes it.');
    void changes;
    a.destroy();
  });

  it('does not say what changed before it had stood for 1.2 s (the clock starts again)', () => {
    const a = new Announcer(page.document);
    a.show({ kind: 'word', word: 'ques' });
    mock.timers.tick(ANNOUNCE_MS - 200);
    a.show({ kind: 'word', word: 'questions' });
    mock.timers.tick(ANNOUNCE_MS - 200);
    assert.equal(said(), '');
    mock.timers.tick(200);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
    a.destroy();
  });

  it('is cleared when what showed is hidden, and what was waiting is dropped', () => {
    const a = new Announcer(page.document);
    a.show({ kind: 'word', word: 'questions' });
    mock.timers.tick(ANNOUNCE_MS);
    assert.notEqual(said(), '');
    a.show(null);
    assert.equal(said(), '', 'emptied, so that a screen reader does not read it later');
    // The same word again, after it was hidden, is said again.
    a.show({ kind: 'word', word: 'questions' });
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
    // Hidden before 1.2 s: never said.
    a.show(null);
    a.show({ kind: 'word', word: 'other' });
    mock.timers.tick(ANNOUNCE_MS - 1);
    a.show(null);
    mock.timers.tick(ANNOUNCE_MS * 2);
    assert.equal(said(), '');
    a.destroy();
  });

  it('says nothing while an input method composes', () => {
    const box = page.document.createElement('textarea');
    page.document.body.append(box);
    const a = new Announcer(page.document);
    const stop = a.listen(box);
    a.show({ kind: 'word', word: 'questions' });
    box.dispatchEvent(new page.window.Event('compositionstart', { bubbles: true }));
    mock.timers.tick(ANNOUNCE_MS * 2);
    assert.equal(said(), '', 'what was waiting is dropped');
    a.show({ kind: 'word', word: 'questions' });
    mock.timers.tick(ANNOUNCE_MS * 2);
    assert.equal(said(), '', 'and nothing is announced while it goes on');
    box.dispatchEvent(new page.window.Event('compositionend', { bubbles: true }));
    a.show({ kind: 'word', word: 'questions' });
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
    stop();
    a.destroy();
  });

  it('uses your words', () => {
    const a = new Announcer(page.document, {
      labels: { suggestion: (w, k) => `Vorschlag: ${w}. Mit ${k} übernehmen.`, correction: (w, t, k) => `Statt ${t}: ${w}. ${k}.`, tab: () => 'Tabulator' },
    });
    a.show({ kind: 'word', word: 'Fragen' });
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'Vorschlag: Fragen. Mit Tabulator übernehmen.');
    a.show({ kind: 'fix', word: 'das', typed: 'dsa' });
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'Statt dsa: das. Tabulator.');
    a.destroy();
  });

  it('is one region for the page, taken away with the last announcer', () => {
    assert.equal(live(), null);
    const a = new Announcer(page.document);
    const b = new Announcer(page.document);
    assert.equal(page.document.querySelectorAll('[data-grayling-live]').length, 1);
    a.destroy();
    assert.ok(live(), 'another box still uses it');
    b.destroy();
    assert.equal(live(), null);
    // A second destroy changes nothing.
    b.destroy();
    const c = new Announcer(page.document);
    assert.ok(live());
    c.destroy();
    assert.equal(live(), null);
  });
});

// ---- in a box

const ans = (p: Partial<SuggestResponse>): SuggestResponse => ({ word: '', next: '', conf: 0.9, confNext: 0.9, show: true, showNext: true, plan: 'mix', ...p });
const fake = async (req: SuggestRequest): Promise<SuggestResponse | null> => {
  if (/ques$/.test(req.text)) return ans({ word: 'tions', next: ' about' });
  if (/\bdefinately $/.test(req.text)) return ans({ show: false, conf: 0, fix: { back: 11, typed: 'definately', word: 'definitely', conf: 0.9 } });
  return null;
};
const flush = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};
const box = (text = '') => {
  const el = page.document.createElement('textarea');
  el.value = text;
  page.document.getElementById('root')!.append(el);
  el.focus();
  el.setSelectionRange(text.length, text.length);
  return el;
};
/** Time passes in small steps with the promises settled between them (a timer that starts another needs the clock to move again). */
const advance = async (ms: number) => {
  for (let t = 0; t < ms; t += 5) {
    mock.timers.tick(5);
    await flush();
  }
};
const typeAndAsk = async (el: HTMLTextAreaElement, s: string) => {
  typeInto(el, s);
  await advance(DEBOUNCE_MS + 30);
};

describe('attach', () => {
  it('announces a suggestion after 1.2 s, once, and the chips and the grey text are hidden from a screen reader', async () => {
    const el = box('Hello ');
    at = attach(el, { send: fake });
    await typeAndAsk(el, 'ques');
    assert.ok(el.nextElementSibling?.classList.contains('grayling-mirror'), 'the grey text shows');
    assert.equal(el.nextElementSibling!.getAttribute('aria-hidden'), 'true');
    // (It showed some milliseconds ago: the 1.2 s are counted from then.)
    mock.timers.tick(ANNOUNCE_MS - 100);
    assert.equal(said(), '', 'not before 1.2 s');
    mock.timers.tick(100);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
    mock.timers.tick(10_000);
    assert.equal(said(), 'Suggestion: questions. Tab takes it.');
  });

  it('is cleared when the suggestion goes (Esc, or a letter that does not go on with it)', async () => {
    const el = box('Hello ');
    at = attach(el, { send: fake });
    await typeAndAsk(el, 'ques');
    mock.timers.tick(ANNOUNCE_MS);
    assert.notEqual(said(), '');
    press(el, 'Escape');
    await advance(DEBOUNCE_MS + 30);
    assert.equal(said(), '');
  });

  it('says a word typed wrong, and its chip is hidden from a screen reader too', async () => {
    const el = box('I saw ');
    at = attach(el, { send: fake });
    await typeAndAsk(el, 'definately ');
    const chip = page.document.querySelector('[data-grayling-chip]') as HTMLElement | null;
    assert.ok(chip, 'the chip shows');
    assert.equal(chip!.getAttribute('aria-hidden'), 'true');
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'Correction: definitely for definately. Tab takes it.');
  });

  it('says nothing while composing', async () => {
    const el = box('Hello ');
    at = attach(el, { send: fake });
    el.dispatchEvent(new page.window.Event('compositionstart', { bubbles: true }));
    await typeAndAsk(el, 'ques');
    mock.timers.tick(ANNOUNCE_MS * 2);
    assert.equal(said(), '');
  });

  it('has no region with `announce: false`', async () => {
    const el = box('Hello ');
    at = attach(el, { send: fake, announce: false });
    await typeAndAsk(el, 'ques');
    mock.timers.tick(ANNOUNCE_MS * 2);
    assert.equal(live(), null);
  });

  it('uses `labels.suggestion` and `labels.correction`, and takes the region away with the last detach', async () => {
    const a = box('Hello ');
    const b = box('Other ');
    const x = attach(a, { send: fake, labels: { suggestion: (w, k) => `${w} (${k})` } });
    at = attach(b, { send: fake });
    a.focus();
    a.setSelectionRange(a.value.length, a.value.length);
    await typeAndAsk(a, 'ques');
    mock.timers.tick(ANNOUNCE_MS);
    assert.equal(said(), 'questions (Tab)');
    assert.equal(page.document.querySelectorAll('[data-grayling-live]').length, 1, 'one region for the page');
    x.detach();
    assert.ok(live(), 'the other box still uses it');
    at.detach();
    at = null;
    assert.equal(live(), null, 'gone with the last detach');
  });
});
