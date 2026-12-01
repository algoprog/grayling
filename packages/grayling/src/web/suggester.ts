// One text box's word suggestions: what shows now, and what it takes to keep it right as the person types. The box
// is reached through an adapter (a textarea, or an editor), so the same rules serve both. `sync` is called after
// anything that may have changed the box (typing, a caret move, a focus); `key` offers a key press first. A box has at
// most one request under way: typing on does not stop it (its answer is used up by the letters typed since, as what
// shows is), and when it answers, the box as it is now is asked about. Every guess, shown or not, is judged against
// the word the person then types, as counts only. Nothing here reaches the network or any store: the request and the switches are given (`Outside`), so a test can run it.
// Two more things live here: a suggestion inside a text (a chip over the caret, only after typing there), and the words typed
// wrong: each is a mark kept by its words, and the one at the caret shows its fix (Tab puts it in, Esc keeps the word).
import type { SuggestCounts, SuggestPlan, SuggestRequest, SuggestResponse } from '../index.js';
import { MARKS_MAX, TYPED_MAX, afterSpace, allowed, askedKey, backspaced, caretAtWord, charCount, consume, currentMark, findMark, fixOwnsTab, fixRequestOf, greyOf, guessOf, intoWord, judgeTyped, leftBehind, leftOf, midRequestOf, placeMarks, placeOf, punctAfterWord, requestOf, sameGrey, spaceAfterWord, spotOf, startsWord, take, takenCounts, takesBack, textOf, toMid, typedBetween, typedChars, verdictOf, wordAround, wordEnded, type Field, type Gate, type Grey, type Guess, type Mark, type Place, type PlaceState, type Placed, type Taken, type TakeCtx, type View } from './logic.js';

/** What the box is to the suggester. */
export interface Adapter {
  place: Place;
  /** The box as it is now, or null when it has no caret (not focused, gone). */
  read(): Field | null;
  /** Put text at the caret, the way typing it would (so that undo works). */
  insert(text: string): void;
  /**
   * Put `word` in place of the stretch from `start` to `end` of the text (before + after the caret), as one change that can be
   * undone, and keep the caret where it was in relation to the text after it. false when it could not be done.
   */
  replace(start: number, end: number, word: string): boolean | void;
  /** What goes with the text before the caret: the reply being answered, the document before the paragraph, the session. */
  context(): { reply?: string; prev?: string; doc?: string; session?: string };
}

export const DEBOUNCE_MS = 30;
/** The caret must rest this long in a word, which it came to by a caret move, before the word is checked. */
export const REST_MS = 500;
/** The words a caret rested at that are remembered, so that each is asked about once (and the places where a word still being typed was kept). */
const ASKED_MAX = 30;
/** The most fixes counted as shown that are remembered (the same word at the same place is counted once). */
const SHOWN_MAX = 200;
/** A request out this long is given up on at the next keystroke (a connection that hangs must not hold the box). */
export const MAX_FLIGHT_MS = 3000;
/** The most guesses at one time waiting for the word to be finished. */
const GUESSES_MAX = 24;

/** What the suggester needs from outside: the request, the switches, and this client's id (one per browser tab). */
export interface Outside {
  send: (req: SuggestRequest, signal: AbortSignal) => Promise<SuggestResponse | null>;
  gate: () => Gate;
  client: string;
  /** Told what suggestions did, as counts only (batch them, for example with `UsageBatch`). */
  count?: (c: Partial<SuggestCounts>) => void;
  /** Told whether a guess, shown or not, was right: how sure it was and which plan made it, never the word. */
  judge?: (plan: SuggestPlan, conf: number, right: boolean) => void;
  /** Told which word the person kept as typed (Esc on its fix): the engine never offers it as a typo again. */
  keep?: (word: string) => void;
  /** How long the caret rests before its word is checked (ms; REST_MS). */
  rest?: number;
}

/** What a request under way is. */
interface Flight {
  /** The box when it was sent. */
  field: Field;
  /** The box as it was asked about: the same, but for a caret that rests at the beginning of a word (asked about as from inside it). */
  asked: Field;
  ctl: AbortController;
  at: number;
  /** all: the word at the caret and a fix; fix: a fix alone. */
  kind: 'all' | 'fix';
  /** The word asked for is inside a text. */
  mid: boolean;
  /** The word the caret rests at, as it is remembered: forgotten again when the request has no answer. */
  key?: string;
}

/** Why a fix is asked for alone: a word was just ended, or the caret rests at one. */
type FixWhy = 'ended' | 'rest';

const same = (a: Field | null, b: Field | null) => !!a && !!b && a.before === b.before && a.after === b.after && (a.picked ?? '') === (b.picked ?? '') && a.id === b.id && !!a.selected === !!b.selected && !!a.composing === !!b.composing;

export class Suggester {
  grey: Grey | null = null;
  /** The grey word showing is a suggestion inside a text. */
  mid = false;
  /** What was last told (the view). */
  view: View = { grey: null, mid: false, marks: [], fix: null };
  /** The text its places are in: the box's when it was last read. */
  text = '';
  /** The words typed wrong that were found, in every box this one controls (an editor: every paragraph). */
  marks: Mark[] = [];
  /** Esc hid what shows: nothing shows until the next word begins. */
  private hidden = false;
  private last: Field | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** An ask for the word at the caret is waiting for its pause to end. */
  private waiting = false;
  /** The pause before a fix of its own is asked for (punctuation typed, or the caret at rest). */
  private fixTimer: ReturnType<typeof setTimeout> | undefined;
  /** That pause is for a word just ended. */
  private endedDue = false;
  /** The box as it was when the word at the caret was last asked for (its answer may hold a fix: no other is needed there). */
  private allAt: Field | null = null;
  /** A fix of its own is wanted but a request is out: it is asked for when that answers. */
  private fixWait: FixWhy | null = null;
  /** The request under way: what the box was when it was sent. */
  private flight: Flight | null = null;
  /** The box as it was when it lost the focus. */
  private away: Field | null = null;
  private inserting = false;
  /** The grey word showing is a suggestion that has been counted as shown and has no outcome yet. */
  private live = false;
  /** The person typed letters of what shows: an answer with nothing to show leaves it. */
  private confirmed = false;
  /** The guesses waiting for the word to be finished, and the one of them whose letters show. */
  private guesses: Guess[] = [];
  private shownGuess: Guess | null = null;
  /** The caret's place: whether a word is put in before another, and whether something was typed there. */
  private place: PlaceState | null = null;
  /** The marks the caret has left (moved away from, or gone on by more than 6 words): their chip shows again only when the caret is in them. */
  private passed = new Set<Mark>();
  /** The words kept as typed in this box (lower case): never marked again. */
  private kept = new Set<string>();
  /** Where a word still being typed was kept: however it goes on there, it is not marked again. */
  private keptAt: Pick<Mark, 'id' | 'left' | 'typed'>[] = [];
  /** The fixes counted as shown (typed, word and what stood before it). */
  private shownFixes: string[] = [];
  /** The words the caret rested at (the 16 characters before and the word) that were asked about. */
  private asked: string[] = [];
  private seq = 0;
  private told = '';
  /** The language the engine answered with, for the grey word showing (it says how words are spaced). */
  private lang: string | undefined;
  /** A space was added after a word Tab or → took, and nothing has happened since: the next punctuation typed takes it back. */
  private added: { before: string; after: string; id?: string; lang?: string; mid: boolean } | null = null;

  constructor(
    private ad: Adapter,
    private on: (v: View) => void,
    private out: Outside,
  ) {}

  // ---- what is told: the grey word, the marks, and the chip

  /** Which marks stand in the box as it is (`f`), with where. */
  private placed(f: Field): Placed[] {
    return placeMarks(textOf(f), this.marks.filter((m) => m.id === f.id));
  }

  /** The mark whose chip shows now, if any. */
  private current(f: Field): Placed | null {
    if (f.selected || f.composing || !this.fixOn()) return null;
    return currentMark(this.placed(f), textOf(f), f.before.length, this.passed);
  }

  /** A fix's chip shows for the word the caret is in or right after: Tab is its, and no word is suggested inside a text there. */
  private fixHere(f: Field): boolean {
    const c = this.current(f);
    return !!c && caretAtWord(textOf(f), c.spot, f.before.length);
  }

  /** What the box shows now, told to whoever draws it when any of it changed. */
  private publish() {
    const f = this.last;
    const placed = f && this.fixOn() ? this.placed(f) : [];
    const text = (this.text = f ? textOf(f) : '');
    const cur = f && placed.length ? this.current(f) : null;
    const v: View = {
      grey: this.grey,
      mid: !!this.grey && this.mid,
      marks: placed.map((x) => x.spot).sort((a, b) => a.start - b.start),
      fix: cur ? { start: cur.spot.start, end: cur.spot.end, typed: text.slice(cur.spot.start, cur.spot.end), word: cur.mark.word, tab: fixOwnsTab(text, cur.spot, f!.before.length, !!this.grey) } : null,
    };
    const k = JSON.stringify(v);
    if (k === this.told) return;
    this.told = k;
    this.view = v;
    this.on(v);
  }

  /** Count what suggestions did; a suggestion inside a text counts in the keys of its own. */
  private count(c: Partial<SuggestCounts>) {
    this.out.count?.(this.mid ? toMid(c) : c);
  }

  private show(g: Grey | null, mid = false) {
    if (g === this.grey || (g && this.grey && g.word === this.grey.word && g.next === this.grey.next)) {
      if (!g || mid === this.mid) return this.publish();
    }
    // Hidden with no verdict (Esc, a blur, a caret move, sending): neither right nor wrong.
    if (!g) (this.live = false), (this.shownGuess = null), (this.confirmed = false);
    this.grey = g;
    this.mid = !!g && mid;
    this.publish();
  }

  /** A new suggestion is showing (inside a text, or at its end): counted as shown, and waiting for what the person does with it. */
  private began(mid = false) {
    this.live = true;
    this.shownGuess = null;
    this.confirmed = false;
    this.mid = mid;
    this.count({ shown: 1 });
  }

  /** The suggestion showing has an outcome (taken, typed through, or something else typed): its guess is judged so. */
  private verdict(right: boolean) {
    const g = this.shownGuess;
    if (!g) return;
    this.shownGuess = null;
    this.guesses = this.guesses.filter((x) => x !== g);
    this.out.judge?.(g.plan, g.conf, right);
  }

  /** Keep the guess an answer about `asked` holds, to be judged (one per place in the word: a later one replaces it). */
  private note(asked: Field, r: SuggestResponse | null): Guess | null {
    const g = this.out.judge ? guessOf(asked, r) : null;
    if (!g) return null;
    this.guesses = this.guesses.filter((x) => x === this.shownGuess || x.base.before !== asked.before || x.base.after !== asked.after || x.base.id !== asked.id);
    this.guesses.push(g);
    while (this.guesses.length > GUESSES_MAX) this.guesses.shift();
    return g;
  }

  /** The letters showing are the rest of `g`'s word (`typed` of it typed already): their outcome judges it. */
  private link(g: Guess | null, typed: number) {
    if (g && this.grey?.word && g.word.slice(typed) === this.grey.word && this.guesses.includes(g)) this.shownGuess = g;
  }

  /** Judge the guesses whose word the person has finished by now. */
  private judgeGuesses(now: Field) {
    this.guesses = this.guesses.filter((g) => {
      // (What shows is judged by what is done with it.)
      if (g === this.shownGuess) return true;
      const typed = typedBetween(g.base, now);
      // A second space or a new line where the word would begin: no word was typed there.
      if (typed === null || (/\s$/.test(g.base.before) && /^\s/.test(typed))) return false;
      const right = verdictOf(g.word, typed);
      if (right === undefined) return true;
      this.out.judge?.(g.plan, g.conf, right);
      return false;
    });
  }

  /** No verdict for the guesses waiting (a deletion, a caret move, a paste, the box gone). */
  private forget() {
    this.guesses = [];
    this.shownGuess = null;
  }

  /** The request under way is no longer wanted: its answer is not waited for, and the engine stops working on it. */
  private cancel() {
    const fl = this.flight;
    if (!fl) return;
    this.flight = null;
    fl.ctl.abort();
    this.unasked(fl);
  }

  /** A request that had no answer: the word the caret rested at may be asked about again. */
  private unasked(fl: Flight) {
    if (fl.key) this.asked = this.asked.filter((k) => k !== fl.key);
  }

  /**
   * The space added after a word has stayed (anything but a taking back came next): it counts as a character a suggestion put in. A
   * space taken back is never counted.
   */
  private settle() {
    const a = this.added;
    this.added = null;
    if (a) this.out.count?.(a.mid ? toMid({ saved: 1 }) : { saved: 1 });
  }

  /** Every mark goes (the switch was turned off). */
  private dropMarks() {
    this.marks = [];
    this.passed.clear();
  }

  /** Stop what is under way and show nothing (a blur, a switch turned off, the box gone). The marks stay: they show again when the box has the focus. */
  reset() {
    this.settle();
    clearTimeout(this.timer);
    clearTimeout(this.fixTimer);
    this.waiting = false;
    this.endedDue = false;
    this.fixWait = null;
    this.cancel();
    if (this.last) this.away = this.last;
    this.last = null;
    this.place = null;
    this.allAt = null;
    this.forget();
    this.show(null);
  }

  /** The box may have changed: keep what shows if the person typed exactly its letters, else ask again. */
  sync() {
    if (this.inserting) return;
    let f = this.ad.read();
    const gate = this.out.gate();
    const ok = allowed(gate, this.ad.place);
    if (!ok || !gate.fixTypos) this.dropMarks();
    if (!f || !ok) return this.reset();
    // Suggest inside a text turned off while one shows.
    if (this.mid && this.grey && !gate.midText) this.show(null);
    let prev = this.last;
    if (same(prev, f)) return this.publish();
    const back = this.takeBack(prev, f);
    // Punctuation typed right after the added space: the box now has the space gone, as if the punctuation were typed after the word.
    if (back) [prev, f] = back;
    this.last = f;
    if (this.hidden && startsWord(f)) this.hidden = false;
    // The request under way stays while the box only grows from what it was asked about.
    if (this.flight && (f.selected || typedBetween(this.flight.field, f) === null || Date.now() - this.flight.at > MAX_FLIGHT_MS)) this.cancel();
    const typed = typedBetween(prev, f);
    // What was typed here (not what Tab inserted, which `take` has already read; not a paste or dictation, nor an input method's text).
    const grown = prev?.composing || f.composing ? 0 : typedChars(typed);
    if (grown) this.out.count?.({ typedChars: grown });
    this.place = placeOf(this.place, prev, f, { grown: grown > 0 });
    this.marksMoved(prev ?? this.away, f);
    this.away = null;
    if (this.live && this.grey) {
      if (typed) {
        const v = judgeTyped(this.grey, typed);
        if (v.through || v.wrong || v.fresh) this.count({ typedThrough: v.through, wrong: v.wrong ? 1 : 0, shown: v.fresh ? 1 : 0 });
        if (v.wrong) this.live = false;
        // Judged as a hidden guess is (the whole word, then what ends it), so both count alike: a word typed through and
        // then made longer was not the word. Another letter is wrong at once.
        if (v.wrong) this.verdict(false);
        else if (v.through && this.grey.word) this.shownGuess = null;
      } else if (backspaced(prev, f)) {
        this.count({ wrong: 1 });
        this.live = false;
        // No verdict, as for a hidden guess: Backspace often mends a typo, not the guess (the deletion forgets the guesses below).
      }
    }
    // A deletion, a caret move, a paste or dictation: what the word was meant to be is no longer clear.
    if (prev && (typed === null || charCount(typed) > TYPED_MAX)) this.forget();
    this.judgeGuesses(f);
    this.fixSchedule(prev, f, typed, grown, gate);
    if (this.grey && typed) {
      const rest = consume(this.grey, typed);
      if (rest !== undefined) {
        // Typed what shows: the rest stays, and no new request, until all of it is typed.
        clearTimeout(this.timer);
        this.waiting = false;
        this.show(rest, this.mid);
        if (rest) {
          this.confirmed = true;
          return;
        }
      }
    }
    this.ask(f, false);
  }

  /**
   * The box changed after a space was added after a word. When the person typed one character that ends a word (`, . ; : ! ? ) ] }
   * … % ' ’ -`; not `; : ! ?` in French) right after it, with the caret after it and nothing else changed, the space goes, through the
   * path a typo's fix takes: the box then, and the box before it as if only the word had stood there. null when it stays (and it counts).
   */
  private takeBack(prev: Field | null, f: Field): [Field, Field] | null {
    const a = this.added;
    if (!a) return null;
    // The box only now shows the insertion (it was slow to say so): the space is there, and may be taken back.
    if (prev && !(prev.before === a.before && prev.after === a.after && prev.id === a.id) && f.before === a.before && f.after === a.after && f.id === a.id && !f.selected && !f.composing) return null;
    // The box did it already (an input method, as it committed the key): the space is gone and the mark stands in its place.
    if (prev && !prev.selected && !prev.composing && !f.selected && !f.composing && prev.before === a.before && prev.after === a.after && prev.id === a.id && f.after === prev.after && f.id === prev.id) {
      const word = prev.before.slice(0, -1);
      if (f.before.startsWith(word) && takesBack(f.before.slice(word.length), a.lang)) return (this.added = null), [{ ...prev, before: word }, f];
    }
    const typed = prev && !prev.selected && !prev.composing && !f.selected && !f.composing && prev.before === a.before && prev.after === a.after && prev.id === a.id ? typedBetween(prev, f) : null;
    if (!prev || !typed || !takesBack(typed, a.lang)) return this.settle(), null;
    this.added = null;
    const start = prev.before.length - 1;
    this.inserting = true;
    let done: boolean | void;
    try {
      done = this.ad.replace(start, start + 1 + typed.length, typed);
    } finally {
      this.inserting = false;
    }
    const f2 = this.ad.read();
    const word = prev.before.slice(0, start);
    if (done === false || !f2 || f2.before !== word + typed || f2.after !== f.after || f2.id !== f.id || f2.selected || f2.composing) {
      // (It could not be done: the space stays.)
      this.out.count?.(a.mid ? toMid({ saved: 1 }) : { saved: 1 });
      return f2 && done !== false ? [prev, f2] : null;
    }
    return [{ ...prev, before: word }, f2];
  }

  /**
   * After a change of the box: the marks that no longer stand in it are gone (a box that was emptied has none), and the ones the
   * caret has left (moved away from, or gone on from by more than 6 words or a line) are passed: their chip shows again only when
   * the caret is in them.
   */
  private marksMoved(prev: Field | null, f: Field) {
    const text = textOf(f);
    this.marks = this.marks.filter((m) => m.id !== f.id || (!!text && !!findMark(text, m)));
    const moved = !!prev && prev.id === f.id && textOf(prev) === text && prev.before.length !== f.before.length;
    for (const x of this.placed(f)) {
      if (x.spot.start <= f.before.length && f.before.length <= x.spot.end) this.passed.delete(x.mark);
      else if (moved || leftBehind(text, x.spot, f.before.length)) this.passed.add(x.mark);
    }
    for (const m of this.passed) if (!this.marks.includes(m)) this.passed.delete(m);
  }

  /** Whether words typed wrong are looked for here now. */
  private fixOn(): boolean {
    const g = this.out.gate();
    return g.fixTypos && allowed(g, this.ad.place);
  }

  /**
   * Ask for a fix of its own after punctuation was typed right after a word (at the usual pause; a space too, where the word
   * at the caret is not asked for, whose answer would hold the fix), or once the caret has rested (REST_MS) in or at the end of a
   * word that it came to by a caret move.
   */
  private fixSchedule(prev: Field | null, f: Field, typed: string | null, grown: number, gate: Gate) {
    clearTimeout(this.fixTimer);
    // (More punctuation in the pause after the first: still to be asked for.)
    const due = this.endedDue && wordEnded(f.before);
    this.endedDue = false;
    if (typed === null) this.fixWait = null;
    if (!gate.fixTypos || f.selected || f.composing) return;
    if (typed && grown && (due || punctAfterWord(f.before) || (spaceAfterWord(f.before) && !this.spot(f)))) {
      this.endedDue = true;
      this.fixTimer = setTimeout(() => this.fixFire('ended'), DEBOUNCE_MS);
      return;
    }
    const arrived = !prev || prev.id !== f.id || (textOf(prev) === textOf(f) && (prev.before.length !== f.before.length || !!prev.selected));
    if (arrived && wordAround(textOf(f), f.before.length)) this.fixTimer = setTimeout(() => this.fixFire('rest'), this.out.rest ?? REST_MS);
  }

  private fixFire(why: FixWhy) {
    this.endedDue = false;
    const f = this.ad.read();
    // (A change not read yet is asked about once it is.)
    if (!f || f.selected || f.composing || !this.fixOn() || !same(this.last, f)) return;
    let key: string | undefined;
    if (why === 'ended') {
      if (!wordEnded(f.before) && !spaceAfterWord(f.before)) return;
    } else {
      // The word at the caret was asked for as it is: its answer has the fix too.
      if (same(this.allAt, f)) return;
      const text = textOf(f);
      const w = wordAround(text, f.before.length);
      if (!w) return;
      key = askedKey(text, w);
      if (this.asked.includes(key)) return;
    }
    // Never two requests at once: it is asked for when the one out has answered.
    if (this.flight || this.waiting) return void (this.fixWait = why);
    if (key) {
      this.asked.push(key);
      if (this.asked.length > ASKED_MAX) this.asked.shift();
    }
    this.fly(f, 'fix', false, key);
  }

  /** A request has answered: a fix of its own that waited for it goes now, unless the word at the caret is asked for (its answer has the fix too). */
  private afterFlight() {
    const why = this.fixWait;
    if (!why || this.flight || this.waiting) return;
    this.fixWait = null;
    this.fixFire(why);
  }

  /** Where a word may be suggested now: at the end of a text, inside it, or nowhere. */
  private spot(f: Field): 'end' | 'mid' | null {
    const where = this.hidden ? null : spotOf(f, { typed: !!this.place?.typed, seam: !!this.place?.seam });
    return where === 'mid' && !this.out.gate().midText ? null : where;
  }

  /**
   * Ask for a suggestion at the caret, after a pause of 30 ms. `keep`: what shows stays until the answer. While a
   * request is under way none is sent: its answer asks about the box as it is then.
   */
  private ask(f: Field, keep: boolean) {
    clearTimeout(this.timer);
    this.waiting = false;
    if (!keep) this.show(null);
    const where = this.spot(f);
    if (!where) return this.show(null);
    if (this.flight) return;
    this.waiting = true;
    this.timer = setTimeout(() => {
      this.waiting = false;
      this.fly(f, 'all', where === 'mid');
    }, DEBOUNCE_MS);
  }

  /** Send a request for the box as it is: the word at the caret (and a fix), or a fix alone (`key`: of the word the caret rests at). */
  private fly(f: Field, kind: Flight['kind'], mid: boolean, key?: string) {
    const flight: Flight = (this.flight = { field: f, asked: key ? intoWord(f) : f, ctl: new AbortController(), at: Date.now(), kind, mid, key });
    if (kind === 'all') {
      this.allAt = f;
      this.fixWait = null;
    }
    new Promise<SuggestResponse | null>((res) => {
      const ctx = this.ad.context();
      const req = kind === 'fix' ? fixRequestOf(this.ad.place, flight.asked, ctx, this.out.client) : mid ? midRequestOf(this.ad.place, f, ctx, this.out.client, !!this.place?.seam) : requestOf(this.ad.place, f, ctx, this.out.client);
      res(this.out.send(req, flight.ctl.signal));
    })
      .catch(() => null)
      .then((r) => {
        if (this.flight !== flight) return;
        this.flight = null;
        if (!r) this.unasked(flight);
        this.answered(flight.field, r, flight);
        this.afterFlight();
      });
  }

  /**
   * An answer about the box as it was (`asked`): shown if the box is still so; what is left of it if the person has
   * since typed letters of its grey word; else dropped. A box that has moved on is asked about again. A fix in it is taken
   * when the word still stands where it was found.
   */
  private answered(asked: Field, r: SuggestResponse | null, fl: Flight) {
    // A change not read yet (its event is still to be handled) is read first, so no letter is used up twice.
    if (!same(this.last, this.ad.read())) this.sync();
    const now = this.ad.read();
    if (!now || !allowed(this.out.gate(), this.ad.place)) return;
    const typed = typedBetween(asked, now);
    if (typed !== null && !now.selected && !now.composing) {
      this.takeFix(fl.asked, now, r, typed === '');
      if (fl.kind === 'all') {
        // A guess inside a text is never judged: the thresholds are fitted to the words at the end of a text.
        const guess = fl.mid ? null : this.note(asked, r);
        let g = afterSpace(greyOf(r), asked.before);
        if (g) this.lang = r?.lang;
        // Inside a text one chip shows at a time, and a word typed wrong comes first.
        if (fl.mid) g = g?.word && !this.fixHere(now) ? { word: g.word, next: '' } : null;
        if (!typed) this.apply(g, guess, fl.mid);
        else if (g && !this.grey && !this.hidden) {
          const rest = consume(g, typed);
          const left = rest ? afterSpace(rest, now.before) : null;
          if (left) {
            this.began(fl.mid);
            this.show(left, fl.mid);
            this.confirmed = true;
            this.link(guess, typed.length);
          }
        }
      }
      if (this.mid && this.grey && this.fixHere(now)) this.show(null);
      this.judgeGuesses(now);
    }
    if (!same(now, asked)) this.ask(now, !!this.grey);
    this.publish();
  }

  /** An answer for the box as it is now. */
  private apply(g: Grey | null, guess: Guess | null, mid: boolean) {
    if (!g) {
      if (!this.confirmed) this.show(null);
      return;
    }
    if (sameGrey(g, this.grey) && mid === this.mid) return;
    // The same grey word with another next word is the same suggestion.
    if (this.live && g.word && g.word === this.grey?.word && mid === this.mid) return this.show(g, mid);
    this.began(mid);
    this.show(g, mid);
    this.link(guess, 0);
  }

  // ---- words typed wrong

  /**
   * The fix an answer holds becomes a mark when, in the text as it was asked about, the word stands where it says and it still
   * stands in the box now; an answer for the same place with no fix takes away the open mark there (a closed one stays). No answer
   * at all (the models are loading, the request was dropped) changes nothing.
   */
  private takeFix(asked: Field, now: Field, r: SuggestResponse | null, unchanged: boolean) {
    if (!r || !this.fixOn()) return;
    const text = asked.before + asked.after;
    const caret = asked.before.length;
    const fx = r.fix;
    // An answer about the box as it is, with nothing about the word at the caret: the open mark there (found earlier in it) is no longer one.
    if (unchanged) {
      this.marks = this.marks.filter((m) => {
        if (!m.open || m.id !== asked.id) return true;
        const s = findMark(text, m);
        if (!s || !caretAtWord(text, s, caret)) return true;
        return !!fx?.typed && !!fx.word && s.start < caret - fx.back + fx.typed.length && caret - fx.back < s.end;
      });
    }
    if (!fx?.typed || !fx.word) return;
    const from = caret - fx.back;
    if (from < 0 || text.slice(from, from + fx.typed.length) !== fx.typed || this.kept.has(fx.typed.toLowerCase())) return;
    const m: Mark = { typed: fx.typed, word: fx.word, conf: fx.conf, open: !!fx.open, left: leftOf(text, from), at: 0, id: asked.id };
    if (this.keptAt.some((k) => k.id === m.id && k.left === m.left && m.typed.startsWith(k.typed))) return;
    const spot = findMark(textOf(now), m);
    if (!spot) return;
    // The word before the one being typed is told again with each answer: a mark that is there already stays as it is.
    if (!m.open && this.marks.some((x) => !x.open && x.id === m.id && x.left === m.left && x.typed === m.typed && x.word === m.word)) return;
    // A mark at this place is the same word, judged again (an open one as it has gone on since): this one takes its place, and is not counted as another.
    const n = this.marks.length;
    this.marks = this.marks.filter((x) => {
      if (x.id !== m.id) return true;
      if (x.left === m.left && x.typed === m.typed) return false;
      const s = x.open ? findMark(textOf(now), x) : null;
      return !(s && s.start < spot.end && spot.start < s.end);
    });
    const again = this.marks.length < n;
    m.at = ++this.seq;
    this.marks.push(m);
    while (this.marks.length > MARKS_MAX) this.marks.shift();
    const key = `${m.typed}\u0000${m.word}\u0000${m.left}`;
    if (this.shownFixes.includes(key)) return;
    this.shownFixes.push(key);
    if (this.shownFixes.length > SHOWN_MAX) this.shownFixes.shift();
    if (!again) this.out.count?.({ fixShown: 1 });
  }

  private removeMark(m: Mark) {
    this.marks = this.marks.filter((x) => x !== m);
    this.passed.delete(m);
  }

  /** The right word goes in the place of the word at the caret (Tab, or a tap on its chip), and the box is read again. */
  accept() {
    const f = this.ad.read();
    const cur = f && this.current(f);
    if (!f || !cur) return;
    const { mark, spot } = cur;
    const caret = f.before.length;
    // An open mark's word was still being typed: it is replaced from its start to the caret.
    const end = mark.open && caret >= spot.start && caret <= spot.end ? caret : spot.end;
    this.settle();
    clearTimeout(this.timer);
    clearTimeout(this.fixTimer);
    this.waiting = false;
    this.cancel();
    this.inserting = true;
    let done: boolean | void;
    try {
      done = this.ad.replace(spot.start, end, mark.word);
    } finally {
      this.inserting = false;
    }
    this.removeMark(mark);
    const f2 = this.ad.read();
    const seam = !!this.place?.seam && this.place.after === f2?.after && this.place.id === f2?.id;
    this.last = f2;
    if (done === false) return void this.publish();
    this.out.count?.({ fixTaken: 1 });
    this.forget();
    if (f2) {
      // As after typing there: the word at the caret may be asked for again.
      this.place = { before: f2.before, after: f2.after, id: f2.id, seam, typed: true };
      this.marksMoved(null, f2);
    }
    this.show(null);
    if (f2) this.ask(f2, false);
    this.publish();
  }

  /** The word is kept as it stands (Esc, or the chip's ×): its mark goes, and it is never marked again in this box, nor by the engine. */
  keep() {
    const f = this.ad.read() ?? this.last;
    const cur = f && this.current(f);
    if (!f || !cur) return;
    const { mark, spot } = cur;
    const word = textOf(f).slice(spot.start, spot.end);
    this.removeMark(mark);
    this.kept.add(word.toLowerCase());
    if (mark.open) {
      this.keptAt.push({ id: mark.id, left: mark.left, typed: mark.typed });
      if (this.keptAt.length > ASKED_MAX) this.keptAt.shift();
    }
    this.out.keep?.(word);
    this.out.count?.({ fixKept: 1 });
    this.publish();
  }

  /** A key press, before the box's own handling: true when it was taken (Tab, → at the end, Esc). */
  key(e: { key: string; shiftKey: boolean; ctrlKey: boolean; metaKey: boolean; altKey: boolean; isComposing?: boolean; preventDefault(): void; stopPropagation(): void }): boolean {
    if (e.isComposing) return false;
    const plain = !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey;
    // A word typed wrong, with Tab to put the right one in: the chip's keys, while its Tab is not the grey word's.
    if (this.view.fix?.tab && plain && (e.key === 'Tab' || e.key === 'Escape')) {
      const f = this.ad.read();
      // (Not for a chip about to go: the box has changed since it was drawn.)
      if (f && this.current(f)) {
        e.preventDefault();
        if (e.key === 'Tab') this.accept();
        else {
          e.stopPropagation();
          this.keep();
        }
        return true;
      }
    }
    const g = this.grey;
    if (!g) return false;
    if (e.key === 'Escape' && plain) {
      e.preventDefault();
      e.stopPropagation();
      this.hidden = true;
      this.cancel();
      clearTimeout(this.timer);
      this.waiting = false;
      this.show(null);
      return true;
    }
    if (!plain) return false;
    if (e.key === 'Tab') {
      e.preventDefault();
      this.tab();
      return true;
    }
    if (e.key === 'ArrowRight') {
      const f = this.ad.read();
      // Inside a text → is the box's own: the caret moves.
      if (!f || f.after.length) return false;
      e.preventDefault();
      this.take(g, true, f);
      return true;
    }
    return false;
  }

  /** What Tab does with the grey word (also a tap on the chip of one inside a text): takes the word, and the next one becomes the one shown. */
  tab() {
    const g = this.grey;
    if (!g) return;
    this.take(g, false, this.ad.read());
  }

  /** Put what was taken in the box (`all`: → took the word and the next one), with a space after it when the rules say so, and show what follows it. */
  private take(g: Grey, all: boolean, at: Field | null) {
    this.settle();
    const gate = this.out.gate();
    const ctx: TakeCtx | undefined = at ? { before: at.before, after: at.after, lang: this.lang, spaceAfter: gate.spaceAfter !== false } : undefined;
    const t: Taken = take(g, all, ctx);
    const mid = this.mid;
    // Right, and the keystrokes it saved (the added space counts once it has stayed); what it inserts is read as the box's state now, so it is never counted as typed.
    this.count(takenCounts(g, t.space ? t.insert.slice(0, -1) : t.insert, all));
    if (this.grey?.word) this.verdict(true);
    this.live = false;
    this.shownGuess = null;
    this.confirmed = false;
    this.cancel();
    clearTimeout(this.fixTimer);
    const prev = this.last;
    this.inserting = true;
    try {
      this.ad.insert(t.insert);
    } finally {
      this.inserting = false;
    }
    const f = this.ad.read();
    this.last = f;
    // The box as the insertion makes it (a program that is slow to say its text may still read as before; `takeBack` finds it so when it catches up).
    if (t.space && at && !at.selected && !at.composing) this.added = { before: at.before + t.insert, after: at.after, id: at.id, lang: this.lang, mid };
    else if (f && t.space && f.before.endsWith(' ')) this.added = { before: f.before, after: f.after, id: f.id, lang: this.lang, mid };
    if (f) {
      // Taking a suggestion is typing there: a word may be suggested inside a text from here on.
      this.place = placeOf(this.place, prev, f, { grown: false, tab: true });
      this.marksMoved(null, f);
    }
    // The next word is now the grey word: a new suggestion.
    if (t.grey) this.began();
    this.show(t.grey);
    if (f) this.ask(f, !!t.grey);
  }
}
