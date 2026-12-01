// Word suggestions, the rules without a screen: when to ask, what to send, what typing the grey letters does to what
// shows, what Tab and → take. No React and no DOM here, so each rule is a plain function a test can run;
// suggester.ts keeps the state of one text box and calls them, and an adapter (a textarea, an editor) only reads and
// writes its field.
import { SUGGEST_BINS, SUGGEST_COUNT_KEYS, SUGGEST_PLANS, SUGGEST_USAGE_CAP, type SuggestCounts, type SuggestJudged, type SuggestPlan, type SuggestRequest, type SuggestResponse, type SuggestSettings, type SuggestState, type SuggestSurface } from '../index.js';

/** Where a text box is, as an app names the places to turn suggestions on or off in: message boxes, documents, notes, other boxes. */
export type Place = 'chat' | 'docs' | 'notes' | 'other';

/** What the engine is asked for in each place. */
export const surfaceOf = (p: Place): SuggestSurface => (p === 'chat' ? 'chat' : p === 'docs' ? 'doc' : 'text');

/** How much of each text goes to the engine (its last characters). */
export const MAX_CHARS = 2000;
export const tail = (s: string | undefined, n = MAX_CHARS) => (s && s.length > n ? s.slice(s.length - n) : s);

/** What the state of a text box is, as far as asking goes: the text before the caret and after it. */
export interface Field {
  before: string;
  after: string;
  /** Some text is selected (there is no caret to suggest at). */
  selected?: boolean;
  /** The selected text, when neither `before` nor `after` holds it (a textarea). */
  picked?: string;
  /** An input method (Japanese, Chinese, an accent key…) is composing. */
  composing?: boolean;
  /** Which box it is, where one editor holds many (a paragraph, say): another box is never "typing more". */
  id?: string;
}

/** The whole text of a box: what is before the caret, selected, and after it. */
export const textOf = (f: Field): string => f.before + (f.picked ?? '') + f.after;

/** The switches that decide whether to ask in a place. */
export interface Gate {
  enabled: boolean;
  state: SuggestState['status']['state'] | undefined;
  where: SuggestSettings['where'];
  /** This browser's own switch (an app's "show here" setting). */
  browser: boolean;
  /** Suggest inside a text too (more text after the caret on its line). */
  midText: boolean;
  /** Mark a word typed wrong and show the right one. */
  fixTypos: boolean;
  /** Put a space after a word that Tab or → takes, as a phone's keyboard does, and take it back when punctuation is typed next (default true). */
  spaceAfter?: boolean;
}

/** Whether suggestions show in `place` at all: on, set up (or loading), the place on in the settings, and this browser's switch on. */
export function allowed(g: Gate, place: Place): boolean {
  if (!g.enabled || !g.browser) return false;
  if (g.state !== 'ready' && g.state !== 'starting') return false;
  return g.where[place];
}

/** A letter, digit or mark of any script, or an apostrophe inside a word. */
const WORD = /[\p{L}\p{N}\p{M}'’]/u;
const lastChar = (s: string) => (s ? Array.from(s.slice(-2)).pop()! : '');

/** The rest of a line after the caret is only whitespace (or nothing): the grey text would sit on no other text. */
const lineEnds = (after: string) => !after || /^[ \t]*(\r?\n|$)/.test(after);

/** The first character (a whole code point) of a text, '' for none. */
const firstChar = (s: string) => (s ? String.fromCodePoint(s.codePointAt(0)!) : '');

/**
 * Whether the caret is where a word could be suggested, whatever stands after it: collapsed, not mid-composition, some text
 * before it, right after a letter (the end of a word) or after whitespace (a new word), and not in an @file, a /command or
 * an address.
 */
function wordPlace(f: Field): boolean {
  if (f.selected || f.composing || !/\S/.test(f.before)) return false;
  const c = lastChar(f.before);
  // A file or command being picked from the box's @ and / menus, or an address, is not a word to complete.
  const token = /\S*$/.exec(f.before)![0];
  if (token && (/^[@/]/.test(token) || token.includes('://'))) return false;
  return /\s/.test(c) || WORD.test(c);
}

/**
 * Whether the caret is where a suggestion makes sense: collapsed, not mid-composition, nothing more on its line
 * (the grey text would sit on top of it), and right after a letter (the end of a word) or after whitespace (a new
 * word). After punctuation or nothing at all there is no word to suggest, nor in an @file, a /command or an address.
 */
export function atWordEnd(f: Field): boolean {
  return wordPlace(f) && lineEnds(f.after);
}

/**
 * Where a suggestion goes at the caret: `end` (grey text after it: nothing more on the line), `mid` (a chip over the caret: more
 * text follows on the line), or null. Inside a text only after typing there (`typed`), and never before a letter of the same
 * word, unless the caret was put right before that word to put a new one in (`seam`).
 */
export function spotOf(f: Field, o: { typed: boolean; seam: boolean }): 'end' | 'mid' | null {
  if (atWordEnd(f)) return 'end';
  if (!o.typed || lineEnds(f.after) || !wordPlace(f)) return null;
  if (WORD.test(firstChar(f.after)) && !o.seam) return null;
  return 'mid';
}

/**
 * What the caret's place is, inside a text: the text before and after it when it came there, whether a new word is being put in
 * before the word that follows (`seam`: whitespace or nothing before the caret, a letter after it), and whether something was
 * typed there (or Tab took a suggestion) since.
 */
export interface PlaceState {
  before: string;
  after: string;
  id?: string;
  seam: boolean;
  typed: boolean;
}

/** Whether a new word is about to be put in before the word that follows the caret. */
export const seamOf = (f: Field) => (!f.before || /\s$/.test(f.before)) && WORD.test(firstChar(f.after));

const placeAt = (f: Field, typed = false): PlaceState => ({ before: f.before, after: f.after, id: f.id, seam: seamOf(f), typed });

/**
 * The caret's place after a change from `prev` to `cur`: the same while the text after the caret and the id stay, and the text
 * before still begins as it did when the caret came there; typing there (`grown`: 1 to TYPED_MAX characters) or Tab (`tab`)
 * makes it typed. Any other change (a caret move, Backspace, another box) starts over.
 */
export function placeOf(p: PlaceState | null, prev: Field | null, cur: Field, o: { grown: boolean; tab?: boolean }): PlaceState {
  if (!p || p.after !== cur.after || p.id !== cur.id || !cur.before.startsWith(p.before) || backspaced(prev, cur)) return placeAt(cur);
  return p.typed || !(o.grown || o.tab) ? p : { ...p, typed: true };
}

/** What goes to the engine for a text box in `place` (chat: with the reply it answers and the earlier message). */
export function requestOf(place: Place, f: Field, ctx: { reply?: string; prev?: string; doc?: string; session?: string }, client: string): SuggestRequest {
  const r: SuggestRequest = { surface: surfaceOf(place), text: tail(f.before)!, client };
  if (place === 'chat') {
    if (ctx.reply) r.reply = tail(ctx.reply);
    if (ctx.prev) r.prev = tail(ctx.prev);
    if (ctx.session) r.session = ctx.session;
  } else if (place === 'docs' && ctx.doc) r.doc = tail(ctx.doc);
  return r;
}

/** The most characters after the caret that go to the engine. */
export const AFTER_MAX = 300;

/** What goes to the engine for a suggestion inside a text: the same, with the text after the caret (and `apart` when a new word is put in before the next one). */
export function midRequestOf(place: Place, f: Field, ctx: { reply?: string; prev?: string; doc?: string; session?: string }, client: string, seam: boolean): SuggestRequest {
  const r = requestOf(place, f, ctx, client);
  r.after = f.after.slice(0, AFTER_MAX);
  if (seam) r.apart = true;
  return r;
}

/** What goes to the engine to check a word alone: the text before the caret, and what follows when a word goes on after it or more text stands on the line. */
export function fixRequestOf(place: Place, f: Field, ctx: { reply?: string; prev?: string; doc?: string; session?: string }, client: string): SuggestRequest {
  const r = requestOf(place, f, ctx, client);
  r.want = 'fix';
  if (f.after && (WORD.test(firstChar(f.after)) || !lineEnds(f.after))) r.after = f.after.slice(0, AFTER_MAX);
  return r;
}

/** What shows after the caret: the rest of the word being typed (or a whole next word), and the word after it, dimmer. */
export interface Grey {
  word: string;
  next: string;
}

/** What an answer shows: nothing when it says not to (or has nothing), `word` when `show`, `next` also when `showNext`. */
export function greyOf(r: SuggestResponse | null | undefined): Grey | null {
  if (!r || !r.show) return null;
  const word = r.word ?? '';
  const next = r.showNext ? (r.next ?? '') : '';
  return word || next ? { word, next } : null;
}

/**
 * What shows right after whitespace that was typed: never more whitespace (a second space). The grey text loses the
 * whitespace it begins with, and when the word itself is empty the next word becomes the word.
 */
export function afterSpace(g: Grey | null, before: string): Grey | null {
  if (!g || !/\s$/.test(before)) return g;
  let word = g.word.replace(/^\s+/, '');
  let next = g.next;
  if (!word) (word = next.replace(/^\s+/, '')), (next = '');
  return word || next ? { word, next } : null;
}

/** Whether two things to show read the same (an answer that only repeats what is on screen changes nothing). */
export const sameGrey = (a: Grey | null, b: Grey | null) => (a?.word ?? '') + (a?.next ?? '') === (b?.word ?? '') + (b?.next ?? '');

/**
 * What typing `typed` leaves of what shows: the letters it shows are used up, with no new request. undefined when
 * the letters differ (a new request, then); null when all of it has been typed. Once the rest of the word is typed
 * the next word shows as it is; once its first letters are typed it is the word being typed, in the word's grey.
 */
export function consume(g: Grey, typed: string): Grey | null | undefined {
  if (!typed) return g;
  const all = g.word + g.next;
  if (!all.startsWith(typed)) return undefined;
  const rest = all.slice(typed.length);
  if (!rest) return null;
  if (typed.length > g.word.length) return { word: rest, next: '' };
  const w = g.word.length - typed.length;
  return { word: rest.slice(0, w), next: rest.slice(w) };
}

/** What Tab takes: the word, and the next word becomes the one shown (the word's grey); with no word left, the next word. */
export function takeWord(g: Grey): { insert: string; grey: Grey | null } {
  if (g.word) return { insert: g.word, grey: g.next ? { word: g.next, next: '' } : null };
  return { insert: g.next, grey: null };
}

/** What → at the end of the text takes: the word, a single space, the next word. */
export const takeAll = (g: Grey): string => g.word + (/^\s/.test(g.next) ? ' ' + g.next.replace(/^\s+/, '') : g.next);

// ---- a space after a word that Tab takes

/** The languages written without spaces between words (the engine's `lang` begins with one of these, as ISO 639-3 or 639-1). */
const UNSPACED_LANGS = /^(zho|cmn|yue|jpn|tha|lao|khm|mya|zh|ja|th|lo|km|my)(?![a-z])/i;

/** Whether text in the language the engine answered with (`lang`, when it gave one) is written with spaces between words. */
export const spacedLang = (lang?: string): boolean => !lang || !UNSPACED_LANGS.test(lang);

/** French puts a space before `; : ! ?`. */
export const isFrench = (lang?: string): boolean => !!lang && /^(fra|fr)(?![a-z])/i.test(lang);

/** Whether a character belongs to a script written without spaces (Han, kana, Thai, Lao, Khmer, Burmese). */
const unspacedScript = (c: string): boolean => {
  const n = c.codePointAt(0) ?? 0;
  return (n >= 0x1000 && n <= 0x109f) || (n >= 0x0e00 && n <= 0x0eff) || (n >= 0x1780 && n <= 0x17ff) || (n >= 0x3040 && n <= 0x30ff) || (n >= 0x3400 && n <= 0x4dbf) || (n >= 0x4e00 && n <= 0x9fff) || (n >= 0xf900 && n <= 0xfaff) || (n >= 0x20000 && n <= 0x2fa1f);
};

/** What is known where Tab or → takes text: the box (the text before and after the caret), the language of the answer, and the setting. */
export interface TakeCtx {
  before: string;
  after: string;
  lang?: string;
  spaceAfter: boolean;
}

/** The characters that end a text a space was added after: typing one of them takes the space back. */
const TAKE_BACK = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '…', '%', "'", '’', '-'];

/** Whether a character after the caret is one that closes or ends a word, so that no space goes before it. */
const closesWord = (c: string): boolean => /\s/.test(c) || TAKE_BACK.includes(c);

/**
 * Whether one space goes after the text `inserted` that Tab or → puts in at the caret: the setting is on; it ends in a letter, a
 * digit or one of `. , ! ? ; :`; what follows the caret on its line is not whitespace or a closing character; the text is written
 * with spaces (the language, and a space before the caret once the word is in, unless it is the first word of the box).
 */
export function wantsSpace(inserted: string, c: TakeCtx): boolean {
  if (!c.spaceAfter || !inserted) return false;
  const last = lastChar(inserted);
  if (!(/[\p{L}\p{N}\p{M}]/u.test(last) || '.,!?;:'.includes(last)) || unspacedScript(last)) return false;
  const next = firstChar(c.after);
  if (next && !/[\r\n]/.test(next) && closesWord(next)) return false;
  if (!spacedLang(c.lang)) return false;
  // The word being typed (letters of a script written with spaces) is the first of the box when only whitespace stands before it.
  const chars = Array.from(c.before);
  let i = chars.length;
  while (i > 0 && WORD.test(chars[i - 1]) && !unspacedScript(chars[i - 1])) i--;
  const first = !chars.slice(0, i).some((x) => /\S/.test(x));
  return first || /\s/.test(c.before + inserted);
}

/** What Tab or → takes, and what shows after it. */
export interface Taken {
  /** The text to put in, with the space after it when `space`. */
  insert: string;
  grey: Grey | null;
  /** The last character of `insert` is the space added after the word. */
  space: boolean;
}

/**
 * What Tab (`all` false: the word, and the next word becomes the one shown) or → at the end of the text (`all`: the word, the next
 * word, nothing left to show) takes, with a space after it when `c` says so; the next word then shows without the space it begins
 * with, as it does after a space that was typed. Without `c`, no space is added.
 */
export function take(g: Grey, all: boolean, c?: TakeCtx): Taken {
  const t = all ? { insert: takeAll(g), grey: null } : takeWord(g);
  if (!c || !wantsSpace(t.insert, c)) return { ...t, space: false };
  const grey = t.grey ? afterSpace(t.grey, ' ') : null;
  return { insert: t.insert + ' ', grey, space: true };
}

/** Whether the characters typed right after an added space take it back (`;`, `:`, `!` and `?` do not in French, which puts a space before them). */
export const takesBack = (typed: string, lang?: string): boolean => TAKE_BACK.includes(typed) && !(isFrench(lang) && ';:!?'.includes(typed));

/**
 * What was typed between two states of a box, when the text after the caret did not change and the text before it
 * only grew: that growth ('' when nothing changed). null when it is anything else (Backspace, a paste over a
 * selection, a caret move, a different text).
 */
export function typedBetween(prev: Field | null, cur: Field): string | null {
  if (!prev) return null;
  if (prev.after !== cur.after || prev.id !== cur.id) return null;
  if (!cur.before.startsWith(prev.before)) return null;
  return cur.before.slice(prev.before.length);
}

/** Whether the caret is just after whitespace: a new word begins here (Esc's hiding lasts until it does). */
export const startsWord = (f: Field) => /\s$/.test(f.before);

// ---- what suggestions did: counts only, never any text (shared/suggest.ts SuggestCounts)

/** No counts. */
export const noCounts = (): SuggestCounts => ({ shown: 0, taken: 0, typedThrough: 0, wrong: 0, saved: 0, typedChars: 0, midShown: 0, midTaken: 0, midThrough: 0, midWrong: 0, midSaved: 0, fixShown: 0, fixTaken: 0, fixKept: 0 });

/** The counts of a suggestion shown inside a text, in the keys of its own (the characters typed are the box's, not the suggestion's). */
export function toMid(c: Partial<SuggestCounts>): Partial<SuggestCounts> {
  const { shown, taken, typedThrough, wrong, saved, ...rest } = c;
  const out: Partial<SuggestCounts> = { ...rest };
  if (shown) out.midShown = (out.midShown ?? 0) + shown;
  if (taken) out.midTaken = (out.midTaken ?? 0) + taken;
  if (typedThrough) out.midThrough = (out.midThrough ?? 0) + typedThrough;
  if (wrong) out.midWrong = (out.midWrong ?? 0) + wrong;
  if (saved) out.midSaved = (out.midSaved ?? 0) + saved;
  return out;
}

/** `a` and `b` added up. */
export function addCounts(a: SuggestCounts, b: Partial<SuggestCounts>): SuggestCounts {
  const out = { ...a };
  for (const k of SUGGEST_COUNT_KEYS) out[k] += b[k] ?? 0;
  return out;
}

/** Whether any count is more than 0. */
export const hasCounts = (c: SuggestCounts) => SUGGEST_COUNT_KEYS.some((k) => c[k] > 0);

/**
 * `c` cut into pieces the engine accepts: no count above `cap` in any one (the rest goes in the next piece). Nothing
 * for no counts.
 */
export function splitCounts(c: SuggestCounts, cap = SUGGEST_USAGE_CAP): SuggestCounts[] {
  const out: SuggestCounts[] = [];
  const left = { ...c };
  while (hasCounts(left)) {
    const piece = noCounts();
    for (const k of SUGGEST_COUNT_KEYS) {
      piece[k] = Math.min(left[k], cap);
      left[k] -= piece[k];
    }
    out.push(piece);
  }
  return out;
}

/** The characters of a text, as a person counts them (an emoji or a letter with its accents is one). */
export const charCount = (s: string) => Array.from(s).length;

/** The most characters one change of a box may add and still be counted as typing (more is a paste or dictation). */
export const TYPED_MAX = 4;

/** What a change that grew the text before the caret by `typed` ('' or null: not a growth) adds to the characters typed: 1 to 4, else 0. */
export function typedChars(typed: string | null): number {
  if (!typed) return 0;
  const n = charCount(typed);
  return n <= TYPED_MAX ? n : 0;
}

/** The keystrokes one Tab or → saved: the characters it inserted, minus the key pressed (never below 0). */
export const savedBy = (inserted: string) => Math.max(0, charCount(inserted) - 1);

/** What Tab or → did to the counts: the words taken (→ takes the word and the next: two), and the keystrokes saved by what it inserted. */
export function takenCounts(g: Grey, insert: string, all: boolean): SuggestCounts {
  const words = all && g.word && g.next ? 2 : 1;
  // A second word taken without ever being the grey word was shown too (dimmer), so right is never more than shown.
  return { ...noCounts(), taken: words, shown: words - 1, saved: savedBy(insert) };
}

/** What typing `typed` did to the suggestion showing: nothing, its words typed through, or something else typed. */
export interface Typed {
  /** The words of what showed that the typing completed (0 to 2: the word, and the next one). */
  through: number;
  /** The next word became the grey word because of it: a new suggestion (so `shown` goes up). */
  fresh: boolean;
  /** Something other than what showed was typed. */
  wrong: boolean;
}

/**
 * The verdict on typing `typed` (a growth of the text before the caret) while `g` showed: the letters it shows used up
 * are right once a whole word is typed (its last letter, or the space after it, typed in the same change); a letter
 * that differs is wrong. The unit is the word, or the next word when the word is empty (it is all that shows).
 */
export function judgeTyped(g: Grey, typed: string): Typed {
  const rest = consume(g, typed);
  if (rest === undefined) return { through: 0, fresh: false, wrong: true };
  const n = charCount(typed);
  const w = charCount(g.word);
  const all = w + charCount(g.next);
  if (!w) return { through: n >= all ? 1 : 0, fresh: false, wrong: false };
  if (n < w) return { through: 0, fresh: false, wrong: false };
  if (!g.next) return { through: 1, fresh: false, wrong: false };
  // The word is done and the next one is now the word being typed (or is typed too).
  return { through: n >= all ? 2 : 1, fresh: true, wrong: false };
}

/** Whether `cur` is `prev` with some characters just before the caret deleted (Backspace, or Ctrl+Backspace), nothing else changed. */
export function backspaced(prev: Field | null, cur: Field): boolean {
  return !!prev && prev.after === cur.after && prev.id === cur.id && cur.before.length < prev.before.length && prev.before.startsWith(cur.before);
}

// ---- judging guesses, shown or not: counts by how sure they were (never any text)

/** A guess at the word being typed: what the box was when it was asked, the letters guessed after the caret, and how sure. */
export interface Guess {
  base: Field;
  word: string;
  plan: SuggestPlan;
  conf: number;
}

/**
 * The guess an answer about `base` holds, shown or not: the letters of the word (without the space already typed) and
 * how sure. null when it has no word, no plan or no confidence (there is nothing to judge).
 */
export function guessOf(base: Field, r: SuggestResponse | null | undefined): Guess | null {
  if (!r || !r.plan || !(r.conf > 0)) return null;
  let word = r.word ?? '';
  if (/\s$/.test(base.before)) word = word.replace(/^\s+/, '');
  return word.trim() ? { base, word, plan: r.plan, conf: r.conf } : null;
}

/**
 * Whether the guess `word` was right, from what was typed since it was asked (`typed`): true once the word is typed
 * and something that ends it (a space, punctuation) follows; false once the person finished another word; undefined
 * while they are still typing it.
 */
export function verdictOf(word: string, typed: string): boolean | undefined {
  const ends = (s: string) => Array.from(s).some((c) => !WORD.test(c));
  if (typed.startsWith(word)) {
    const rest = typed.slice(word.length);
    if (!rest) return undefined;
    // (A guess that ends in punctuation has ended the word itself.)
    return !WORD.test(String.fromCodePoint(rest.codePointAt(0)!)) || !WORD.test(lastChar(word));
  }
  let i = 0;
  while (i < typed.length && typed[i] === word[i]) i++;
  if (i === typed.length) return undefined;
  return ends(typed.slice(i)) ? false : undefined;
}

/** The bin a confidence falls in (0..1 cut in SUGGEST_BINS equal parts). */
export const binOf = (conf: number) => Math.max(0, Math.min(SUGGEST_BINS - 1, Math.floor(conf * SUGGEST_BINS)));

const emptyBins = () => ({ right: new Array<number>(SUGGEST_BINS).fill(0), total: new Array<number>(SUGGEST_BINS).fill(0) });

/** One judged guess added to the counts (a bin never past what one request may send). */
export function addVerdict(j: SuggestJudged, plan: SuggestPlan, conf: number, right: boolean): void {
  const b = (j[plan] ??= emptyBins());
  const i = binOf(conf);
  if (b.total[i] >= SUGGEST_USAGE_CAP) return;
  b.total[i]++;
  if (right) b.right[i]++;
}

/** `add` put into `into` (a batch that could not be sent, joining the next). */
export function mergeJudged(into: SuggestJudged, add: SuggestJudged): void {
  for (const plan of SUGGEST_PLANS) {
    const a = add[plan];
    if (!a) continue;
    const b = (into[plan] ??= emptyBins());
    for (let i = 0; i < SUGGEST_BINS; i++) {
      const n = Math.min(a.total[i], SUGGEST_USAGE_CAP - b.total[i]);
      b.total[i] += n;
      b.right[i] += Math.min(a.right[i], n);
    }
  }
}

export const hasJudged = (j: SuggestJudged) => SUGGEST_PLANS.some((p) => j[p]?.total.some((n) => n > 0));

/** A share as a whole percent (0 when there is nothing to divide by). */
const percent = (part: number, whole: number) => (whole > 0 ? Math.round((100 * part) / whole) : 0);

/** The numbers a settings page can show for a set of counts: keystrokes saved and their share of the typing, suggestions right of those judged (at the end of a text and inside it together). */
export function summarise(c: SuggestCounts) {
  const taken = c.taken + c.midTaken;
  const right = taken + c.typedThrough + c.midThrough;
  const judged = right + c.wrong + c.midWrong;
  const saved = c.saved + c.midSaved;
  return { saved, savedShare: percent(saved, c.typedChars + saved), right, judged, rightShare: percent(right, judged), taken };
}

// ---- words typed wrong

/** A word typed wrong that was found, and the right one. */
export interface Mark {
  typed: string;
  word: string;
  conf: number;
  /** The word was still being typed when it was found: it may have gone on since by a few letters. */
  open: boolean;
  /** The up to 16 characters before the word where it was found: a mark is kept by its words, not by its place. */
  left: string;
  /** A counter: later marks are newer. */
  at: number;
  /** Which box of an editor it was found in (a paragraph, say). */
  id?: string;
}

/** A stretch of the text (before + after the caret): offsets of its characters. */
export interface Spot {
  start: number;
  end: number;
}

/** The chip over a mark: the stretch it stands on, the word as typed, the right word, and whether Tab puts it in. */
export interface FixView {
  start: number;
  end: number;
  typed: string;
  word: string;
  tab: boolean;
}

/** What a text box shows, told to its adapter whenever any of it changes. */
export interface View {
  grey: Grey | null;
  /** The grey word is a suggestion inside a text: a chip over the caret, not grey text after it. */
  mid: boolean;
  marks: Spot[];
  fix: FixView | null;
}

/** The most marks a box keeps (the oldest go). */
export const MARKS_MAX = 20;
/** The characters kept before a mark's word. */
export const LEFT_MAX = 16;
/** The letters an open mark's word may have gone on by. */
export const OPEN_MORE = 3;
/** The most words typed after a mark for its chip to still show. */
export const CHIP_WORDS = 6;

const isWord = (c: string) => !!c && WORD.test(c);

/** The `left` a mark found at `start` keeps. */
export const leftOf = (text: string, start: number) => text.slice(Math.max(0, start - LEFT_MAX), start);

/**
 * Where a mark stands in a text: the first place where its word stands as a whole word (no letter on either side), with
 * the text before it ending as `left`; an open mark's word may go on by up to 3 letters. null when it stands nowhere
 * now (the word was changed, or what was before it).
 */
export function findMark(text: string, m: Pick<Mark, 'typed' | 'open' | 'left'>): Spot | null {
  if (!m.typed) return null;
  for (let i = text.indexOf(m.typed); i >= 0; i = text.indexOf(m.typed, i + 1)) {
    if (isWord(lastChar(text.slice(Math.max(0, i - 2), i))) || !text.slice(0, i).endsWith(m.left)) continue;
    let end = i + m.typed.length;
    if (m.open) {
      for (let n = 0; n < OPEN_MORE && isWord(firstChar(text.slice(end))); n++) end += firstChar(text.slice(end)).length;
    }
    if (!isWord(firstChar(text.slice(end)))) return { start: i, end };
  }
  return null;
}

/** A mark and where it stands. */
export interface Placed {
  mark: Mark;
  spot: Spot;
}

/**
 * Where a stretch of `from` stands in `to`, the same text a change later: before the change as it was, after it moved along, and
 * nowhere (null) when the change touches it. What is drawn keeps to its words until the marks are looked for again.
 */
export function moveSpot(s: Spot, from: string, to: string): Spot | null {
  if (from === to) return s;
  const most = Math.min(from.length, to.length);
  let p = 0;
  while (p < most && from[p] === to[p]) p++;
  if (s.end <= p) return s;
  let q = 0;
  while (q < most - p && from[from.length - 1 - q] === to[to.length - 1 - q]) q++;
  const by = to.length - from.length;
  return s.start >= from.length - q ? { start: s.start + by, end: s.end + by } : null;
}

/** The marks that stand in a text, with their places (the others are gone). */
export const placeMarks = (text: string, marks: readonly Mark[]): Placed[] => marks.flatMap((mark) => {
  const spot = findMark(text, mark);
  return spot ? [{ mark, spot }] : [];
});

const newest = (list: Placed[]) => list.reduce<Placed | null>((a, b) => (!a || b.mark.at > a.mark.at ? b : a), null);

/** The words in a text. */
const wordsIn = (s: string) => (s.match(/[\p{L}\p{N}\p{M}'’]+/gu) ?? []).length;

/** Whether the caret has left a mark behind: a line break, or more than 6 words, stand between its end and the caret. */
export function leftBehind(text: string, spot: Spot, caret: number): boolean {
  if (spot.end >= caret) return false;
  const gap = text.slice(spot.end, caret);
  return /[\r\n]/.test(gap) || wordsIn(gap) > CHIP_WORDS;
}

/**
 * The mark whose chip shows: the one the caret is in or at the end of (the newest if several), else the newest one before the
 * caret with at most 6 words after it and no line break between (`passed`: marks the caret has left, which show again only when
 * the caret is in them).
 */
export function currentMark(list: readonly Placed[], text: string, caret: number, passed?: ReadonlySet<Mark>): Placed | null {
  const inside = newest(list.filter((x) => x.spot.start <= caret && caret <= x.spot.end));
  if (inside) return inside;
  return newest(list.filter((x) => x.spot.end < caret && !passed?.has(x.mark) && !leftBehind(text, x.spot, caret)));
}

/** Whether the caret is in a word or right after it: only characters that are no letters stand between the word's end and the caret. */
export const caretAtWord = (text: string, spot: Spot, caret: number): boolean => caret >= spot.start && (caret <= spot.end || !Array.from(text.slice(spot.end, caret)).some(isWord));

/** Whether Tab is the chip's: the caret is in its word or right after it, or no grey word shows. */
export const fixOwnsTab = (text: string, spot: Spot, caret: number, greyShows: boolean): boolean => !greyShows || caretAtWord(text, spot, caret);

/**
 * The chips a box shows: one at a time, the one Tab is for, so that Tab never does what cannot be seen. A fix whose Tab is the
 * grey word's keeps its chip beside grey text at the end of a text, but gives way to a word suggested inside it.
 */
export function chipsOf(v: View): { fix: FixView | null; mid: Grey | null } {
  const mid = v.mid ? v.grey : null;
  if (!v.fix || !mid) return { fix: v.fix, mid };
  return v.fix.tab ? { fix: v.fix, mid: null } : { fix: null, mid };
}

/** The word a caret is in or at the ends of (a letter right before it or right after it): where it stands, or null. */
export function wordAround(text: string, caret: number): Spot | null {
  let start = caret;
  let end = caret;
  while (start > 0 && isWord(lastChar(text.slice(Math.max(0, start - 2), start)))) start -= lastChar(text.slice(Math.max(0, start - 2), start)).length;
  while (end < text.length && isWord(firstChar(text.slice(end)))) end += firstChar(text.slice(end)).length;
  return start === end ? null : { start, end };
}

/** Whether a character that is no letter and no whitespace (punctuation, a closing bracket, a quote) was just typed right after a word. */
export function punctAfterWord(before: string): boolean {
  const c = lastChar(before);
  if (!c || /\s/.test(c) || isWord(c)) return false;
  return isWord(lastChar(before.slice(Math.max(0, before.length - c.length - 2), before.length - c.length)));
}

/** Whether a word has just ended before the caret: at most three characters that are no letters and no spaces stand after it. */
export const wordEnded = (before: string): boolean => /[\p{L}\p{N}\p{M}'’][^\p{L}\p{N}\p{M}\s]{1,3}$/u.test(before);

/** Whether a word and one space after it are what stands right before the caret. */
export const spaceAfterWord = (before: string): boolean => /[\p{L}\p{N}\p{M}'’]\s$/u.test(before);

/** A box as if the caret were one character into the word it stands at the beginning of (so that this word is the one at the caret, not the one before it). */
export function intoWord(f: Field): Field {
  const c = firstChar(f.after);
  return isWord(c) && !isWord(lastChar(f.before)) ? { ...f, before: f.before + c, after: f.after.slice(c.length) } : f;
}

/** The words a caret rests at, remembered as the 16 characters before it and the word: the same word at the same place is asked about once. */
export const askedKey = (text: string, w: Spot) => `${leftOf(text, w.start)}\u0000${text.slice(w.start, w.end)}`;

/** The right word with the letters that differ from the typed word marked: outside the longest common prefix and suffix. */
export function diffLetters(typed: string, word: string): { pre: string; mid: string; post: string } {
  const a = Array.from(typed);
  const b = Array.from(word);
  let p = 0;
  while (p < a.length && p < b.length && a[p] === b[p]) p++;
  let q = 0;
  while (q < a.length - p && q < b.length - p && a[a.length - 1 - q] === b[b.length - 1 - q]) q++;
  return { pre: b.slice(0, p).join(''), mid: b.slice(p, b.length - q).join(''), post: b.slice(b.length - q).join('') };
}
