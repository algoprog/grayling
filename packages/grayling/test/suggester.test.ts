// Hydor's tests of one text box's suggester (suggester.ts), ported to node:test: asking, showing, Tab, → and Esc, judging guesses,
// suggestions inside a text, and words typed wrong. The checks are the same ones, in the same groups.
import type { SuggestCounts, SuggestJudged, SuggestRequest, SuggestResponse } from '../src/index.js';
import { addCounts, chipsOf, noCounts, type Field, type Gate, type Mark, type View } from '../src/web/logic.js';
import { DEBOUNCE_MS, MAX_FLIGHT_MS, Suggester, type Adapter } from '../src/web/suggester.js';
import { check, eq, ok, report, sleep } from './harness.js';

const f = (before: string, after = '', more: Partial<Field> = {}): Field => ({ before, after, ...more });
// What the rules file declares at its top, which the controller's checks use too.
const on: Gate = { enabled: true, state: 'ready', where: { chat: true, docs: false, notes: true, other: true }, browser: true, midText: false, fixTypos: false, spaceAfter: false };
/** Everything on: suggestions inside a text, and words typed wrong. */
const all: Gate = { ...on, midText: true, fixTypos: true };
const ans = (p: Partial<SuggestResponse>): SuggestResponse => ({ word: '', next: '', conf: 0.5, confNext: 0.5, show: true, showNext: true, ...p });

// ---- one box
interface Box {
  adapter: Adapter;
  text: string;
  caret: number;
  focused: boolean;
}
function box(text = ''): Box & { type(s: string): void; back(): void; moveTo(n: number): void } {
  const b: Box & { type(s: string): void; back(): void; moveTo(n: number): void } = {
    text,
    caret: text.length,
    focused: true,
    adapter: {
      place: 'chat',
      read: () => (b.focused ? { before: b.text.slice(0, b.caret), after: b.text.slice(b.caret) } : null),
      insert: (s) => ((b.text = b.text.slice(0, b.caret) + s + b.text.slice(b.caret)), (b.caret += s.length)),
      replace: (a, z, w) => {
        const tailLen = b.text.length - Math.max(b.caret, z);
        b.text = b.text.slice(0, a) + w + b.text.slice(z);
        b.caret = b.text.length - tailLen;
      },
      context: () => ({ reply: 'the reply', session: 's1' }),
    },
    type: (s) => ((b.text = b.text.slice(0, b.caret) + s + b.text.slice(b.caret)), (b.caret += s.length)),
    back: () => ((b.text = b.text.slice(0, b.caret - 1) + b.text.slice(b.caret)), b.caret--),
    moveTo: (n) => (b.caret = n),
  };
  return b;
}
const key = (k: string, o: { shiftKey?: boolean } = {}) => ({ key: k, shiftKey: !!o.shiftKey, ctrlKey: false, metaKey: false, altKey: false, preventDefault() {}, stopPropagation() {} });

async function run() {
  const sent: SuggestRequest[] = [];
  let aborted = 0;
  let answer: SuggestResponse | null = ans({ word: 'orld', next: ' is' });
  const g = { gate: on };
  const shownLog: (string | null)[] = [];
  const mk = (b: ReturnType<typeof box>) =>
    new Suggester(b.adapter, (v) => shownLog.push(v.grey ? v.grey.word + '|' + v.grey.next : null), {
      send: (req, signal) => {
        sent.push(req);
        signal.addEventListener('abort', () => aborted++);
        return Promise.resolve(answer);
      },
      gate: () => g.gate,
      client: 'tab1',
    });
  const settle = () => sleep(DEBOUNCE_MS + 25);

  // typing asks once after a pause, and the letters of the grey word are used without asking again
  let b = box('Hello w');
  let s = mk(b);
  s.sync();
  await settle();
  eq(sent.length, 1, 'one request');
  eq(sent[0], { surface: 'chat', text: 'Hello w', client: 'tab1', reply: 'the reply', session: 's1' }, 'the request');
  eq(s.grey, { word: 'orld', next: ' is' }, 'shows the answer');
  b.type('o');
  s.sync();
  eq(s.grey, { word: 'rld', next: ' is' }, 'typing its letter keeps the rest');
  b.type('rld');
  s.sync();
  await settle();
  eq(sent.length, 1, 'no new request while its letters are typed');
  eq(s.grey, { word: '', next: ' is' }, 'the next word stays');
  // a different letter asks again
  b.type('x');
  s.sync();
  eq(s.grey, null, 'another letter clears it');
  await settle();
  eq(sent.length, 2, 'and asks again');
  eq(sent[1].text, 'Hello worldx', 'with the text so far');

  // fast typing: each keystroke cancels the request before, and only the last is sent
  sent.length = 0;
  aborted = 0;
  answer = ans({ word: 'lo', next: '' });
  b = box('He');
  s = mk(b);
  s.sync();
  b.type('l');
  s.sync();
  b.type('l');
  s.sync();
  await settle();
  eq(sent.map((r) => r.text), ['Hell'], 'one request for fast typing');

  // Backspace and caret moves clear and ask again
  b.back();
  s.sync();
  eq(s.grey, null, 'Backspace clears');
  await settle();
  eq(sent.at(-1)?.text, 'Hel', 'and asks for the shorter text');
  b.moveTo(1);
  s.sync();
  eq(s.grey, null, 'a caret move clears');
  await settle();
  const n = sent.length;
  b.moveTo(3);
  s.sync();
  await settle();
  eq(sent.length, n + 1, 'back at a word end it asks');

  // a slow answer for text that has changed is dropped
  sent.length = 0;
  b = box('ab');
  let release: (r: SuggestResponse | null) => void = () => {};
  s = new Suggester(b.adapter, (v) => shownLog.push(v.grey ? 'late:' + v.grey.word : null), {
    send: (req) => (sent.push(req), new Promise((res) => (release = res))),
    gate: () => g.gate,
    client: 'tab1',
  });
  s.sync();
  await settle();
  b.type('c');
  release(ans({ word: 'zzz' }));
  await sleep(5);
  eq(s.grey, null, 'a stale answer is not shown');

  // Tab, the arrow, Esc
  answer = ans({ word: 'orld', next: ' is' });
  b = box('Hello w');
  s = mk(b);
  s.sync();
  await settle();
  ok(s.key(key('Tab')), 'Tab is taken');
  eq(b.text, 'Hello world', 'Tab inserts the word');
  eq(s.grey, { word: ' is', next: '' }, 'the next word is now the grey word');
  answer = ans({ word: '', next: ' is' });
  await settle();
  eq(s.grey, { word: ' is', next: '' }, 'an answer that repeats it changes nothing');
  ok(s.key(key('Tab')), 'Tab again');
  eq(b.text, 'Hello world is', 'takes the next word');
  ok(!s.key(key('Tab', { shiftKey: true })), 'Shift+Tab is left alone');
  await settle();
  // nothing shown: Tab is left to the box
  answer = null;
  b = box('Hello w');
  s = mk(b);
  s.sync();
  await settle();
  ok(!s.key(key('Tab')), 'Tab with nothing shown is left alone');
  ok(!s.key(key('Escape')), 'Esc with nothing shown is left alone');
  // the arrow at the end takes both; mid-text it moves the caret
  answer = ans({ word: 'orld', next: ' is' });
  b = box('Hello w');
  s = mk(b);
  s.sync();
  await settle();
  ok(s.key(key('ArrowRight')), '→ at the end is taken');
  eq(b.text, 'Hello world is', '→ takes both');
  // Esc hides until the next word
  b = box('Hello w');
  answer = ans({ word: 'orld', next: ' is' });
  s = mk(b);
  s.sync();
  await settle();
  ok(s.key(key('Escape')), 'Esc is taken');
  eq(s.grey, null, 'Esc hides');
  sent.length = 0;
  b.type('o');
  s.sync();
  await settle();
  eq([s.grey, sent.length], [null, 0], 'more letters of the same word: still hidden, nothing asked');
  b.type(' ');
  s.sync();
  await settle();
  eq(sent.length, 1, 'a new word asks again');
  ok(!!s.grey, 'and shows');

  // turning the switches off clears what shows
  g.gate = { ...on, enabled: false };
  s.sync();
  b.type('a');
  s.sync();
  eq(s.grey, null, 'off clears it');
  g.gate = on;
  // a box that loses the focus shows nothing
  b.focused = false;
  s.sync();
  eq(s.grey, null, 'no caret, nothing shown');
  s.reset();
  // an answer of 204 / an error shows nothing and does not break
  answer = null;
  b = box('Hello w');
  s = mk(b);
  s.sync();
  await settle();
  eq(s.grey, null, 'nothing to show');
  s.reset();

  // ---- the counts: what each outcome adds, and what typing adds
  let tally: SuggestCounts = noCounts();
  const mkCounting = (b: ReturnType<typeof box>, gate = () => g.gate) =>
    new Suggester(b.adapter, () => {}, {
      send: () => Promise.resolve(answer),
      gate,
      client: 'tab1',
      count: (c) => (tally = addCounts(tally, c)),
    });
  const fresh = () => ((tally = noCounts()), (answer = ans({ word: 'orld', next: ' is' })));
  const say = (what: string, want: Partial<SuggestCounts>) => eq(tally, { ...noCounts(), ...want }, what);
  const typeIn = (b: ReturnType<typeof box>, s: Suggester, text: string) => {
    for (const c of text) (b.type(c), s.sync());
  };

  // typed through: each letter counts as typed; the whole word is right, and the next word is a new suggestion
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  say('a suggestion showing is counted once', { shown: 1 });
  typeIn(b, s, 'or');
  say('letters of it: typed, nothing decided', { shown: 1, typedChars: 2 });
  typeIn(b, s, 'ld');
  say('its last letter typed: right, and the next word is now the grey word', { shown: 2, typedThrough: 1, typedChars: 4 });
  typeIn(b, s, ' is');
  say('the next word typed through too', { shown: 2, typedThrough: 2, typedChars: 7 });
  answer = null;
  await settle();
  say('and nothing more', { shown: 2, typedThrough: 2, typedChars: 7 });
  s.reset();

  // wrong: a letter that differs; Backspace
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  answer = null;
  typeIn(b, s, 'x');
  say('a letter that differs is wrong', { shown: 1, wrong: 1, typedChars: 1 });
  typeIn(b, s, 'y');
  say('and only once', { shown: 1, wrong: 1, typedChars: 2 });
  s.reset();
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  answer = null;
  b.back();
  s.sync();
  say('Backspace is wrong (and is not typing)', { shown: 1, wrong: 1 });
  s.reset();

  // hidden without a verdict: Esc, a blur, a caret move, the switch turned off
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  ok(s.key(key('Escape')), 'Esc hides');
  typeIn(b, s, 'o');
  say('Esc: neither right nor wrong (the letter is typing)', { shown: 1, typedChars: 1 });
  s.reset();
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  b.focused = false;
  s.sync();
  b.focused = true;
  s.sync();
  say('a blur: neither', { shown: 1 });
  answer = null;
  b.moveTo(2);
  s.sync();
  b.type('x');
  say('a caret move, then typing it does not read as an answer: neither', { shown: 1 });
  s.reset();
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  answer = null;
  b.moveTo(3);
  s.sync();
  say('a caret move: neither', { shown: 1 });
  s.reset();
  fresh();
  b = box('Hello w');
  const gate2 = { on: true };
  s = mkCounting(b, () => ({ ...on, enabled: gate2.on }));
  s.sync();
  await settle();
  gate2.on = false;
  b.type('o');
  s.sync();
  say('switched off: neither, and nothing typed is counted', { shown: 1 });
  s.reset();

  // Tab and →: taken, the keystrokes saved, and what they insert is never counted as typed
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  ok(s.key(key('Tab')), 'Tab');
  answer = ans({ word: '', next: ' is' });
  s.sync();
  await settle();
  say('Tab: right, 3 keystrokes saved (4 characters, one key), the next word is a new suggestion, nothing typed', { shown: 2, taken: 1, saved: 3 });
  ok(s.key(key('Tab')), 'Tab again');
  s.sync();
  answer = null;
  await settle();
  say('the next word taken: 2 more saved, still nothing typed', { shown: 2, taken: 2, saved: 5 });
  s.reset();
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  answer = null;
  ok(s.key(key('ArrowRight')), '→');
  s.sync();
  await settle();
  say('→ takes the word and the next: two taken, one key pressed, 7 characters inserted', { shown: 2, taken: 2, saved: 6 });
  s.reset();

  // a suggestion replaced by another one: the first is neither
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  answer = ans({ word: 'ill', next: '' });
  b.type('o');
  s.sync();
  b.back();
  s.sync();
  await settle();
  say('wrong for the Backspace, then a new suggestion', { shown: 2, wrong: 1, typedChars: 1 });
  s.reset();

  // the 4-character rule: typing counts when a change adds 1 to 4 characters; a paste is not typing
  tally = noCounts();
  answer = null;
  b = box('Hello ');
  s = mkCounting(b);
  s.sync();
  b.type('abcd');
  s.sync();
  say('four at once', { typedChars: 4 });
  b.type('abcde');
  s.sync();
  say('five at once is a paste: not counted', { typedChars: 4 });
  b.type('é');
  s.sync();
  say('and typing goes on counting', { typedChars: 5 });
  b.back();
  s.sync();
  say('Backspace is not typing', { typedChars: 5 });
  s.reset();
  // a paste over a suggestion is not typing either, but what it is says it was not the suggestion
  fresh();
  b = box('Hello w');
  s = mkCounting(b);
  s.sync();
  await settle();
  answer = null;
  b.type('pasted text');
  s.sync();
  say('a paste of something else: wrong, not typed', { shown: 1, wrong: 1 });
  s.reset();
  // an input method's text is not counted
  tally = noCounts();
  b = box('Hello ');
  const ime = { ...b.adapter, read: () => ({ ...b.adapter.read()!, composing: true }) };
  s = new Suggester(ime, () => {}, { send: () => Promise.resolve(null), gate: () => g.gate, client: 'tab1', count: (c) => (tally = addCounts(tally, c)) });
  s.sync();
  b.type('ab');
  s.sync();
  say('while composing nothing is counted', {});
  s.reset();
}

/** A box whose requests are answered when the test says so, with what was judged. */
function slow(text: string) {
  const b = box(text);
  const sent: SuggestRequest[] = [];
  const answers: ((r: SuggestResponse | null) => void)[] = [];
  const judged: [string, number, boolean][] = [];
  const state = { aborted: 0, open: 0, most: 0, tally: noCounts() };
  const s = new Suggester(b.adapter, () => {}, {
    send: (req, signal) => {
      sent.push(req);
      state.open++;
      state.most = Math.max(state.most, state.open);
      signal.addEventListener('abort', () => (state.aborted++, state.open--));
      return new Promise((res) => answers.push((r) => (signal.aborted || state.open--, res(r))));
    },
    gate: () => on,
    client: 'tab1',
    count: (c) => (state.tally = addCounts(state.tally, c)),
    judge: (plan, conf, right) => judged.push([plan, conf, right]),
  });
  const type = (t: string) => {
    for (const c of t) (b.type(c), s.sync());
  };
  const settle = () => sleep(DEBOUNCE_MS + 25);
  const answer = async (r: SuggestResponse | null, i = answers.length - 1) => (answers[i](r), await sleep(5));
  s.sync();
  return { b, s, sent, judged, state, type, settle, answer };
}

const guess = (word: string, p: Partial<SuggestResponse> = {}) => ans({ word, plan: 'mix', conf: 0.5, next: '', showNext: false, ...p });
const hide = (word: string, conf = 0.05) => guess(word, { conf, show: false });

async function keeping() {
  // a burst of three letters during one slow request: the answer is used up by them and what is left shows
  let t = slow('Hello w');
  await t.settle();
  t.type('orl');
  await t.settle();
  eq([t.sent.length, t.state.most, t.state.aborted], [1, 1, 0], 'typing on does not stop the request, and no second one is sent');
  await t.answer(guess('orld'));
  eq(t.s.grey, { word: 'd', next: '' }, 'the rest of the late answer shows');
  eq(t.state.tally, { ...noCounts(), shown: 1, typedChars: 3 }, 'counted as shown, the three letters as typed');
  await t.settle();
  eq([t.sent.length, t.sent[1].text, t.state.most], [2, 'Hello worl', 1], 'then one request for the box as it is now');
  await t.answer(hide('d'));
  eq(t.s.grey, { word: 'd', next: '' }, 'a follow-up with nothing to show leaves the letters being typed');
  t.type('d');
  eq(t.state.tally.typedThrough, 1, 'typed through: right');
  t.s.reset();

  // a letter that does not match drops the answer and asks again
  t = slow('Hello w');
  await t.settle();
  t.type('x');
  await t.answer(guess('orld'));
  eq([t.s.grey, t.state.tally.shown], [null, 0], 'an answer that does not fit is dropped, and not counted');
  await t.settle();
  eq([t.sent.length, t.sent[1].text, t.state.aborted], [2, 'Hello wx', 0], 'and one request is sent');
  t.s.reset();

  // a follow-up with another word replaces what shows
  t = slow('Hello w');
  await t.settle();
  t.type('o');
  await t.answer(guess('orld'));
  await t.settle();
  await t.answer(guess('ods'));
  eq([t.s.grey?.word, t.state.tally.shown], ['ods', 2], 'a newer answer replaces the old rest');
  t.s.reset();

  // typing the letters of what shows while the follow-up is out does not stop it either
  t = slow('Hello w');
  await t.settle();
  t.type('o');
  await t.answer(guess('orld'));
  await t.settle();
  t.type('r');
  eq([t.s.grey?.word, t.state.aborted], ['ld', 0], 'the rest shows on, the follow-up stays out');
  await t.answer(guess('ld'));
  eq(t.s.grey?.word, 'ld', 'an older answer changes nothing that shows');
  await t.settle();
  eq([t.sent.length, t.sent[2].text], [3, 'Hello wor'], 'and the box as it is now is asked about');
  t.s.reset();

  // Backspace, a caret move, a blur and Esc make the request stale: it is stopped
  t = slow('Hello w');
  await t.settle();
  t.b.back();
  t.s.sync();
  eq(t.state.aborted, 1, 'Backspace stops it');
  await t.answer(guess('orld'), 0);
  eq(t.s.grey, null, 'and its answer is not shown');
  await t.settle();
  eq(t.sent.length, 2, 'one new request');
  t.b.moveTo(2);
  t.s.sync();
  eq(t.state.aborted, 2, 'a caret move stops it');
  t.b.moveTo(6);
  t.s.sync();
  await t.settle();
  t.s.reset();
  eq(t.state.aborted, 3, 'a blur stops it');
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.type('z');
  await t.settle();
  t.s.grey = { word: 'q', next: '' };
  t.s.key(key('Escape'));
  eq([t.state.aborted, t.s.grey], [1, null], 'Esc stops it');
  t.s.reset();

  // a request that hangs is given up on at a later keystroke
  t = slow('Hello w');
  await t.settle();
  const realNow = Date.now;
  Date.now = () => realNow() + MAX_FLIGHT_MS + 1;
  try {
    t.type('o');
  } finally {
    Date.now = realNow;
  }
  eq(t.state.aborted, 1, 'out too long: stopped');
  await t.settle();
  eq(t.sent.at(-1)?.text, 'Hello wo', 'and asked afresh');
  t.s.reset();

  // an answer before the box's own event was handled does not use the letter twice
  t = slow('Hello w');
  await t.settle();
  t.b.type('o');
  await t.answer(guess('orld'));
  t.s.sync();
  eq([t.s.grey?.word, t.state.tally.wrong, t.state.tally.typedChars], ['rld', 0, 1], 'read once');
  t.s.reset();
}

async function judging() {
  // a hidden guess, judged when the word is finished
  let t = slow('Hello w');
  await t.settle();
  await t.answer(hide('orld'));
  eq([t.s.grey, t.state.tally.shown], [null, 0], 'hidden: nothing shows');
  t.type('orld');
  eq(t.judged, [], 'not before the word is ended');
  t.type(' ');
  eq(t.judged[0], ['mix', 0.05, true], 'the word typed is the guess');
  t.s.reset();
  t = slow('Hello w');
  await t.settle();
  await t.answer(hide('orld'));
  t.type('ould.');
  eq(t.judged, [['mix', 0.05, false]], 'another word: wrong');
  t.s.reset();

  // one for each place in the word, a late one included, all judged together
  t = slow('Hello w');
  await t.settle();
  t.type('o');
  await t.answer(hide('orld', 0.1));
  await t.settle();
  await t.answer(hide('rld', 0.2));
  t.type('rld ');
  eq(t.judged, [['mix', 0.1, true], ['mix', 0.2, true]], 'the late guess and the next one');
  t.s.reset();
  // an answer that arrives once the word is already finished is judged at once
  t = slow('Hello w');
  await t.settle();
  t.type('as ');
  await t.answer(hide('orld'));
  eq(t.judged, [['mix', 0.05, false]], 'judged as it arrives');
  t.s.reset();

  // no verdict: a deletion, a caret move, a blur, a paste
  for (const [what, spoil] of [
    ['a deletion', (x: ReturnType<typeof slow>) => (x.type('ox'), x.b.back(), x.s.sync(), x.type('rld '))],
    ['a caret move', (x: ReturnType<typeof slow>) => (x.b.moveTo(2), x.s.sync(), x.b.moveTo(7), x.s.sync(), x.type('orld '))],
    ['a blur', (x: ReturnType<typeof slow>) => (x.s.reset(), x.s.sync(), x.type('orld '))],
    ['a paste', (x: ReturnType<typeof slow>) => (x.b.type('orld and more '), x.s.sync())],
  ] as const) {
    t = slow('Hello w');
    await t.settle();
    await t.answer(hide('orld'));
    spoil(t);
    eq(t.judged, [], `${what}: no verdict`);
    t.s.reset();
  }

  // shown: typed through and taken are right (once), something else is wrong
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.type('orld');
  eq(t.judged, [], 'typed through: not yet, the word may go on');
  t.type(' ');
  eq(t.judged, [['mix', 0.5, true]], 'typed through and ended: right');
  t.type('it ');
  eq(t.judged.length, 1, 'and only once');
  t.s.reset();
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.type('orldly ');
  eq(t.judged, [['mix', 0.5, false]], 'typed through, then a longer word: wrong');
  t.s.reset();
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.s.key(key('Tab'));
  t.type(' ');
  eq(t.judged, [['mix', 0.5, true]], 'Tab: right, once');
  t.s.reset();
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.type('a ');
  eq(t.judged, [['mix', 0.5, false]], 'another letter: wrong, once');
  t.s.reset();
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.b.back();
  t.s.sync();
  eq(t.judged, [], 'Backspace on a shown one: no verdict, as for a hidden one');
  t.s.reset();
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.b.moveTo(2);
  t.s.sync();
  eq(t.judged, [], 'a caret move on a shown one: no verdict');
  t.s.reset();
  // Esc hides a suggestion: its guess is still judged against the word typed
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld'));
  t.s.key(key('Escape'));
  t.type('orld ');
  eq(t.judged, [['mix', 0.5, true]], 'hidden with Esc, judged by the word');
  t.s.reset();
  // the next word, taken up as the grey word, is not judged
  t = slow('Hello w');
  await t.settle();
  await t.answer(guess('orld', { next: ' is', showNext: true }));
  t.type('orld is ');
  eq(t.judged, [['mix', 0.5, true]], 'only the word');
  t.s.reset();
}


/**
 * A box with everything a test needs to see: the requests sent (answered by `st.auto` at once, or left to the test: `answer`),
 * what was counted, judged and kept, and what was told to be drawn.
 */
function rig(text: string, gate: Gate = all, rest = 40) {
  const b = box(text);
  const sent: SuggestRequest[] = [];
  const open: ((r: SuggestResponse | null) => void)[] = [];
  const judged: unknown[] = [];
  const kept: string[] = [];
  const views: View[] = [];
  const st = { gate, tally: noCounts(), auto: undefined as ((req: SuggestRequest) => SuggestResponse | null) | undefined, now: 0, most: 0 };
  const s = new Suggester(b.adapter, (v) => views.push(v), {
    send: (req, signal) => {
      sent.push(req);
      st.now++;
      st.most = Math.max(st.most, st.now);
      signal.addEventListener('abort', () => st.now--);
      const a = st.auto?.(req);
      if (a !== undefined) return Promise.resolve(a).then((r) => (signal.aborted || st.now--, r));
      return new Promise((res) => open.push((r) => (signal.aborted || st.now--, res(r))));
    },
    gate: () => st.gate,
    client: 'tab1',
    count: (c) => (st.tally = addCounts(st.tally, c)),
    judge: (...j) => judged.push(j),
    keep: (w) => kept.push(w),
    rest,
  });
  const type = (t: string) => {
    for (const c of t) (b.type(c), s.sync());
  };
  const settle = (ms = DEBOUNCE_MS + 25) => sleep(ms);
  const answer = async (r: SuggestResponse | null, i = open.length - 1) => (open[i](r), await sleep(5));
  return { b, s, sent, st, judged, kept, views, type, settle, answer };
}
const fixAns = (back: number, typed: string, word: string, o: Partial<SuggestResponse['fix'] & object> = {}): SuggestResponse => ans({ show: false, word: '', next: '', conf: 0, ...{ fix: { back, typed, word, conf: 0.9, ...o } } });

async function inside() {
  const midGate: Gate = { ...on, midText: true };
  // a caret moved to a place inside a text asks for nothing; typing there does, with what follows
  let t = rig('Hello world today', midGate);
  t.st.auto = () => guess('es', { next: ' x', showNext: true });
  t.b.moveTo(5);
  t.s.sync();
  await t.settle();
  eq(t.sent.length, 0, 'a caret move inside a text: nothing asked');
  t.type('x');
  await t.settle();
  eq(t.sent, [{ surface: 'chat', text: 'Hellox', client: 'tab1', reply: 'the reply', session: 's1', after: ' world today' }], 'typing there asks, with the text after the caret');
  eq([t.s.grey, t.s.view.mid, t.s.view.grey], [{ word: 'es', next: '' }, true, { word: 'es', next: '' }], 'it shows as a word inside a text, with no next word');
  eq(t.st.tally, { ...noCounts(), midShown: 1, typedChars: 1 }, 'counted as shown inside a text');
  eq(t.judged, [], 'never judged');
  t.s.reset();

  // inside a word: nothing, unless a new word is begun before one
  t = rig('Hello world', midGate);
  t.st.auto = () => guess('es');
  t.b.moveTo(8);
  t.s.sync();
  t.type('a');
  await t.settle();
  eq(t.sent.length, 0, 'typing in the middle of a word: nothing');
  t.s.reset();
  t = rig('Hello world', midGate);
  t.st.auto = () => guess('ey');
  t.b.moveTo(6);
  t.s.sync();
  t.type('h');
  await t.settle();
  eq(t.sent.map((r) => [r.text, r.after, r.apart]), [['Hello h', 'world', true]], 'a new word put in before another: asks, with apart');
  eq(t.s.view.mid, true, 'and shows inside the text');
  t.s.reset();

  // Backspace starts over; so does a caret move
  t = rig('Hello x world', midGate);
  t.st.auto = () => null;
  t.b.moveTo(7);
  t.s.sync();
  t.b.back();
  t.s.sync();
  await t.settle();
  eq(t.sent.length, 0, 'Backspace: nothing typed there');
  t.type('y');
  await t.settle();
  eq(t.sent.length, 1, 'typing again asks');
  t.b.moveTo(3);
  t.s.sync();
  t.b.moveTo(7);
  t.s.sync();
  t.type('z');
  await t.settle();
  eq(t.sent.length, 2, 'a caret move away and back, then typing: asks');
  t.s.reset();

  // switched off in the settings
  t = rig('Hello world', on);
  t.st.auto = () => guess('es');
  t.b.moveTo(5);
  t.s.sync();
  t.type('x');
  await t.settle();
  eq([t.sent.length, t.s.grey], [0, null], 'Suggest inside a text off: nothing asked');
  t.s.reset();

  // typed through, taken, → left to the box, Esc
  t = rig('I li cats', midGate);
  t.st.auto = () => guess('e', { conf: 0.6 });
  t.b.moveTo(4);
  t.s.sync();
  t.type('k');
  await t.settle();
  eq(t.s.grey, { word: 'e', next: '' }, 'shows');
  t.type('e');
  eq([t.st.tally.midThrough, t.st.tally.typedThrough, t.st.tally.typedChars, t.judged.length], [1, 0, 2, 0], 'typed through: counted inside a text, typing counted as ever, no verdict judged');
  t.s.reset();
  t = rig('I li cats', midGate);
  t.st.auto = () => guess('ed');
  t.b.moveTo(4);
  t.s.sync();
  t.type('k');
  await t.settle();
  ok(!t.s.key(key('ArrowRight')), '→ is the box\'s inside a text');
  ok(t.s.key(key('Tab')), 'Tab takes it');
  eq(t.b.text, 'I liked cats', 'inserted');
  eq([t.st.tally.midTaken, t.st.tally.midSaved, t.st.tally.taken, t.st.tally.typedChars], [1, 1, 0, 1], 'counted inside a text; what Tab inserted is not typing');
  await t.settle();
  eq(t.sent.length, 2, 'and the word at the caret is asked again, as typing there');
  t.s.reset();
  t = rig('I li cats', midGate);
  t.st.auto = () => guess('ked');
  t.b.moveTo(4);
  t.s.sync();
  t.type('k');
  await t.settle();
  ok(t.s.key(key('Escape')), 'Esc is taken');
  eq(t.s.grey, null, 'hides it');
  t.type('e');
  await t.settle();
  eq([t.s.grey, t.sent.length], [null, 1], 'until the next word');
  t.type(' ');
  await t.settle();
  eq(t.sent.length, 2, 'a new word asks again');
  t.s.reset();

  // the end of a text is as it was, the keys too
  t = rig('Hello w', midGate);
  t.st.auto = () => guess('orld', { next: ' is', showNext: true });
  t.s.sync();
  await t.settle();
  eq([t.s.view.mid, t.s.grey, t.sent[0].after], [false, { word: 'orld', next: ' is' }, undefined], 'at the end: grey, with a next word, no after');
  ok(t.s.key(key('ArrowRight')), '→ at the end still takes it');
  eq(t.st.tally.taken, 2, 'counted as before');
  t.s.reset();
}

async function fixing() {
  const wants = (t: { sent: SuggestRequest[] }) => t.sent.map((r) => r.want ?? 'all');
  // an answer with a fix makes a mark, shown with its chip
  let t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  eq(t.s.view.marks, [{ start: 6, end: 9 }], 'the word is marked');
  eq(t.s.view.fix, { start: 6, end: 9, typed: 'teh', word: 'the', tab: true }, 'with its chip: Tab is its');
  eq([t.st.tally.fixShown, t.s.marks[0]?.left, t.s.marks[0]?.open], [1, 'I saw ', false], 'counted once, with what stood before it');
  t.s.reset();
  eq([t.s.view.marks, t.s.view.fix, t.s.marks.length], [[], null, 1], 'a blur hides the chip and the marks, and keeps them');
  t.s.sync();
  eq([t.s.view.marks.length, t.s.view.fix?.word], [1, 'the'], 'they show again on the focus');
  t.b.focused = false;
  t.s.sync();
  t.b.focused = true;
  t.s.sync();
  eq(t.st.tally.fixShown, 1, 'and are not counted again');
  t.s.reset();

  // an answer about text that has moved on is not taken
  t = rig('I saw teh', all);
  t.s.sync();
  await t.settle();
  t.type('x');
  await t.answer(fixAns(3, 'teh', 'the'));
  eq([t.s.marks.length, t.st.tally.fixShown], [0, 0], 'the word is no longer there as it was: ignored');
  t.s.reset();
  t = rig('I saw teh', all);
  t.s.sync();
  await t.settle();
  await t.answer(fixAns(5, 'teh', 'the'));
  eq(t.s.marks.length, 0, 'a place that is not where it says: ignored');
  t.s.reset();
  t = rig('I saw teh', all);
  t.s.sync();
  await t.settle();
  t.type(' ');
  await t.answer(fixAns(3, 'teh', 'the'));
  eq(t.s.marks.length, 1, 'text typed after it: still taken');
  t.s.reset();

  // someone who types fast: the answer tells of the word before the one being typed, each time, and it is marked once
  t = rig('I saw teh c', all);
  t.st.auto = (r) => fixAns(r.text.length - 6, 'teh', 'the');
  t.s.sync();
  await t.settle();
  eq([t.s.view.marks, t.s.view.fix?.word, t.s.view.fix?.tab], [[{ start: 6, end: 9 }], 'the', true], 'the word before is marked, its chip shows (nothing grey: Tab is its)');
  const first = t.s.marks[0];
  t.type('at');
  await t.settle();
  ok(t.s.marks.length === 1 && t.s.marks[0] === first, 'told again: the same mark, as it was');
  eq(t.st.tally.fixShown, 1, 'and counted once');
  t.s.reset();

  // an open mark goes when the answer says nothing about its word, even if it tells of another word
  t = rig('I saw teh beatif', all);
  t.st.auto = () => fixAns(6, 'beatif', 'beautiful', { open: true });
  t.s.sync();
  await t.settle();
  eq([t.s.marks.length, t.s.marks[0]?.open], [1, true], 'an open mark');
  t.st.auto = (r) => fixAns(r.text.length - 6, 'teh', 'the');
  t.type('y');
  await t.settle();
  eq(t.s.marks.map((m) => m.typed), ['teh'], 'the open mark is gone, the word before is marked');
  t.s.reset();

  // Tab puts it in, once, and keeps the caret
  t = rig('I saw teh cat', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.b.moveTo(7);
  t.s.sync();
  t.b.moveTo(9);
  t.s.sync();
  await t.settle(80);
  eq(wants(t), ['fix'], 'a caret that came to a word and rested asks for it once');
  ok(!!t.s.view.fix, 'its chip shows');
  t.st.auto = () => null;
  ok(t.s.key(key('Tab')), 'Tab is taken');
  eq([t.b.text, t.b.caret], ['I saw the cat', 9], 'the word is put in place and the caret stays at its end');
  eq([t.st.tally.fixTaken, t.st.tally.typedChars, t.s.marks.length, t.s.view.fix], [1, 0, 0, null], 'counted once, never as typing; the mark is gone');
  await t.settle();
  t.s.reset();
  t = rig('I saw teh cat', all);
  t.st.auto = () => fixAns(2, 'teh', 'the');
  t.b.moveTo(8);
  t.s.sync();
  await t.settle(80);
  ok(t.s.key(key('Tab')), 'Tab with the caret inside the word');
  eq([t.b.text, t.b.caret], ['I saw the cat', 9], 'the caret ends the word');
  t.s.reset();
  t = rig('I saw teh cat', all);
  t.st.auto = () => fixAns(7, 'teh', 'the');
  t.s.sync();
  await t.settle(80);
  ok(!!t.s.view.fix, 'the caret at the end of the line, the mark before: its chip');
  ok(t.s.key(key('Tab')), 'Tab');
  eq([t.b.text, t.b.caret], ['I saw the cat', 13], 'the caret stays after the text that followed');
  t.st.auto = () => ans({ word: 'x', show: true });
  t.s.sync();
  await t.settle();
  t.s.reset();

  // Tab asks again as after typing, so that grey text comes back
  t = rig('I saw teh', all);
  t.st.auto = (r) => (r.text === 'I saw teh' ? fixAns(3, 'teh', 'the') : guess(' cat'));
  t.s.sync();
  await t.settle();
  ok(t.s.key(key('Tab')), 'Tab');
  await t.settle();
  eq([t.sent.length, t.s.grey?.word], [2, ' cat'], 'asked again after the fix; its grey word shows');
  t.s.reset();

  // Esc keeps the word: counted, told, and never marked again here
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  ok(t.s.key(key('Escape')), 'Esc is taken by the chip');
  eq([t.kept, t.st.tally.fixKept, t.s.marks.length, t.s.view.fix, t.b.text], [['teh'], 1, 0, null, 'I saw teh'], 'kept: told, counted, nothing changed');
  t.type(' ');
  await t.settle();
  eq([t.s.marks.length, t.st.tally.fixShown], [0, 1], 'never marked again in this box');
  t.s.reset();
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  t.s.keep();
  eq([t.kept, t.st.tally.fixKept], [['teh'], 1], 'the chip\'s × does the same');
  t.s.reset();
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  t.s.accept();
  eq([t.b.text, t.st.tally.fixTaken], ['I saw the', 1], 'and a tap on the word does what Tab does');
  t.s.reset();

  // the words typed wrong are left alone when there is none
  t = rig('I saw the', all);
  t.st.auto = () => ans({ show: false, word: '' });
  t.s.sync();
  await t.settle();
  eq([t.s.marks.length, t.s.view.fix], [0, null], 'no fix: no mark');
  ok(!t.s.key(key('Tab')) && !t.s.key(key('Escape')), 'and the keys are the box\'s');
  t.s.reset();

  // an open mark: the word goes on, and a later answer with no fix takes it away; Tab replaces to the caret
  t = rig('I saw recie', all);
  t.st.auto = (r) => (r.text === 'I saw recie' ? fixAns(5, 'recie', 'receive', { open: true }) : ans({ show: false, word: '' }));
  t.s.sync();
  await t.settle();
  eq([t.s.marks[0]?.open, t.s.view.fix?.word], [true, 'receive'], 'an open mark');
  t.st.auto = undefined;
  t.type('v');
  eq(t.s.view.fix?.typed, 'recieve'.slice(0, 6), 'the word goes on: the mark stays on it');
  t.st.auto = () => fixAns(6, 'reciev', 'receive', { open: true });
  await t.settle();
  ok(t.s.key(key('Tab')), 'Tab');
  eq(t.b.text, 'I saw receive', 'an open mark is replaced up to the caret');
  t.s.reset();
  t = rig('I saw recie', all);
  t.st.auto = (r) => (r.text === 'I saw recie' ? fixAns(5, 'recie', 'receive', { open: true }) : ans({ show: false, word: '' }));
  t.s.sync();
  await t.settle();
  t.type('v');
  await t.settle();
  eq([t.s.marks.length, t.s.view.fix], [0, null], 'a new answer for the place with no fix takes an open mark away');
  t.s.reset();
  t = rig('I saw teh', all);
  t.st.auto = (r) => (r.text === 'I saw teh' ? fixAns(3, 'teh', 'the') : ans({ show: false, word: '' }));
  t.s.sync();
  await t.settle();
  t.type(' ');
  await t.settle();
  eq(t.s.marks.length, 1, 'a closed mark stays');
  t.s.reset();

  // marks survive typing elsewhere, the chip goes after six words, and a caret move passes them
  t = rig('I saw teh', all);
  t.st.auto = (r) => (r.text === 'I saw teh' ? fixAns(3, 'teh', 'the') : null);
  t.s.sync();
  await t.settle();
  t.type(' one two three four five six');
  eq(t.s.view.fix?.word, 'the', 'six words typed after it: its chip');
  eq(t.s.view.fix?.tab, true, 'and no grey word, so its Tab');
  t.type(' seven');
  eq([t.s.view.fix, t.s.view.marks.length], [null, 1], 'a seventh: no chip, the mark stays');
  t.b.moveTo(7);
  t.s.sync();
  eq(t.s.view.fix?.word, 'the', 'the caret in it: its chip again');
  t.b.moveTo(t.b.text.length);
  t.s.sync();
  eq(t.s.view.fix, null, 'the caret passed and far: none');
  t.b.text = 'Before. ' + t.b.text;
  t.b.caret = 12;
  t.s.sync();
  eq(t.s.view.marks, [{ start: 14, end: 17 }], 'typing before it moves the mark with its word');
  t.b.text = '';
  t.b.caret = 0;
  t.s.sync();
  eq([t.s.marks.length, t.s.view.marks], [0, []], 'a box emptied: the marks are dropped');
  t.s.reset();

  // the word changed: the mark is gone
  t = rig('I saw teh cat', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.b.moveTo(9);
  t.s.sync();
  await t.settle(80);
  eq(t.s.marks.length, 1, 'a mark');
  t.b.text = 'I saw teh. cat';
  t.s.sync();
  eq(t.s.marks.length, 1, 'punctuation after it does not change the word');
  t.b.text = 'I saw tehh. cat';
  t.s.sync();
  eq(t.s.marks.length, 0, 'the word changed: gone');
  t.s.reset();

  // the chip's Tab is the grey word's when the caret has gone on and a grey word shows
  t = rig('I saw teh cat an', all);
  t.st.auto = () => ans({ word: 'd', next: '', fix: { back: 10, typed: 'teh', word: 'the', conf: 0.9 } });
  t.s.sync();
  await t.settle();
  eq([t.s.view.grey?.word, t.s.view.fix?.word, t.s.view.fix?.tab], ['d', 'the', false], 'both show, the Tab is the grey word\'s');
  ok(t.s.key(key('Tab')), 'Tab');
  eq(t.b.text, 'I saw teh cat and', 'it takes the grey word');
  ok(t.s.marks.length === 1, 'the mark stays');
  t.s.reset();

  // an adapter that cannot replace
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  t.b.adapter.replace = () => false;
  t.s.accept();
  eq([t.b.text, t.st.tally.fixTaken, t.s.marks.length], ['I saw teh', 0, 0], 'nothing replaced: nothing counted, the mark goes');
  t.s.reset();

  // punctuation asks for a fix alone, through the same single flight
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(4, 'teh', 'the');
  t.s.sync();
  await t.settle();
  t.sent.length = 0;
  t.s.marks.length = 0;
  t.type('.');
  await t.settle();
  eq(wants(t), ['fix'], 'a full stop after a word: a fix alone');
  eq(t.sent[0].text, 'I saw teh.', 'with the text before the caret');
  eq(t.s.view.fix?.word, 'the', 'and its answer is a mark');
  t.s.reset();
  t = rig('I saw teh', all);
  t.s.sync();
  await t.settle();
  eq(wants(t), ['all'], 'the word at the end of a text, as before');
  t.type('.');
  await t.settle();
  eq([wants(t), t.st.most], [['all'], 1], 'a request is out: the fix waits for it');
  await t.answer(ans({ show: false, word: '' }));
  await t.settle();
  eq([wants(t), t.st.most], [['all', 'fix'], 1], 'and is asked for when it answers: never two at once');
  t.s.reset();
  t = rig('I saw teh', all);
  t.st.auto = () => null;
  t.s.sync();
  await t.settle();
  t.sent.length = 0;
  t.type(', and');
  await t.settle();
  eq(wants(t).filter((w) => w === 'fix').length <= 1, true, 'at most one fix for it (the word typed after it asks for the word)');
  t.s.reset();
  t = rig('I saw (teh', all);
  t.st.auto = () => null;
  t.s.sync();
  await t.settle();
  t.sent.length = 0;
  t.type(')');
  await t.settle();
  eq(wants(t), ['fix'], 'a closing bracket too');
  t.type(' ');
  t.type('"');
  await t.settle();
  eq(wants(t), ['fix'], 'a quote after a space is not after a word');
  t.s.reset();
  t = rig('I saw teh', { ...all, fixTypos: false });
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  t.type('.');
  await t.settle(80);
  eq([t.sent.filter((r) => r.want === 'fix').length, t.s.marks.length], [0, 0], 'Correct typos off: no fix asked, none taken');
  t.s.reset();

  // the caret at rest: once per word, only after a caret move
  const none = ans({ show: false, word: '' });
  t = rig('I saw teh cat', all);
  t.st.auto = () => none;
  t.b.moveTo(7);
  t.s.sync();
  await t.settle(20);
  eq(t.sent.length, 0, 'not before it has rested');
  await t.settle(60);
  eq(wants(t), ['fix'], 'rested in a word: asked');
  eq([t.sent[0].text, t.sent[0].after], ['I saw t', 'eh cat'], 'with the rest of the word');
  t.b.moveTo(11);
  t.s.sync();
  await t.settle(80);
  eq(t.sent.length, 2, 'another word: asked');
  t.b.moveTo(8);
  t.s.sync();
  await t.settle(80);
  eq(t.sent.length, 2, 'a word asked about before, at the same place: not again');
  t.b.moveTo(4);
  t.s.sync();
  t.b.moveTo(12);
  t.s.sync();
  await t.settle(80);
  eq(t.sent.length, 2, 'the caret that did not rest: nothing');
  t.b.moveTo(3);
  t.s.sync();
  t.b.moveTo(13);
  t.s.sync();
  await t.settle(80);
  eq(wants(t), ['fix', 'fix', 'all'], 'at the end of a text the word is asked for as usual (its answer holds the fix), not once more alone');
  t.s.reset();
  t = rig('I saw teh', all);
  t.st.auto = () => null;
  t.type(' x');
  await t.settle(80);
  eq(wants(t).filter((w) => w === 'fix').length, 0, 'typing is not a caret move: no rest request');
  t.s.reset();
  t = rig('I saw teh cat', all);
  t.st.auto = () => null;
  t.b.moveTo(7);
  t.s.sync();
  t.b.type('h');
  t.s.sync();
  await t.settle(80);
  eq(wants(t).filter((w) => w === 'fix').length, 0, 'typing after the move cancels the rest');
  t.s.reset();
  t = rig('I saw teh cat', { ...all, fixTypos: false });
  t.st.auto = () => null;
  t.b.moveTo(7);
  t.s.sync();
  await t.settle(80);
  eq(t.sent.length, 0, 'Correct typos off: the caret resting asks nothing');
  t.s.reset();

  // at the beginning of a word the caret is asked about as from inside it: that word, not the one before it
  t = rig('I saw teh cat', all);
  t.st.auto = () => fixAns(1, 'teh', 'the');
  t.b.moveTo(6);
  t.s.sync();
  await t.settle(80);
  eq([t.sent[0]?.text, t.sent[0]?.after], ['I saw t', 'eh cat'], 'the caret at the beginning of a word: the word it stands before');
  eq([t.s.view.marks, t.s.view.fix?.word, t.s.view.fix?.tab], [[{ start: 6, end: 9 }], 'the', true], 'and its answer is the mark there');
  ok(t.s.key(key('Tab')), 'Tab');
  eq(t.b.text, 'I saw the cat', 'puts the word in');
  t.s.reset();

  // the text its places are in is the box's as last read, also when what shows stays the same
  t = rig('A long beginning, and then I saw teh', all);
  t.st.auto = (r) => (/teh$/.test(r.text) ? fixAns(3, 'teh', 'the') : none);
  t.s.sync();
  await t.settle();
  const told = t.views.length;
  t.type(' ');
  eq([t.views.length, t.s.text, t.s.view.marks], [told, 'A long beginning, and then I saw teh ', [{ start: 33, end: 36 }]], 'nothing told, the text read');
  t.s.reset();

  // a selection hides the chip and keeps the marks (the selected text is in neither part), wherever it is
  t = rig('I saw teh cat', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.b.moveTo(9);
  t.s.sync();
  await t.settle(80);
  const read = t.b.adapter.read;
  for (const [a, z] of [[0, 3], [2, 8], [6, 9], [0, 13]]) {
    t.b.adapter.read = () => ({ before: t.b.text.slice(0, a), after: t.b.text.slice(z), selected: true, picked: t.b.text.slice(a, z) });
    t.s.sync();
    eq([t.s.view.fix, t.s.view.marks], [null, [{ start: 6, end: 9 }]], `a selection from ${a} to ${z}: no chip, the mark stays`);
  }
  t.b.adapter.read = read;
  t.s.sync();
  eq(t.s.view.fix?.word, 'the', 'and the caret back in the word: its chip again');
  t.s.reset();

  // a word that was asked about without an answer (the models are loading, the caret moved on first) is asked about again
  t = rig('I saw teh cat', all);
  t.st.auto = () => null;
  t.b.moveTo(7);
  t.s.sync();
  await t.settle(80);
  t.b.moveTo(1);
  t.s.sync();
  t.b.moveTo(8);
  t.s.sync();
  await t.settle(80);
  eq(t.sent.map((r) => r.text), ['I saw t', 'I saw te'], 'no answer: asked about again');
  t.s.reset();
  t = rig('I saw teh cat', all);
  t.b.moveTo(7);
  t.s.sync();
  await t.settle(80);
  t.b.moveTo(8);
  t.s.sync();
  await t.settle(80);
  eq([t.sent.length, t.st.most], [2, 1], 'the request dropped because the caret moved on: asked about again, and never two at once');
  t.s.reset();

  // a fix that waits for the request out is asked for once, and not at all when the word at the caret is asked for
  t = rig('I saw teh', all);
  t.s.sync();
  await t.settle();
  t.type('.');
  await t.settle();
  t.type(' ');
  await t.settle();
  await t.answer(none);
  await t.settle();
  eq(wants(t), ['all', 'all'], 'a space typed meanwhile: the word at the caret is asked for, whose answer has the fix');
  await t.answer(none);
  await t.settle();
  t.type('x');
  await t.settle();
  await t.answer(none);
  await t.settle();
  eq(wants(t), ['all', 'all', 'all'], 'and no fix alone is left over from it');
  t.s.reset();
  t = rig('I saw teh', all);
  t.s.sync();
  await t.settle();
  t.type('."');
  await t.settle();
  await t.answer(none);
  await t.settle();
  eq([wants(t), t.sent[1]?.text], [['all', 'fix'], 'I saw teh."'], 'more punctuation typed meanwhile: still asked for');
  t.s.reset();

  // Suggest inside a text off: a word typed inside a text is checked once it is ended, by a space too
  t = rig('I saw . Then', { ...all, midText: false });
  t.st.auto = () => fixAns(4, 'teh', 'the');
  t.b.moveTo(6);
  t.s.sync();
  t.type('teh');
  await t.settle();
  eq(t.sent.length, 0, 'the word at the caret is not asked for');
  t.type(' ');
  await t.settle();
  eq([wants(t), t.sent[0]?.text, t.s.view.fix?.word], [['fix'], 'I saw teh ', 'the'], 'a space after it asks for a fix alone');
  t.s.reset();

  // an open mark that goes on is one typo shown, and kept once however it goes on
  t = rig('I saw recie', all);
  t.st.auto = (r) => {
    const w = /\S+$/.exec(r.text)?.[0] ?? '';
    return w ? fixAns(w.length, w, 'receive', { open: true }) : fixAns(8, 'recieve', 'receive');
  };
  t.s.sync();
  await t.settle();
  t.type('v');
  await t.settle();
  t.type('e');
  await t.settle();
  t.type(' ');
  await t.settle();
  eq([t.st.tally.fixShown, t.s.marks.length, t.s.marks[0]?.open, t.s.marks[0]?.typed], [1, 1, false, 'recieve'], 'counted once, as one mark, closed when the word ends');
  t.s.reset();
  t = rig('I run kubern', all);
  t.st.auto = (r) => {
    const w = /\S+$/.exec(r.text)?.[0] ?? '';
    return w ? fixAns(w.length, w, 'cuberns', { open: true }) : none;
  };
  t.s.sync();
  await t.settle();
  ok(t.s.key(key('Escape')), 'Esc');
  t.type('e');
  await t.settle();
  t.type('tes');
  await t.settle();
  eq([t.kept, t.s.marks.length, t.st.tally.fixShown, t.st.tally.fixKept], [['kubern'], 0, 1, 1], 'an open word kept: not marked again however it goes on');
  t.s.reset();
  t = rig('I saw recie', all);
  t.st.auto = (r) => (/\s$/.test(r.text) ? none : fixAns(5, 'recie', 'receive', { open: true }));
  t.s.sync();
  await t.settle();
  t.type(' ');
  eq(t.s.marks.length, 1, 'an open mark, its word just ended');
  await t.settle();
  eq(t.s.marks.length, 0, 'and an answer about the ended word with no fix takes it away');
  t.s.reset();

  // marks the caret has left stay left: gone on from by more than six words, then back; or the focus back elsewhere
  t = rig('I saw teh', all);
  t.st.auto = (r) => (r.text === 'I saw teh' ? fixAns(3, 'teh', 'the') : none);
  t.s.sync();
  await t.settle();
  t.type(' a b c d e f g');
  t.b.text = t.b.text.slice(0, -4);
  t.b.caret -= 4;
  t.s.sync();
  eq([t.s.view.fix, t.s.view.marks.length], [null, 1], 'seven words on and two taken back: no chip again');
  t.s.reset();
  t = rig('I saw teh', all);
  t.st.auto = (r) => (r.text === 'I saw teh' ? fixAns(3, 'teh', 'the') : none);
  t.s.sync();
  await t.settle();
  t.type(' one two');
  eq(t.s.view.fix?.word, 'the', 'its chip');
  t.b.focused = false;
  t.s.sync();
  t.b.focused = true;
  t.s.sync();
  eq(t.s.view.fix?.word, 'the', 'the focus gone and back at the same place: its chip again');
  t.b.focused = false;
  t.s.sync();
  t.b.focused = true;
  t.b.moveTo(13);
  t.s.sync();
  eq([t.s.view.fix, t.s.view.marks.length], [null, 1], 'the focus back at another place: the mark alone');
  t.s.reset();

  // one chip at a time inside a text: a word typed wrong comes first, and Tab is for what shows
  t = rig('I saw . Then', all);
  t.st.auto = (r) => (/teh $/.test(r.text) ? ans({ word: 'cat', next: '', fix: { back: 4, typed: 'teh', word: 'the', conf: 0.9 } }) : /c$/.test(r.text) ? guess('at') : none);
  t.b.moveTo(6);
  t.s.sync();
  t.type('teh ');
  await t.settle();
  eq([t.s.grey, t.s.view.fix?.tab, t.st.tally.midShown], [null, true, 0], 'right after a word typed wrong: no word inside the text, and none counted');
  t.type('c');
  await t.settle();
  eq([t.s.grey?.word, t.s.view.mid, t.s.view.fix?.tab, t.st.tally.midShown], ['at', true, false, 1], 'a letter on: the word inside the text has Tab');
  eq([chipsOf(t.s.view).fix, chipsOf(t.s.view).mid?.word], [null, 'at'], 'and the one chip');
  ok(t.s.key(key('Tab')), 'Tab');
  eq(t.b.text, 'I saw teh cat. Then', 'takes it');
  eq([chipsOf(t.s.view).fix?.word, t.s.view.fix?.tab], ['the', true], 'and the chip of the word typed wrong is back');
  ok(t.s.key(key('Tab')), 'Tab');
  eq([t.b.text, t.b.caret], ['I saw the cat. Then', 13], 'puts it right, the caret where it was');
  t.s.reset();
  eq(chipsOf({ grey: { word: 'a', next: '' }, mid: false, marks: [], fix: { start: 0, end: 1, typed: 'x', word: 'y', tab: false } }).fix?.word, 'y', 'beside grey text at the end of a text its chip stays');

  // a new word put in before another is still that after a fix in it
  t = rig('I saw world', all);
  t.st.auto = (r) => (/teh $/.test(r.text) ? fixAns(4, 'teh', 'the') : none);
  t.b.moveTo(6);
  t.s.sync();
  t.type('teh ');
  await t.settle();
  ok(t.s.key(key('Tab')), 'Tab');
  t.type('b');
  await t.settle();
  eq([t.b.text, t.sent.at(-1)?.text, t.sent.at(-1)?.after, t.sent.at(-1)?.apart], ['I saw the bworld', 'I saw the b', 'world', true], 'the word that follows is still another word (apart)');
  t.s.reset();

  // a key that comes before the change it follows is read is not taken for a chip that has gone
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  t.b.type('x');
  ok(!t.s.key(key('Tab')) && !t.s.key(key('Escape')), 'the word is no longer there: the keys are the box\'s');
  eq([t.b.text, t.st.tally.fixTaken, t.st.tally.fixKept], ['I saw tehx', 0, 0], 'and nothing is put in');
  t.s.reset();

  // switched off while they show
  t = rig('I saw teh', all);
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  t.st.gate = { ...all, fixTypos: false };
  t.s.sync();
  eq([t.s.marks.length, t.views.at(-1)?.fix, t.views.at(-1)?.marks], [0, null, []], 'Correct typos off, with no other change: marks and chip go at once');
  t.s.reset();
  t = rig('I li cats', all);
  t.st.auto = () => guess('ked');
  t.b.moveTo(4);
  t.s.sync();
  t.type('k');
  await t.settle();
  eq(t.s.view.mid, true, 'a word inside a text');
  t.st.gate = { ...all, midText: false };
  t.s.sync();
  eq([t.s.grey, t.views.at(-1)?.mid], [null, false], 'Suggest inside a text off: it goes at once');
  t.s.reset();

  // the settings turned off drop the marks
  const g = { v: all };
  t = rig('I saw teh', all);
  t.st.gate = g.v;
  t.st.auto = () => fixAns(3, 'teh', 'the');
  t.s.sync();
  await t.settle();
  eq(t.s.marks.length, 1, 'a mark');
  t.st.gate = { ...all, fixTypos: false };
  t.b.type(' ');
  t.s.sync();
  eq([t.s.marks.length, t.s.view.fix, t.s.view.marks], [0, null, []], 'Correct typos turned off: every mark goes');
  t.s.reset();

  // never more than 20 marks, the oldest go
  t = rig('', all);
  const words = Array.from({ length: 22 }, (_, i) => `w${String.fromCharCode(97 + i)}x`);
  t.st.auto = (r) => {
    const w = r.text.split(' ').pop()!;
    return w ? fixAns(w.length, w, w + 'y') : null;
  };
  for (const w of words) {
    t.type(w);
    await t.settle();
    t.type(' ');
  }
  eq([t.s.marks.length, t.s.marks[0]?.typed, t.s.marks.at(-1)?.typed], [20, 'wcx', 'wvx'], 'twenty marks: the oldest go');
  t.s.reset();
}

check('one box: asking, showing, Tab, → and Esc', run);
check('a request under way: typing on, a slow answer', keeping);
check('judging guesses, shown or not', judging);
check('suggestions inside a text', inside);
check('words typed wrong', fixing);

report('suggester');
