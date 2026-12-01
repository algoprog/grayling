// Hydor's tests of word suggestions' rules (logic.ts), ported to node:test. The checks are the same ones, in the same groups.
import type { SuggestCounts, SuggestJudged, SuggestResponse } from '../src/index.js';
import { addCounts, addVerdict, afterSpace, allowed, atWordEnd, backspaced, binOf, caretAtWord, charCount, chipsOf, consume, currentMark, diffLetters, findMark, fixOwnsTab, fixRequestOf, greyOf, guessOf, hasCounts, hasJudged, intoWord, judgeTyped, leftBehind, mergeJudged, midRequestOf, moveSpot, noCounts, placeMarks, placeOf, punctAfterWord, requestOf, savedBy, seamOf, spaceAfterWord, splitCounts, spotOf, startsWord, summarise, takeAll, takenCounts, takeWord, toMid, typedBetween, typedChars, verdictOf, wordAround, wordEnded, type Field, type Gate, type Mark, type PlaceState, type View } from '../src/web/logic.js';
import { check, eq, ok, report } from './harness.js';

const f = (before: string, after = '', more: Partial<Field> = {}): Field => ({ before, after, ...more });

const on: Gate = { enabled: true, state: 'ready', where: { chat: true, docs: false, notes: true, other: true }, browser: true, midText: false, fixTypos: false, spaceAfter: false };
/** Everything on: suggestions inside a text, and words typed wrong. */
const all: Gate = { ...on, midText: true, fixTypos: true };

const ans = (p: Partial<SuggestResponse>): SuggestResponse => ({ word: '', next: '', conf: 0.5, confNext: 0.5, show: true, showNext: true, ...p });

const mk = (typed: string, left: string, o: Partial<Mark> = {}): Mark => ({ typed, word: 'x', conf: 0.9, open: false, left, at: 1, ...o });

check('when to ask', () => {
  ok(atWordEnd(f('Hello wor')), 'at the end of a word');
  ok(atWordEnd(f('Hello ')), 'after a space');
  ok(atWordEnd(f('Hello\n')), 'after a newline');
  ok(atWordEnd(f('Γειά σου Κό')), 'a Greek word');
  ok(atWordEnd(f('日本語')), 'a word of another script');
  ok(atWordEnd(f("don'")), 'an apostrophe inside a word');
  ok(!atWordEnd(f('')), 'no text');
  ok(!atWordEnd(f('   ')), 'only spaces');
  ok(!atWordEnd(f('Hello.')), 'after punctuation');
  ok(!atWordEnd(f('Hello', ' there')), 'more text on the line');
  ok(!atWordEnd(f('Hel', 'lo')), 'mid-word');
  ok(atWordEnd(f('Hello wor', '\nnext line')), 'more text only on later lines');
  ok(!atWordEnd(f('Hello wor', '', { composing: true })), 'while an input method composes');
  ok(!atWordEnd(f('Hello wor', '', { selected: true })), 'a selection');
  ok(!atWordEnd(f('look at @src/ma')), 'an @file being picked');
  ok(!atWordEnd(f('/comp')), 'a /command being picked');
  ok(!atWordEnd(f('see https://exam')), 'an address');
  ok(atWordEnd(f('either and/or')), 'a slash inside a word');
  ok(atWordEnd(f('@src/main.ts and then ')), 'after a space once the file is done');
  ok(startsWord(f('a ')) && !startsWord(f('a')), 'a new word begins after whitespace');
});

check('the switches', () => {
  ok(allowed(on, 'chat'), 'allowed when on');
  ok(!allowed(on, 'docs'), 'a place turned off');
  ok(!allowed({ ...on, enabled: false }, 'chat'), 'turned off');
  ok(!allowed({ ...on, browser: false }, 'chat'), 'off in this browser');
  ok(!allowed({ ...on, state: 'setting-up' }, 'chat'), 'still setting up');
  ok(!allowed({ ...on, state: 'waiting' }, 'chat'), 'not set up yet: only the focus (warm) starts it');
  ok(!allowed({ ...on, state: 'failed' }, 'chat'), 'failed');
  ok(!allowed({ ...on, state: undefined }, 'chat'), 'status not known yet');
  ok(allowed({ ...on, state: 'starting' }, 'chat'), 'loading');
});

check('what is sent', () => {
  const long = 'x'.repeat(2500);
  const r1 = requestOf('chat', f(long), { reply: long, prev: 'before', session: 'k1' }, 'c1');
  eq([r1.surface, r1.text.length, r1.reply?.length, r1.prev, r1.session, r1.client], ['chat', 2000, 2000, 'before', 'k1', 'c1'], 'a message');
  const r2 = requestOf('docs', f('ab'), { doc: 'the document', reply: 'no' }, 'c1');
  eq([r2.surface, r2.doc, r2.reply, r2.session], ['doc', 'the document', undefined, undefined], 'a document');
  const r3 = requestOf('notes', f('ab'), { reply: 'no', doc: 'no' }, 'c1');
  eq([r3.surface, r3.reply, r3.doc], ['text', undefined, undefined], 'a note');
});

check('what an answer shows', () => {
  eq(greyOf(ans({ word: 'ld', next: ' is' })), { word: 'ld', next: ' is' }, 'word and next');
  eq(greyOf(ans({ word: 'ld', next: ' is', showNext: false })), { word: 'ld', next: '' }, 'next not shown');
  eq(greyOf(ans({ word: 'ld', next: ' is', show: false, showNext: false })), null, 'not shown');
  eq(greyOf(ans({ word: '', next: ' is' })), { word: '', next: ' is' }, 'only the next word');
  eq(afterSpace({ word: '', next: ' 100' }, 'at gain '), { word: '100', next: '' }, 'after a typed space, no second space: the next word becomes the word');
  eq(afterSpace({ word: ' the', next: ' end' }, 'to '), { word: 'the', next: ' end' }, 'after a typed space, the word loses its leading space');
  eq(afterSpace({ word: 'ld', next: ' is' }, 'wor'), { word: 'ld', next: ' is' }, 'mid-word: unchanged');
  eq(afterSpace({ word: '', next: ' ' }, 'a '), null, 'nothing but whitespace: nothing to show');
  eq(greyOf(ans({ word: '', next: '' })), null, 'nothing');
  eq(greyOf(null), null, 'no content');
});

check('typing the grey letters', () => {
  eq(consume({ word: 'orld', next: ' is' }, 'o'), { word: 'rld', next: ' is' }, 'one letter');
  eq(consume({ word: 'orld', next: ' is' }, 'or'), { word: 'ld', next: ' is' }, 'two letters');
  eq(consume({ word: 'orld', next: ' is' }, 'orld'), { word: '', next: ' is' }, 'the whole word leaves the next word, dim');
  eq(consume({ word: 'orld', next: ' is' }, 'orld '), { word: 'is', next: '' }, 'and its space');
  eq(consume({ word: 'orld', next: ' is' }, 'orld i'), { word: 's', next: '' }, 'and the next word begun is the word being typed');
  eq(consume({ word: 'orld', next: '' }, 'orld'), null, 'all typed');
  eq(consume({ word: 'orld', next: ' is' }, 'a'), undefined, 'another letter');
  eq(consume({ word: 'orld', next: ' is' }, 'O'), undefined, 'another case');
  eq(consume({ word: 'orld', next: '' }, ''), { word: 'orld', next: '' }, 'nothing typed');
});

check('what is taken', () => {
  eq(takeWord({ word: 'orld', next: ' is' }), { insert: 'orld', grey: { word: ' is', next: '' } }, 'Tab takes the word; the next becomes the word');
  eq(takeWord({ word: 'orld', next: '' }), { insert: 'orld', grey: null }, 'Tab, no next');
  eq(takeWord({ word: '', next: ' is' }), { insert: ' is', grey: null }, 'Tab on only the next word');
  eq(takeAll({ word: 'orld', next: ' is' }), 'orld is', 'the arrow takes both');
});

check('what was typed', () => {
  eq(typedBetween(f('ab'), f('abc')), 'c', 'a letter');
  eq(typedBetween(f('ab'), f('ab')), '', 'nothing');
  eq(typedBetween(f('abc'), f('ab')), null, 'Backspace');
  eq(typedBetween(f('ab', 'x'), f('abc', 'x')), 'c', 'typed before text that follows');
  eq(typedBetween(f('ab', 'x'), f('abc', 'y')), null, 'the text after changed');
  eq(typedBetween(null, f('a')), null, 'no earlier state');
});

check('the counts: what typing and Tab did to the suggestion showing, and what was typed', () => {
  eq(typedChars('a'), 1, 'one letter typed');
  eq(typedChars('abcd'), 4, 'four characters at once still count');
  eq(typedChars('abcde'), 0, 'five at once is a paste or dictation');
  eq(typedChars(''), 0, 'nothing grew');
  eq(typedChars(null), 0, 'not a growth (Backspace, a caret move)');
  eq(typedChars('日本語'), 3, 'characters, not code units');
  eq(typedChars('😀😀😀😀'), 4, 'an emoji is one');
  eq(charCount('😀a'), 2, 'characters of a text');
  eq(savedBy('orld'), 3, 'the characters it inserted minus the key');
  eq(savedBy('a'), 0, 'one character saves nothing');
  eq(savedBy(''), 0, 'never below zero');
  eq(takenCounts({ word: 'orld', next: ' is' }, 'orld', false), { ...noCounts(), shown: 0, taken: 1, typedThrough: 0, wrong: 0, saved: 3, typedChars: 0 }, 'Tab takes one word');
  eq(takenCounts({ word: 'orld', next: ' is' }, 'orld is', true), { ...noCounts(), shown: 1, taken: 2, typedThrough: 0, wrong: 0, saved: 6, typedChars: 0 }, '→ takes two: the next was shown too, and one key saved the rest');
  eq(takenCounts({ word: 'orld', next: '' }, 'orld', true), { ...noCounts(), shown: 0, taken: 1, typedThrough: 0, wrong: 0, saved: 3, typedChars: 0 }, '→ with no next word takes one');
  eq(takenCounts({ word: '', next: ' is' }, ' is', false), { ...noCounts(), shown: 0, taken: 1, typedThrough: 0, wrong: 0, saved: 2, typedChars: 0 }, 'Tab on only the next word');
  const shows = { word: 'orld', next: ' is' };
  eq(judgeTyped(shows, 'o'), { through: 0, fresh: false, wrong: false }, 'a letter of it');
  eq(judgeTyped(shows, 'orld'), { through: 1, fresh: true, wrong: false }, 'the whole word: right, and the next word is now the grey word');
  eq(judgeTyped(shows, 'orld '), { through: 1, fresh: true, wrong: false }, 'the word and its space');
  eq(judgeTyped(shows, 'orld is'), { through: 2, fresh: true, wrong: false }, 'both words in one change');
  eq(judgeTyped(shows, 'x'), { through: 0, fresh: false, wrong: true }, 'another letter is wrong');
  eq(judgeTyped(shows, 'orx'), { through: 0, fresh: false, wrong: true }, 'a letter that differs inside it');
  eq(judgeTyped({ word: 'orld', next: '' }, 'orld'), { through: 1, fresh: false, wrong: false }, 'the last word typed through');
  eq(judgeTyped({ word: '', next: ' is' }, ' '), { through: 0, fresh: false, wrong: false }, 'only the next word showing: its first character');
  eq(judgeTyped({ word: '', next: ' is' }, ' is'), { through: 1, fresh: false, wrong: false }, 'only the next word showing: all of it');
  ok(backspaced(f('abc'), f('ab')) && backspaced(f('abc', 'x'), f('a', 'x')), 'Backspace, and Ctrl+Backspace');
  ok(!backspaced(f('abc'), f('abcd')) && !backspaced(f('abc', 'x'), f('ab', 'xy')) && !backspaced(f('abc'), f('xy')) && !backspaced(null, f('a')), 'not a deletion before the caret');
  eq(addCounts(noCounts(), { shown: 2, saved: 5 }), { ...noCounts(), shown: 2, taken: 0, typedThrough: 0, wrong: 0, saved: 5, typedChars: 0 }, 'counts add up');
  ok(!hasCounts(noCounts()) && hasCounts(addCounts(noCounts(), { wrong: 1 })), 'whether anything was counted');
  eq(splitCounts(noCounts()), [], 'nothing to send');
  eq(splitCounts({ ...noCounts(), typedChars: 12000, saved: 7 }, 5000).map((c) => [c.typedChars, c.saved]), [[5000, 7], [5000, 0], [2000, 0]], 'no count above the cap in one piece');
  eq(summarise({ ...noCounts(), shown: 10, taken: 3, typedThrough: 2, wrong: 5, saved: 30, typedChars: 70 }), { saved: 30, savedShare: 30, right: 5, judged: 10, rightShare: 50, taken: 3 }, 'the numbers shown');
  eq(summarise(noCounts()), { saved: 0, savedShare: 0, right: 0, judged: 0, rightShare: 0, taken: 0 }, 'no division by nothing');
});

check('judging guesses, shown or not', () => {
  eq(guessOf(f('Hello w'), ans({ word: 'orld', conf: 0.05, show: false, plan: 'mix' })), { base: f('Hello w'), word: 'orld', plan: 'mix', conf: 0.05 }, 'a hidden word is a guess');
  eq(guessOf(f('Hello '), ans({ word: ' world', conf: 0.2, plan: 'llm' }))?.word, 'world', 'after a space, without the space');
  eq([guessOf(f('Hello'), ans({ word: '', plan: 'mix' })), guessOf(f('a'), ans({ word: 'b', conf: 0, plan: 'mix' })), guessOf(f('a'), ans({ word: 'b' })), guessOf(f('a'), null)], [null, null, null, null], 'no word, no confidence, no plan, no answer: nothing to judge');
  eq([verdictOf('orld', ''), verdictOf('orld', 'or'), verdictOf('orld', 'orld')], [undefined, undefined, undefined], 'still typing the word');
  eq([verdictOf('orld', 'orld '), verdictOf('orld', 'orld.'), verdictOf('orld', 'orld\n')], [true, true, true], 'typed, and ended');
  eq([verdictOf('orld', 'orlds'), verdictOf('orld', "orld'")], [false, false], 'a longer word is another word');
  eq([verdictOf('orld', 'ork'), verdictOf('orld', 'ork '), verdictOf('orld', 'or '), verdictOf('orld', ' ')], [undefined, false, false, false], 'another word: wrong once it is finished');
  eq([verdictOf('ld,', 'ld,'), verdictOf('ld,', 'ld, '), verdictOf('.g.', '.g.')], [undefined, true, undefined], 'punctuation inside the guess is part of it');
  eq([binOf(0), binOf(0.024), binOf(0.025), binOf(0.5), binOf(1), binOf(-1)], [0, 0, 1, 20, 39, 0], 'bins of 0.025');
  const j1: SuggestJudged = {};
  ok(!hasJudged(j1), 'nothing judged');
  addVerdict(j1, 'mix', 0.3, true);
  addVerdict(j1, 'mix', 0.3, false);
  const j2: SuggestJudged = {};
  addVerdict(j2, 'mix', 0.3, true);
  addVerdict(j2, 'slm', 0.9, false);
  mergeJudged(j1, j2);
  ok(hasJudged(j1), 'something judged');
  eq([j1.mix?.total[12], j1.mix?.right[12], j1.slm?.total[36], j1.slm?.right[36], j1.llm, j1.mix?.total.length], [3, 2, 1, 0, undefined, 40], 'counts per plan and bin');
});

check('inside a text: where a suggestion goes', () => {
  const midOn = { typed: true, seam: false };
  eq([spotOf(f('Hello wor'), midOn), spotOf(f('Hello '), midOn), spotOf(f('Hello wor', '\nnext line'), midOn)], ['end', 'end', 'end'], 'nothing more on the line: the end, as before');
  eq(spotOf(f('Hello wor', ' there'), midOn), 'mid', 'text after the caret, after typing there: inside');
  eq(spotOf(f('Hello wor', ' there'), { typed: false, seam: false }), null, 'inside a text, not before anything was typed there');
  eq(spotOf(f('Hello ', 'there'), { typed: true, seam: false }), null, 'a word begins right before the next one: no');
  eq(spotOf(f('Hello ', 'there'), { typed: true, seam: true }), 'mid', 'a new word put in before the next one (seam): yes');
  eq(spotOf(f('Hel', 'lo there'), { typed: true, seam: false }), null, 'in the middle of a word: no');
  eq(spotOf(f('Hel', 'lo there'), { typed: true, seam: true }), 'mid', 'seam lets a letter follow');
  eq(spotOf(f('Hello ', ' there'), midOn), 'mid', 'after whitespace, before a space: a new word');
  eq(spotOf(f('Hello wor', ', there'), midOn), 'mid', 'before punctuation');
  eq(spotOf(f('Hello,', ' there'), midOn), null, 'after punctuation: no word to suggest');
  eq(spotOf(f('Hello wor', ' there', { selected: true }), midOn), null, 'a selection');
  eq(spotOf(f('Hello wor', ' there', { composing: true }), midOn), null, 'an input method');
  eq(spotOf(f('   ', ' there'), midOn), null, 'no text before it');
  eq(spotOf(f('see @src/ma', ' there'), midOn), null, 'an @file being picked');
  eq(spotOf(f('/comp', ' there'), midOn), null, 'a /command');
  eq(spotOf(f('see https://exam', ' there'), midOn), null, 'an address');
  eq(spotOf(f('Hello wor', ' there'), { typed: true, seam: true }), 'mid', 'seam changes nothing before a space');
  eq(spotOf(f('Hello w', 'Ωmega'), { typed: true, seam: false }), null, 'a letter of another script after it counts as a word letter');
  eq([seamOf(f('Hello ', 'there')), seamOf(f('', 'there')), seamOf(f('Hello', ' there')), seamOf(f('Hello ', '. there')), seamOf(f('Hello', 'there'))], [true, true, false, false, false], 'a seam: whitespace or nothing before, a letter after');
});

check('the place a caret came to, and what was typed there', () => {
  let pl: PlaceState | null = null;
  pl = placeOf(pl, null, f('Hello ', 'world'), { grown: false });
  eq([pl.seam, pl.typed], [true, false], 'a caret comes to a seam: nothing typed yet');
  pl = placeOf(pl, f('Hello ', 'world'), f('Hello n', 'world'), { grown: true });
  eq([pl.seam, pl.typed], [true, true], 'typing there keeps the seam');
  pl = placeOf(pl, f('Hello n', 'world'), f('Hello ne', 'world'), { grown: true });
  eq([pl.seam, pl.typed], [true, true], 'and more typing keeps it');
  pl = placeOf(pl, f('Hello ne', 'world'), f('Hello n', 'world'), { grown: false });
  eq([pl.seam, pl.typed, pl.before], [false, false, 'Hello n'], 'Backspace starts over (no seam after a letter)');
  pl = placeOf(pl, f('Hello n', 'world'), f('Hello n', 'wor'), { grown: false });
  eq([pl.typed, pl.after], [false, 'wor'], 'the text after changed: a new place');
  pl = placeOf(null, null, f('ab', ' cd'), { grown: false });
  pl = placeOf(pl, f('ab', ' cd'), f('ab', ' cd', { id: 'p2' }), { grown: true });
  eq(pl.typed, false, 'another box (id): a new place, typing there is a new start');
  pl = placeOf(null, null, f('ab', ' cd'), { grown: false });
  pl = placeOf(pl, f('ab', ' cd'), f('ab', ' cd'), { grown: false, tab: true });
  eq(pl.typed, true, 'Tab taking a suggestion is typing there');
  pl = placeOf(pl, f('ab', ' cd'), f('xy', ' cd'), { grown: false });
  eq(pl.typed, false, 'the text before no longer begins as it did: a new place');
  pl = placeOf(null, null, f('ab', ' cd'), { grown: false });
  pl = placeOf(pl, f('ab', ' cd'), f('ab pasted text', ' cd'), { grown: false });
  eq(pl.typed, false, 'a paste is not typing');
});

check('what is sent inside a text, and for a fix alone', () => {
  eq(midRequestOf('chat', f('Hello w', ' there'), { reply: 'r', session: 's' }, 'c1', false), { surface: 'chat', text: 'Hello w', client: 'c1', reply: 'r', session: 's', after: ' there' }, 'inside a text: the text after the caret goes too');
  eq(midRequestOf('notes', f('Hello ', 'x'.repeat(500)), {}, 'c1', true).after?.length, 300, 'at most 300 characters of it');
  eq(midRequestOf('notes', f('Hello ', 'world'), {}, 'c1', true).apart, true, 'apart when a new word is put in before the next one');
  eq(midRequestOf('notes', f('Hello w', ' world'), {}, 'c1', false).apart, undefined, 'and not otherwise');
  eq(requestOf('chat', f('Hello w'), {}, 'c1').after, undefined, 'at the end of a text: no after');
  eq(fixRequestOf('chat', f('I saw teh.'), {}, 'c1'), { surface: 'chat', text: 'I saw teh.', client: 'c1', want: 'fix' }, 'a fix alone, nothing after');
  eq(fixRequestOf('chat', f('I saw t', 'eh cat'), {}, 'c1').after, 'eh cat', 'with the rest of the word after the caret');
  eq(fixRequestOf('chat', f('I saw teh ', 'cat'), {}, 'c1').after, 'cat', 'and a word that follows');
  eq(fixRequestOf('chat', f('I saw teh', '\nnext'), {}, 'c1').after, undefined, 'a new line after: nothing');
  eq(fixRequestOf('chat', f('I saw teh', ' cat'), {}, 'c1').after, ' cat', 'more text on the line: it goes');
});

check('counted apart inside a text', () => {
  eq(toMid({ shown: 1, taken: 2, typedThrough: 1, wrong: 1, saved: 3, typedChars: 4, fixShown: 1 }), { typedChars: 4, fixShown: 1, midShown: 1, midTaken: 2, midThrough: 1, midWrong: 1, midSaved: 3 }, 'inside a text the keys are its own, the typing and the fixes are not');
  eq(summarise({ ...noCounts(), taken: 1, midTaken: 2, typedThrough: 1, midThrough: 1, wrong: 1, midWrong: 2, saved: 3, midSaved: 4, typedChars: 3 }), { saved: 7, savedShare: 70, right: 5, judged: 8, rightShare: 63, taken: 3 }, 'both are summed');
});

check('words typed wrong: where a mark stands', () => {
  eq(findMark('I saw teh cat', mk('teh', 'I saw ')), { start: 6, end: 9 }, 'a mark stands where its word is');
  eq(findMark('Yesterday I saw teh cat', mk('teh', 'I saw ')), { start: 16, end: 19 }, 'moved by typing before it');
  eq(findMark('I saw the cat', mk('teh', 'I saw ')), null, 'the word changed: gone');
  eq(findMark('I see teh cat', mk('teh', 'I saw ')), null, 'what was before it changed: gone');
  eq(findMark('I saw tehs cat', mk('teh', 'I saw ')), null, 'a longer word is another word');
  eq(findMark('I saw xteh cat', mk('teh', 'I saw ')), null, 'with a letter before it too');
  eq(findMark('I saw teh', mk('teh', 'I saw ')), { start: 6, end: 9 }, 'at the end of the text');
  eq(findMark('teh cat', mk('teh', '')), { start: 0, end: 3 }, 'at the start, nothing before it');
  eq(findMark('teh teh', mk('teh', 'teh ')), { start: 4, end: 7 }, 'the first place where what stands before it fits');
  eq(findMark('teh teh', mk('teh', '')), { start: 0, end: 3 }, 'and the first place of all when nothing was before it');
  eq(findMark('I saw (teh) cat', mk('teh', 'I saw (')), { start: 7, end: 10 }, 'punctuation ends a word');
  eq(findMark("I saw it's cat", mk("it's", 'I saw ')), { start: 6, end: 10 }, "an apostrophe is part of a word");
  eq(findMark('I recieve it', mk('recie', 'I ', { open: true })), { start: 2, end: 9 }, 'an open mark: the word may have gone on by letters');
  eq(findMark('I recieved it', mk('recie', 'I ', { open: true })), { start: 2, end: 10 }, 'by three');
  eq(findMark('I recievedd it', mk('recie', 'I ', { open: true })), null, 'not by four');
  eq(findMark('I recieve it', mk('recie', 'I ')), null, 'a closed mark does not grow');
  eq(findMark('I recie it', mk('recie', 'I ', { open: true })), { start: 2, end: 7 }, 'an open mark as it was found');
  eq(findMark('I saw  cat', mk('', 'I saw ')), null, 'an empty word is nothing');
  eq(placeMarks('I saw teh cat tpyo', [mk('teh', 'I saw ', { at: 1 }), mk('gone', 'x'), mk('tpyo', 'cat ', { at: 2 })]).map((x) => [x.mark.typed, x.spot.start, x.spot.end]), [['teh', 6, 9], ['tpyo', 14, 18]], 'the marks that stand, with where');

  eq([moveSpot({ start: 6, end: 9 }, 'I saw teh cat', 'I saw teh cat'), moveSpot({ start: 6, end: 9 }, 'I saw teh cat', 'I saw teh cats'), moveSpot({ start: 6, end: 9 }, 'I saw teh cat', 'Yes I saw teh cat'), moveSpot({ start: 6, end: 9 }, 'I saw teh cat', 'saw teh cat')], [{ start: 6, end: 9 }, { start: 6, end: 9 }, { start: 10, end: 13 }, { start: 4, end: 7 }], 'a change elsewhere moves it with its words');
  eq([moveSpot({ start: 6, end: 9 }, 'I saw teh cat', 'I saw tech cat'), moveSpot({ start: 6, end: 9 }, 'I saw teh cat', ''), moveSpot({ start: 0, end: 3 }, 'teh', 'the')], [null, null, null], 'a change in it: nowhere');
  eq(moveSpot({ start: 6, end: 9 }, 'aa aa teh', 'aa aa aa teh'), { start: 9, end: 12 }, 'the same letters on both sides of the change');
});

check('the mark the chip shows, and who owns Tab', () => {
  const placed = (text: string, ...ms: Mark[]) => placeMarks(text, ms);
  const t1 = 'I saw teh cat and tpyo here now ok';
  const pm = placed(t1, mk('teh', 'I saw ', { at: 1 }), mk('tpyo', 'and ', { at: 2 }));
  eq(currentMark(pm, t1, 7)?.mark.typed, 'teh', 'the caret in a mark: its chip');
  eq(currentMark(pm, t1, 9)?.mark.typed, 'teh', 'at its end too');
  eq(currentMark(pm, t1, 6)?.mark.typed, 'teh', 'and at its start');
  eq(currentMark(pm, t1, 23)?.mark.typed, 'tpyo', 'right after the newest');
  eq(currentMark(pm, t1, 33)?.mark.typed, 'tpyo', 'with up to six words typed after it: still (here "here now ok" is three)');
  eq(currentMark(placed('teh a b c d e f g', mk('teh', '')), 'teh a b c d e f g', 17), null, 'seven words after it: no chip');
  eq(currentMark(placed('teh a b c d e f', mk('teh', '')), 'teh a b c d e f', 15)?.mark.typed, 'teh', 'six words after it: still');
  eq(currentMark(placed('teh a\nb', mk('teh', '')), 'teh a\nb', 7), null, 'a line break between: no chip');
  eq(currentMark(pm, t1, 1), null, 'before every mark: none');
  eq(currentMark(pm, t1, 33, new Set([pm[1].mark]))?.mark.typed, 'teh', 'a mark the caret moved away from is passed over: the one before shows');
  eq(currentMark(pm, t1, 33, new Set([pm[0].mark, pm[1].mark])), null, 'both passed: none');
  eq(currentMark(pm, t1, 20, new Set([pm[0].mark, pm[1].mark]))?.mark.typed, 'tpyo', 'but the caret in a passed mark shows it again');
  eq(fixOwnsTab(t1, { start: 6, end: 9 }, 7, true), true, 'the caret in the word: its Tab');
  eq(fixOwnsTab(t1, { start: 6, end: 9 }, 10, true), true, 'only a space typed since');
  eq(fixOwnsTab('I saw teh, ok', { start: 6, end: 9 }, 11, true), true, 'only punctuation and a space typed since');
  eq(fixOwnsTab(t1, { start: 6, end: 9 }, 14, true), false, 'a word typed since, with a grey word showing: the grey word\'s');
  eq(fixOwnsTab(t1, { start: 6, end: 9 }, 14, false), true, 'no grey word showing: the chip\'s');
  eq([caretAtWord('I saw teh, ok', { start: 6, end: 9 }, 5), caretAtWord('I saw teh, ok', { start: 6, end: 9 }, 6), caretAtWord('I saw teh, ok', { start: 6, end: 9 }, 11), caretAtWord('I saw teh, ok', { start: 6, end: 9 }, 12)], [false, true, true, false], 'in a word or right after it');
  eq([leftBehind('teh a b c d e f', { start: 0, end: 3 }, 15), leftBehind('teh a b c d e f g', { start: 0, end: 3 }, 17), leftBehind('teh\n', { start: 0, end: 3 }, 4), leftBehind('a teh', { start: 2, end: 5 }, 1)], [false, true, true, false], 'left behind: more than six words on, or a line');
  eq([wordEnded('teh.'), wordEnded('teh."'), wordEnded('teh...'), wordEnded('teh....'), wordEnded('teh'), wordEnded('teh. '), wordEnded('. ')], [true, true, true, false, false, false, false], 'a word just ended, by up to three characters');
  eq([spaceAfterWord('teh '), spaceAfterWord('teh  '), spaceAfterWord('teh. '), spaceAfterWord('teh')], [true, false, false, false], 'a word and one space');
  eq([intoWord(f('I saw ', 'teh cat')), intoWord(f('I saw t', 'eh cat')), intoWord(f('I saw teh', ' cat')), intoWord(f('I saw ', '😀'))].map((x) => [x.before, x.after]), [['I saw t', 'eh cat'], ['I saw t', 'eh cat'], ['I saw teh', ' cat'], ['I saw ', '😀']], 'as if one character into the word the caret is before');
  eq([wordAround('I saw teh cat', 7), wordAround('I saw teh cat', 9), wordAround('I saw teh cat', 6), wordAround('I saw teh cat', 5), wordAround('I saw  cat', 6), wordAround('', 0)], [{ start: 6, end: 9 }, { start: 6, end: 9 }, { start: 6, end: 9 }, { start: 2, end: 5 }, null, null], 'the word the caret is in, or at an end of');
  eq([punctAfterWord('I saw teh.'), punctAfterWord('I saw teh,'), punctAfterWord('I saw (teh)'), punctAfterWord('I saw teh "'), punctAfterWord('I saw teh'), punctAfterWord('I saw teh '), punctAfterWord('I saw .'), punctAfterWord('')], [true, true, true, false, false, false, false, false], 'punctuation typed right after a word');
  eq(diffLetters('teh', 'the'), { pre: 't', mid: 'he', post: '' }, 'the letters that differ');
  eq(diffLetters('recieve', 'receive'), { pre: 'rec', mid: 'ei', post: 've' }, 'two letters swapped');
  eq(diffLetters('wich', 'which'), { pre: 'w', mid: 'h', post: 'ich' }, 'one letter added');
  eq(diffLetters('i', 'I'), { pre: '', mid: 'I', post: '' }, 'a capital');
  eq(diffLetters('recie', 'receive'), { pre: 'rec', mid: 'eiv', post: 'e' }, 'an open word: the whole word');
  eq(diffLetters('same', 'same'), { pre: 'same', mid: '', post: '' }, 'nothing differs');
  eq(diffLetters('', 'ab'), { pre: '', mid: 'ab', post: '' }, 'nothing typed');
});

report('logic');
