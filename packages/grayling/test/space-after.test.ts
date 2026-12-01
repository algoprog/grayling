// The space after a word that Tab or → takes: every case of crates/grayling-typing/tests/golden/space_after_cases.json (the file the Rust
// `Suggester` runs too, in crates/grayling-typing/tests/space_after.rs): what the key puts in, what shows after it, and what the next keys do.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { SuggestCounts, SuggestResponse } from '../src/index.js';
import { addCounts, noCounts, spacedLang, takesBack, take, wantsSpace, type Gate, type Grey, type TakeCtx } from '../src/web/logic.js';
import { DEBOUNCE_MS, Suggester, type Adapter } from '../src/web/suggester.js';
import { check, eq, ok, report, sleep } from './harness.js';

interface Then { type?: string; paste?: string; back?: boolean; key?: string; before: string; saved?: number }
interface Case {
  name: string;
  before: string;
  after: string;
  answer: { word: string; next: string; lang?: string };
  setting?: boolean;
  key: string;
  insert: string;
  grey: Grey | null;
  then?: Then[];
}
const table = JSON.parse(readFileSync(join(process.cwd(), '../../crates/grayling-typing/tests/golden/space_after_cases.json'), 'utf8')) as { cases: Case[] };

const base: Gate = { enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: true };
const key = (k: string) => ({ key: k, shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, preventDefault() {}, stopPropagation() {} });
const settle = () => sleep(DEBOUNCE_MS + 25);

interface Rig {
  s: Suggester;
  text: () => string;
  caret: () => number;
  type(s: string): void;
  paste(s: string): void;
  back(): void;
  /** The box takes the last character away and puts `x` in, and is read once (what an input method that takes the key does). */
  swap(x: string): void;
  tally: () => SuggestCounts;
  fail: { replace: boolean };
}

/** The box as the case says, after its last character was typed and the engine answered for it. */
async function rigOf(c: Case): Promise<Rig> {
  const chars = Array.from(c.before);
  const last = chars.pop()!;
  const head = chars.join('');
  let text = head + c.after;
  let caret = head.length;
  const fail = { replace: false };
  let tally = noCounts();
  const adapter: Adapter = {
    place: 'chat',
    read: () => ({ before: text.slice(0, caret), after: text.slice(caret) }),
    insert: (s) => ((text = text.slice(0, caret) + s + text.slice(caret)), (caret += s.length)),
    replace: (a, z, w) => {
      if (fail.replace) return false;
      const tailLen = text.length - Math.max(caret, z);
      text = text.slice(0, a) + w + text.slice(z);
      caret = text.length - tailLen;
    },
    context: () => ({ reply: 'the reply', session: 's1' }),
  };
  const answer: SuggestResponse = { word: c.answer.word, next: c.answer.next, conf: 0.5, confNext: 0.5, show: true, showNext: !!c.answer.next, ...(c.answer.lang ? { lang: c.answer.lang } : {}) };
  const s = new Suggester(adapter, () => {}, {
    send: (req) => Promise.resolve(req.text === c.before && req.want !== 'fix' ? answer : null),
    gate: () => ({ ...base, spaceAfter: c.setting ?? true }),
    client: 'tab1',
    count: (x) => (tally = addCounts(tally, x)),
  });
  s.sync();
  await settle();
  text = text.slice(0, caret) + last + text.slice(caret);
  caret += last.length;
  s.sync();
  await settle();
  ok(!!s.grey, `${c.name}: the grey shows before the key`);
  return {
    s,
    text: () => text,
    caret: () => caret,
    type: (x) => {
      for (const ch of Array.from(x)) {
        text = text.slice(0, caret) + ch + text.slice(caret);
        caret += ch.length;
        s.sync();
      }
    },
    paste: (x) => {
      text = text.slice(0, caret) + x + text.slice(caret);
      caret += x.length;
      s.sync();
    },
    back: () => {
      text = text.slice(0, caret - 1) + text.slice(caret);
      caret--;
      s.sync();
    },
    swap: (x) => {
      text = text.slice(0, caret - 1) + x + text.slice(caret);
      caret += x.length - 1;
      s.sync();
    },
    tally: () => tally,
    fail,
  };
}

check('the table of cases: what Tab and → put in, what shows after them, and what the next keys do', async () => {
  let n = 0;
  for (const c of table.cases) {
    const r = await rigOf(c);
    const taken = r.s.key(key(c.key === 'right' ? 'ArrowRight' : 'Tab'));
    eq(taken, c.insert !== '', `${c.name}: the key was taken`);
    eq(r.text(), c.before + c.insert + c.after, `${c.name}: the text after the key`);
    eq(r.text().length - r.caret(), c.after.length, `${c.name}: the caret stays before the text after it`);
    eq(r.s.grey, c.grey, `${c.name}: what shows after the key`);
    n++;
    for (const t of c.then ?? []) {
      const q = await rigOf(c);
      q.s.key(key(c.key === 'right' ? 'ArrowRight' : 'Tab'));
      if (t.type !== undefined) q.type(t.type);
      else if (t.paste !== undefined) q.paste(t.paste);
      else if (t.back) q.back();
      else q.s.key(key(t.key === 'right' ? 'ArrowRight' : 'Tab'));
      await sleep(30);
      eq(q.text().slice(0, q.caret()), t.before, `${c.name}: ${JSON.stringify(t)}: the text before the caret`);
      eq(q.text().slice(q.caret()), c.after, `${c.name}: ${JSON.stringify(t)}: the text after the caret`);
      if (t.saved !== undefined) eq(q.tally().saved + q.tally().midSaved, t.saved, `${c.name}: ${JSON.stringify(t)}: keystrokes saved`);
      n++;
    }
  }
  ok(n >= 100, `${n} cases ran`);
});

const Q = 'Please let me know if you have any ques';
const plain = { word: 'tions', next: ' about' };

check('a space taken back is not a character put in, and one that stays is', async () => {
  const c: Case = { name: 'counts', before: Q, after: '', answer: plain, key: 'tab', insert: 'tions ', grey: { word: 'about', next: '' } };
  let r = await rigOf(c);
  r.s.key(key('Tab'));
  eq([r.tally().taken, r.tally().saved], [1, 4], 'five letters minus the key; the space is counted once it has stayed');
  r.type(',');
  await sleep(30);
  eq(r.tally().saved, 4, 'taken back: not counted');
  r = await rigOf(c);
  r.s.key(key('Tab'));
  r.type('x');
  await sleep(30);
  eq(r.tally().saved, 5, 'stayed: counted');
});

check('a replacement that fails leaves the space and counts it; a blur settles it', async () => {
  const c: Case = { name: 'fails', before: Q, after: '', answer: { word: 'tions', next: '' }, key: 'tab', insert: 'tions ', grey: null };
  let r = await rigOf(c);
  r.s.key(key('Tab'));
  r.fail.replace = true;
  r.type(',');
  await sleep(30);
  eq(r.text(), Q + 'tions ,', 'the space stays');
  eq(r.tally().saved, 5, 'and counts');
  r = await rigOf(c);
  r.s.key(key('Tab'));
  r.s.reset();
  eq(r.tally().saved, 5, 'a blur settles it');
});

check('a box that took the space back itself is read as the space gone', async () => {
  const c: Case = { name: 'box', before: Q, after: '', answer: { word: 'tions', next: '' }, key: 'tab', insert: 'tions ', grey: null };
  const r = await rigOf(c);
  r.s.key(key('Tab'));
  // (The Linux input method sees the key first: it puts the character in place of the space, and the box is then read.)
  r.swap(',');
  await sleep(30);
  eq(r.text(), Q + 'tions,', 'the space is gone');
  eq(r.tally().saved, 4, 'taken back: not counted');
});

check('a box slow to show the insertion still has its space taken back', async () => {
  let text = Q;
  let shown = Q;
  const adapter: Adapter = {
    place: 'chat',
    read: () => ({ before: shown, after: '' }),
    insert: (x) => ((text += x), void 0),
    replace: (a, z, w) => ((text = text.slice(0, a) + w + text.slice(z)), (shown = text), void 0),
    context: () => ({}),
  };
  const s = new Suggester(adapter, () => {}, {
    send: (req) => Promise.resolve(req.text === Q ? { word: 'tions', next: '', conf: 0.5, confNext: 0.5, show: true, showNext: false } : null),
    gate: () => ({ ...base, spaceAfter: true }),
    client: 'tab1',
  });
  s.sync();
  await settle();
  ok(!!s.grey, 'the grey shows');
  s.key(key('Tab'));
  eq(text, Q + 'tions ', 'put in');
  // The program still says the text as it was; then it catches up, and a comma is typed.
  s.sync();
  shown = text;
  s.sync();
  shown = text += ',';
  s.sync();
  await sleep(30);
  eq(text, Q + 'tions,', 'the space was taken back');
});

check('the rules as functions: wantsSpace, take, takesBack, spacedLang', () => {
  const ctx = (before: string, after = '', lang?: string, spaceAfter = true): TakeCtx => ({ before, after, lang, spaceAfter });
  ok(wantsSpace('lo', ctx('Hel')), 'a first word');
  ok(!wantsSpace('lo', ctx('Hel', '', undefined, false)), 'the setting off');
  ok(!wantsSpace('', ctx('Hel')), 'nothing put in');
  ok(!wantsSpace('lo', ctx('Hel', "'s")), "before an apostrophe");
  ok(!wantsSpace('lo', ctx('Hel', '’s')), 'before a right single quote');
  ok(!wantsSpace('lo', ctx('Hel', ' more')), 'before a space');
  ok(wantsSpace('lo', ctx('Hel', '\nmore')), 'before a line break: nothing on the line');
  ok(wantsSpace('lo', ctx('Hel', 'more')), 'before a letter');
  ok(!wantsSpace('lo', ctx('Hello wor', '', 'jpn_Jpan')), 'a language without spaces');
  ok(!wantsSpace('lo', ctx('Hello wor', '', 'THA')), 'a language without spaces, in capitals');
  ok(wantsSpace('lo', ctx('Hello wor', '', 'msa')), 'Malay is written with spaces (not Burmese my)');
  ok(!wantsSpace('lo', ctx('日本語wo')), 'no space before it and not the first word');
  ok(!wantsSpace('(', ctx('Hello ')), 'an opening bracket');
  ok(wantsSpace('end.', ctx('Hello ')), 'a period');
  eq(spacedLang(undefined), true, 'no language');
  eq(spacedLang('zho'), false, 'zho');
  eq(takesBack(',', undefined), true, 'comma');
  eq(takesBack(';', 'fra_Latn'), false, 'a semicolon in French');
  eq(takesBack(',', 'fra_Latn'), true, 'a comma in French');
  eq(takesBack(',,', undefined), false, 'two characters');
  eq(take({ word: 'tions', next: ' about' }, false), { insert: 'tions', grey: { word: ' about', next: '' }, space: false }, 'without a box: no space');
  eq(take({ word: 'tions', next: ' about' }, false, ctx(Q)), { insert: 'tions ', grey: { word: 'about', next: '' }, space: true }, 'Tab');
  eq(take({ word: 'tions', next: ' about' }, true, ctx(Q)), { insert: 'tions about ', grey: null, space: true }, '→');
  eq(take({ word: '', next: ' about' }, false, ctx('Hello')), { insert: ' about ', grey: null, space: true }, 'only the next word');
});

report('space-after.test.ts');
