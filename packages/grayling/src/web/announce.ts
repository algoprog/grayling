// What a screen reader is told (docs/accessibility.md): a text box of a web page cannot tell whether a screen reader runs, so a suggestion
// that has stood for 1.2 s is put in a polite live region that cannot be seen ("Suggestion: questions. Tab takes it."). The grey text and
// the chips themselves are hidden from screen readers (the box's own text is what is being read).
//
// One region per page, shared by every box and taken away with the last `destroy`. It is visually hidden the way assistive text is
// (a 1 px clipped box, not `display:none`, which a screen reader would skip).
import { chipsOf, type View } from './logic.js';
import { typedLetters } from './dom.js';
import { DEFAULT_LABELS, type Labels } from './ui.js';

/** A suggestion that has stood this long (ms) unchanged is announced. */
export const ANNOUNCE_MS = 1200;

/** What is announced: the whole word, or a word typed wrong and the word for it. */
export type Spoken = { kind: 'word'; word: string } | { kind: 'fix'; word: string; typed: string };

/**
 * What a view says to a screen reader: the right word of a fix that Tab puts in, else the whole word of the grey suggestion (the letters
 * typed and the rest of it). Only what a key takes is announced. `before` is the text before the caret.
 */
export function spokenOf(v: View, before: string): Spoken | null {
  const { fix } = chipsOf(v);
  if (fix?.tab) return { kind: 'fix', word: fix.word, typed: fix.typed };
  if (v.grey && (v.grey.word || v.grey.next)) {
    const word = (typedLetters(before) + v.grey.word).trim();
    return word ? { kind: 'word', word } : null;
  }
  return null;
}

const sameSpoken = (a: Spoken | null, b: Spoken | null) => !!a && !!b && a.kind === b.kind && a.word === b.word && (a.kind === 'fix' ? a.typed : '') === (b.kind === 'fix' ? b.typed : '');

const HIDDEN: Record<string, string> = {
  position: 'absolute',
  width: '1px',
  height: '1px',
  margin: '-1px',
  padding: '0',
  border: '0',
  overflow: 'hidden',
  clip: 'rect(0 0 0 0)',
  clipPath: 'inset(50%)',
  whiteSpace: 'nowrap',
};

interface Region {
  el: HTMLElement;
  users: number;
}
const regions = new WeakMap<Document, Region>();

function acquire(doc: Document): HTMLElement {
  let r = regions.get(doc);
  if (!r) {
    const el = doc.createElement('div');
    el.setAttribute('role', 'status');
    el.setAttribute('aria-live', 'polite');
    el.setAttribute('aria-atomic', 'true');
    el.setAttribute('data-grayling-live', '');
    Object.assign(el.style, HIDDEN);
    doc.body.append(el);
    r = { el, users: 0 };
    regions.set(doc, r);
  }
  r.users++;
  return r.el;
}

function release(doc: Document) {
  const r = regions.get(doc);
  if (!r || --r.users > 0) return;
  r.el.remove();
  regions.delete(doc);
}

export interface AnnouncerOptions {
  /** Your words (`suggestion`, `correction`, `tab`). */
  labels?: Partial<Labels>;
  /** How long a suggestion must stand before it is announced (ms; 1200). */
  after?: number;
}

/**
 * Announces what a box shows. Call `show` with what stands now (`spokenOf(view, before)`, or null) every time the view changes: a
 * suggestion is announced once, when it has stood for 1.2 s, and the region is emptied when it goes. Nothing is announced while an input
 * method composes (`listen(box)` watches for it). `destroy` takes the region away when no other box uses it.
 */
export class Announcer {
  private labels: Labels;
  private doc: Document;
  private region: HTMLElement | null;
  private after: number;
  /** What stands and is not announced yet, and the timer that will say it. */
  private pending: Spoken | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** What was announced and still stands. */
  private said: Spoken | null = null;
  private composing = false;

  constructor(doc: Document = document, o: AnnouncerOptions = {}) {
    this.doc = doc;
    this.labels = { ...DEFAULT_LABELS, ...o.labels };
    this.after = o.after ?? ANNOUNCE_MS;
    this.region = acquire(doc);
  }

  /** Watch a box for an input method composing (nothing is announced then). Returns what stops it. */
  listen(box: EventTarget): () => void {
    const start = () => ((this.composing = true), this.clear());
    const end = () => (this.composing = false);
    box.addEventListener('compositionstart', start);
    box.addEventListener('compositionend', end);
    return () => {
      box.removeEventListener('compositionstart', start);
      box.removeEventListener('compositionend', end);
      this.composing = false;
    };
  }

  /** What stands now (null: nothing). */
  show(what: Spoken | null) {
    if (!this.region) return;
    if (!what || this.composing) return this.clear();
    if (sameSpoken(what, this.said)) return this.cancel();
    if (sameSpoken(what, this.pending)) return;
    this.cancel();
    this.pending = what;
    this.timer = setTimeout(() => this.say(), this.after);
  }

  private say() {
    this.timer = undefined;
    const p = this.pending;
    this.pending = null;
    if (!p || !this.region) return;
    const key = this.labels.tab();
    this.region.textContent = p.kind === 'word' ? this.labels.suggestion(p.word, key) : this.labels.correction(p.word, p.typed, key);
    this.said = p;
  }

  private cancel() {
    if (this.timer !== undefined) clearTimeout(this.timer);
    this.timer = undefined;
    this.pending = null;
  }

  /** Nothing shows: what is waiting is dropped, and what was said is taken out of the region (so that it is not read again later). */
  clear() {
    this.cancel();
    this.said = null;
    if (this.region) this.region.textContent = '';
  }

  destroy() {
    if (!this.region) return;
    this.clear();
    this.region = null;
    release(this.doc);
  }
}
