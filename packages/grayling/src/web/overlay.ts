// What a plain text box shows without a framework: a mirror of the box laid over it (the grey rest of the word and the next
// word, and the marks on words typed wrong, drawn with the box's own font so that they sit exactly where the text would), and
// the chips, fixed in the page's body (the right word for one typed wrong, and a word suggested inside a text). React gets
// the same from react/index.tsx; both follow the same rules (logic.ts: chipsOf, moveSpot, diffLetters).
import { CLOSE_ICON, DEFAULT_CLASSES, DEFAULT_LABELS, type Attributes, type Classes, type Labels } from './ui.js';
import { LAYER_STYLE, MIRROR_STYLE, followBox, followChip, isTouch, placeChip, placeMirror, segments, typedLetters, type TextBox } from './dom.js';
import { chipsOf, diffLetters, moveSpot, type FixView, type Grey, type View } from './logic.js';

export interface OverlayOptions {
  classes?: Partial<Classes>;
  labels?: Partial<Labels>;
  attributes?: Attributes;
  /** The key drawn beside a word on a chip (default: a <kbd> with the label). */
  kbd?: (label: string) => Node;
  /** The person tapped the fix chip's word. */
  onAccept: () => void;
  /** The person tapped the fix chip's ×. */
  onKeep: () => void;
  /** The person tapped the chip over a text. */
  onTake: () => void;
}

/** What the suggester told, and the text before the caret when it did. */
export interface Shown {
  v: View;
  before: string;
}

function el<K extends keyof HTMLElementTagNameMap>(doc: Document, tag: K, cls = '', attrs?: Record<string, string>): HTMLElementTagNameMap[K] {
  const e = doc.createElement(tag);
  if (cls) e.className = cls;
  for (const [k, v] of Object.entries(attrs ?? {})) e.setAttribute(k, v);
  return e;
}

const style = (e: HTMLElement, s: Record<string, string>) => Object.assign(e.style, s);

interface Mirror {
  box: HTMLElement;
  place: () => void;
  stop: () => void;
}

interface Chip {
  kind: 'fix' | 'mid';
  layer: HTMLElement;
  inner: HTMLElement;
  anchor: () => DOMRect | null;
  place: () => void;
  stop: () => void;
}

export class Overlay {
  private classes: Classes;
  private labels: Labels;
  private doc: Document;
  private grey: Mirror | null = null;
  private marks: Mirror | null = null;
  private markEl: HTMLElement | null = null;
  private caretEl: HTMLElement | null = null;
  private chip: Chip | null = null;

  constructor(
    private ta: TextBox,
    private o: OverlayOptions,
  ) {
    this.classes = { ...DEFAULT_CLASSES, ...o.classes };
    this.labels = { ...DEFAULT_LABELS, ...o.labels };
    this.doc = ta.ownerDocument;
  }

  /** A mirror laid over the box, right after it, and kept there. */
  private mirror(cls: string, attrs: Record<string, string> | undefined, extra: Record<string, string> = {}): Mirror {
    const box = el(this.doc, 'div', cls, { 'aria-hidden': 'true', translate: 'no', ...attrs });
    style(box, { ...MIRROR_STYLE, ...extra });
    this.ta.after(box);
    const place = () => placeMirror(box, this.ta);
    const stop = followBox(place, this.ta);
    return { box, place, stop };
  }

  private drop(m: Mirror | null) {
    m?.stop();
    m?.box.remove();
  }

  /** The textarea's text, wrapped as it wraps it: its text up to the caret unseen, then the grey words. */
  private drawGrey(before: string, g: Grey) {
    const m = (this.grey ??= this.mirror(this.classes.mirror, undefined));
    const hidden = el(this.doc, 'span');
    hidden.style.visibility = 'hidden';
    hidden.textContent = before;
    const tip = el(this.doc, 'span', '', this.o.attributes?.grey);
    const word = el(this.doc, 'span', this.classes.grey);
    word.textContent = g.word;
    tip.append(word);
    if (g.next) {
      const next = el(this.doc, 'span', this.classes.greyNext);
      next.textContent = g.next;
      tip.append(next);
    }
    m.box.replaceChildren(hidden, tip);
    m.place();
  }

  /** Exactly the box's text, its letters unseen, with each word typed wrong marked (so that nothing shifts), and an empty span at the caret where a chip points at. */
  private drawMarks(text: string, marks: { start: number; end: number }[], fixAt: number | null, caret: number | null) {
    const m = (this.marks ??= this.mirror(`${this.classes.marks}`, this.o.attributes?.marks, { color: 'transparent' }));
    this.markEl = null;
    this.caretEl = null;
    const parts: (Node | string)[] = [];
    for (const s of segments(text, marks, fixAt, caret)) {
      if ('caret' in s) {
        this.caretEl = el(this.doc, 'span');
        parts.push(this.caretEl);
      } else if (s.marked) {
        const e = el(this.doc, 'span', this.classes.mark);
        e.textContent = s.text;
        if (s.first) this.markEl = e;
        parts.push(e);
      } else parts.push(s.text);
    }
    // A textarea has an empty last line after a line break, which a block of text has only when something stands on it.
    if (text.endsWith('\n')) parts.push('​');
    m.box.replaceChildren(...parts);
    m.place();
  }

  private kbd(label: string, dim: boolean): Node {
    const k = this.o.kbd ? this.o.kbd(label) : Object.assign(el(this.doc, 'kbd', this.classes.kbd), { textContent: label });
    if (!dim) return k;
    const w = el(this.doc, 'span', this.classes.chipDim);
    w.append(k);
    return w;
  }

  private part(label: string, onClick: () => void): HTMLButtonElement {
    const b = el(this.doc, 'button', this.classes.chipPart, { type: 'button', tabindex: '-1', 'aria-label': label });
    b.addEventListener('click', onClick);
    return b;
  }

  private fixContent(fix: FixView): HTMLElement {
    const d = diffLetters(fix.typed, fix.word);
    const box = el(this.doc, 'div', this.classes.chipBox);
    const bar = el(this.doc, 'span', this.classes.chipBar, { 'aria-hidden': 'true' });
    const accept = this.part(this.labels.replace(fix.word), this.o.onAccept);
    const words = el(this.doc, 'span', '', { translate: 'no' });
    const strong = el(this.doc, 'span', this.classes.chipStrong);
    strong.textContent = d.mid;
    words.append(d.pre, strong, d.post);
    accept.append(words);
    if (!isTouch()) accept.append(this.kbd(this.labels.tab(), !fix.tab));
    const close = el(this.doc, 'button', this.classes.chipClose, { type: 'button', tabindex: '-1', 'aria-label': this.labels.keep() });
    close.innerHTML = CLOSE_ICON;
    close.addEventListener('click', this.o.onKeep);
    box.append(bar, accept, close);
    return box;
  }

  private midContent(typed: string, word: string): HTMLElement {
    const box = el(this.doc, 'div', this.classes.chipBox);
    const take = this.part(this.labels.complete(typed + word), this.o.onTake);
    const words = el(this.doc, 'span', '', { translate: 'no' });
    const t = el(this.doc, 'span', this.classes.chipTyped);
    t.textContent = typed;
    const r = el(this.doc, 'span', this.classes.chipRest);
    r.textContent = word;
    words.append(t, r);
    take.append(words);
    if (!isTouch()) take.append(this.kbd(this.labels.tab(), false));
    box.append(take);
    return box;
  }

  /** A chip's fixed layer: one kind at a time (a new kind replaces the one before). */
  private showChip(kind: Chip['kind'], content: HTMLElement, anchor: () => DOMRect | null) {
    if (this.chip && this.chip.kind !== kind) this.dropChip();
    let c = this.chip;
    if (!c) {
      // Hidden from screen readers: the box's own text is what is read, and `announce` says what is suggested (announce.ts).
      const layer = el(this.doc, 'div', this.classes.layer, { 'data-grayling-chip': '', 'aria-hidden': 'true', ...this.o.attributes?.chip });
      style(layer, LAYER_STYLE);
      // Never takes the focus: a press on it must leave the caret where it is in the box.
      const keep = (e: Event) => e.preventDefault();
      layer.addEventListener('pointerdown', keep);
      layer.addEventListener('mousedown', keep);
      const inner = el(this.doc, 'div', this.classes.chip);
      layer.append(inner);
      this.doc.body.append(layer);
      const place = () => this.chip && placeChip(this.chip.layer, this.chip.anchor(), this.ta);
      const f = followChip(layer, () => this.ta, place);
      c = this.chip = { kind, layer, inner, anchor, place, stop: f.stop };
    }
    c.anchor = anchor;
    c.inner.replaceChildren(content);
    c.place();
  }

  private dropChip() {
    this.chip?.stop();
    this.chip?.layer.remove();
    this.chip = null;
  }

  private static rectOf(n: HTMLElement | null): DOMRect | null {
    return n?.isConnected ? (n.getClientRects()[0] ?? n.getBoundingClientRect()) : null;
  }

  /** Draw what the suggester told, with the box's text as it is now. `known` is the text the places in `shown` are in. */
  update(shown: Shown | null, known: string) {
    if (!shown) return this.clear();
    const { v, before } = shown;
    const { fix, mid } = chipsOf(v);
    const text = this.ta.value;
    // A letter typed since the box was last read moves the words after it: drawn with them, not a letter off until it is read again.
    const marks = v.marks.flatMap((m) => moveSpot(m, known, text) ?? []);
    if (v.grey && !v.mid) this.drawGrey(before, v.grey);
    else (this.drop(this.grey), (this.grey = null));
    if (marks.length > 0 || mid) this.drawMarks(text, marks, fix ? (moveSpot(fix, known, text)?.start ?? null) : null, mid ? before.length : null);
    else (this.drop(this.marks), (this.marks = null), (this.markEl = this.caretEl = null));
    if (fix) this.showChip('fix', this.fixContent(fix), () => Overlay.rectOf(this.markEl));
    else if (mid) this.showChip('mid', this.midContent(typedLetters(before), mid.word), () => Overlay.rectOf(this.caretEl));
    else this.dropChip();
  }

  /** Nothing shows. */
  clear() {
    this.drop(this.grey);
    this.drop(this.marks);
    this.grey = this.marks = this.markEl = this.caretEl = null;
    this.dropChip();
  }

  /** Put the layers where they belong again (the box moved or changed). */
  place() {
    this.grey?.place();
    this.marks?.place();
    this.chip?.place();
  }

  destroy() {
    this.clear();
  }
}
