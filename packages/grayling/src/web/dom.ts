// What a text box's mirror and a chip need from the page, without a framework: putting text in a box the way typing does,
// laying a layer exactly over a box's inside, and placing a chip (fixed in the page's body) at a place on the screen.
// Nothing here runs when the module is loaded, so `grayling/web` can be imported where there is no DOM.
import type { Spot } from './logic.js';

/** A box that suggestions go in. */
export type TextBox = HTMLTextAreaElement | HTMLInputElement;

const isInput = (el: TextBox): el is HTMLInputElement => el.tagName === 'INPUT';

/** The box's value setter that does not go through a framework's wrapper (React tracks the value by its own property). */
function setValue(el: TextBox, value: string) {
  const proto = isInput(el) ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
  const set = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
  if (set) set.call(el, value);
  else el.value = value;
}

/** Whether the box has the focus (in a shadow tree too). */
export function isFocused(el: Element): boolean {
  const root = el.getRootNode() as Document | ShadowRoot;
  return (root.activeElement ?? el.ownerDocument.activeElement) === el;
}

/** Put text in a box at its caret the way typing does, so that Undo takes it out again. */
export function insertInto(el: TextBox, text: string) {
  el.focus();
  el.setSelectionRange(el.selectionEnd, el.selectionEnd);
  if (el.ownerDocument.execCommand?.('insertText', false, text)) return;
  // Where the browser has no insertText for a box: set the value, and tell a framework as typing would.
  const at = el.selectionEnd ?? el.value.length;
  setValue(el, el.value.slice(0, at) + text + el.value.slice(at));
  el.setSelectionRange(at + text.length, at + text.length);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

/**
 * Put `word` in place of the stretch from `start` to `end` of a box's text the way typing does (one change for Undo), and
 * keep its caret where it was in relation to the text after it.
 */
export function replaceIn(el: TextBox, start: number, end: number, word: string): boolean {
  if (start < 0 || end < start || end > el.value.length) return false;
  const tail = el.value.length - Math.max(el.selectionStart ?? 0, end);
  el.focus();
  el.setSelectionRange(start, end);
  if (!el.ownerDocument.execCommand?.('insertText', false, word)) {
    setValue(el, el.value.slice(0, start) + word + el.value.slice(end));
    el.dispatchEvent(new Event('input', { bubbles: true }));
  }
  const at = Math.max(0, el.value.length - tail);
  el.setSelectionRange(at, at);
  return true;
}

const COPIED = [
  'fontFamily',
  'fontSize',
  'fontWeight',
  'fontStyle',
  'fontStretch',
  'fontKerning',
  'fontFeatureSettings',
  'fontVariantLigatures',
  'letterSpacing',
  'wordSpacing',
  'lineHeight',
  'textTransform',
  'textIndent',
  'textAlign',
  'textRendering',
  'tabSize',
  'direction',
  'writingMode',
  'whiteSpace',
  'wordBreak',
  'overflowWrap',
  'lineBreak',
  'paddingTop',
  'paddingRight',
  'paddingBottom',
  'paddingLeft',
] as const;

/** The inline style a mirror always has (so that it is right with no stylesheet): over the box, letting the pointer through. */
export const MIRROR_STYLE = { position: 'absolute', pointerEvents: 'none', boxSizing: 'border-box', overflow: 'hidden', borderWidth: '0' } as const;

/**
 * Lay `mirror` exactly over `ta`'s inside: same font, wrapping, padding, width and scroll. The mirror is positioned in the
 * same box as the textarea (anywhere in the page: its place is measured from where it lands at 0, 0). A one-line input keeps
 * its text on one line, centred, and scrolls sideways with it.
 */
export function placeMirror(mirror: HTMLElement, ta: TextBox) {
  if (!ta.isConnected || !mirror.isConnected) return;
  const cs = getComputedStyle(ta);
  for (const k of COPIED) mirror.style[k as 'fontFamily'] = cs[k as 'fontFamily'];
  const r = ta.getBoundingClientRect();
  // The box's inside, inside its borders. (An <input>'s clientLeft and clientWidth count its padding as border, so its borders are read from its style.)
  let [bl, bt, w, h] = [ta.clientLeft, ta.clientTop, ta.clientWidth, ta.clientHeight];
  if (isInput(ta)) {
    const px = (v: string) => parseFloat(v) || 0;
    bl = px(cs.borderLeftWidth);
    bt = px(cs.borderTopWidth);
    w = r.width - bl - px(cs.borderRightWidth);
    h = r.height - bt - px(cs.borderBottomWidth);
    mirror.style.whiteSpace = 'pre';
    mirror.style.overflowWrap = 'normal';
    mirror.style.wordBreak = 'normal';
    // One line, as high as the inside of the input: its line is centred like the input's own.
    mirror.style.lineHeight = `${Math.max(0, h - px(cs.paddingTop) - px(cs.paddingBottom))}px`;
  }
  mirror.style.left = '0px';
  mirror.style.top = '0px';
  const o = mirror.getBoundingClientRect();
  mirror.style.left = `${r.left + bl - o.left}px`;
  mirror.style.top = `${r.top + bt - o.top}px`;
  mirror.style.width = `${w}px`;
  mirror.style.height = `${h}px`;
  mirror.scrollTop = ta.scrollTop;
  mirror.scrollLeft = ta.scrollLeft;
}

/** Keep `mirror` over `ta` as it resizes, scrolls, and as anything it sits in scrolls or the window resizes. Returns what stops that. */
export function followBox(place: () => void, ta: TextBox): () => void {
  const ro = typeof ResizeObserver === 'function' ? new ResizeObserver(place) : null;
  ro?.observe(ta);
  ta.addEventListener('scroll', place, { passive: true });
  // Anything it sits in that scrolls (a panel, the page) moves the textarea: measured again.
  window.addEventListener('scroll', place, { passive: true, capture: true });
  window.addEventListener('resize', place);
  return () => {
    ro?.disconnect();
    ta.removeEventListener('scroll', place);
    window.removeEventListener('scroll', place, true);
    window.removeEventListener('resize', place);
  };
}

/** One piece of a text drawn with its marks: a stretch of text (marked or not, the first of the fix's mark or not), or the place of the caret. */
export type Segment = { text: string; marked: boolean; first: boolean } | { caret: true };

/**
 * The text cut where a mark begins or ends and at the caret, each stretch with whether it stands in a mark. `fixAt` is where
 * the mark a chip points at begins (its first stretch is `first`).
 */
export function segments(text: string, marks: Spot[], fixAt: number | null, caret: number | null): Segment[] {
  const live = marks.filter((m) => m.start < m.end && m.end <= text.length).sort((a, b) => a.start - b.start);
  const cuts = new Set<number>([0, text.length]);
  for (const m of live) (cuts.add(m.start), cuts.add(m.end));
  if (caret !== null && caret <= text.length) cuts.add(caret);
  const at = [...cuts].sort((a, b) => a - b);
  const out: Segment[] = [];
  at.forEach((a, i) => {
    if (a === caret) out.push({ caret: true });
    const b = at[i + 1];
    if (b === undefined) return;
    const m = live.find((x) => x.start <= a && b <= x.end);
    out.push({ text: text.slice(a, b), marked: !!m, first: !!m && m.start === fixAt && a === m.start });
  });
  return out;
}

/** The letters of the word being typed right before the caret (the part of a suggested word that is typed already). */
export const typedLetters = (before: string): string => /[\p{L}\p{N}\p{M}'’]*$/u.exec(before)![0];

const NO_HOVER = '(hover:none)';
/** Whether the screen has no hover (a phone or a tablet): there is no Tab key to show, and the chip is the button. */
export const isTouch = (): boolean => typeof matchMedia === 'function' && matchMedia(NO_HOVER).matches;

// ---- chips

const GAP = 6;
const EDGE = 8;
/** Just under popovers and dialogs, or just over the one its box is in. */
const Z = 40;

/** What of an element can be seen: its box cut by every box around it that clips what scrolls out of it. */
export function visibleRect(el: Element): { top: number; bottom: number; left: number; right: number } {
  const r = el.getBoundingClientRect();
  const out = { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
  for (let p = el.parentElement; p; p = p.parentElement) {
    const cs = getComputedStyle(p);
    if (/(auto|scroll|hidden|clip)/.test(cs.overflowX + cs.overflowY)) {
      const b = p.getBoundingClientRect();
      out.top = Math.max(out.top, b.top);
      out.bottom = Math.min(out.bottom, b.bottom);
      out.left = Math.max(out.left, b.left);
      out.right = Math.min(out.right, b.right);
    }
    // What is fixed to the screen is clipped by nothing around it.
    if (cs.position === 'fixed') break;
  }
  return out;
}

/** The z-index of a chip over `el`: just over the layer its box is in, or the default. */
export function layerOf(el: Element | null): number {
  let top = 0;
  for (let p = el; p; p = p.parentElement) {
    const cs = getComputedStyle(p);
    if (cs.position !== 'static') top = Math.max(top, Number(cs.zIndex) || 0);
  }
  return top >= Z ? top + 1 : Z;
}

/** The inline style a chip's wrapper always has: fixed in the page, hidden until it is placed. */
export const LAYER_STYLE = { position: 'fixed', left: '0px', top: '0px', zIndex: String(Z), visibility: 'hidden' } as const;

/**
 * Place a chip's wrapper: just above its anchor (below when there is no room above), inside the screen, and hidden when the
 * anchor is scrolled out of the box it is in.
 */
export function placeChip(el: HTMLElement, a: DOMRect | null, w: Element | null) {
  const clip = w ? visibleRect(w) : null;
  // A place scrolled out of its box (or a box scrolled out of sight) shows no chip.
  if (!a || (clip && (a.bottom <= clip.top || a.top >= clip.bottom || a.right < clip.left || a.left > clip.right))) {
    el.style.visibility = 'hidden';
    return;
  }
  const vv = window.visualViewport;
  const vx = vv?.offsetLeft ?? 0;
  const vy = vv?.offsetTop ?? 0;
  const vw = vv?.width ?? window.innerWidth;
  const vh = vv?.height ?? window.innerHeight;
  const r = el.getBoundingClientRect();
  let top = a.top - r.height - GAP;
  if (top < vy + EDGE) top = a.bottom + GAP;
  top = Math.max(vy + EDGE, Math.min(top, vy + vh - r.height - EDGE));
  const left = Math.max(vx + EDGE, Math.min(a.left, vx + vw - r.width - EDGE));
  el.style.left = `${Math.round(left)}px`;
  el.style.top = `${Math.round(top)}px`;
  el.style.zIndex = String(layerOf(w));
  el.style.visibility = 'visible';
}

/** requestAnimationFrame where there is one. */
export const frame = (f: () => void): number => (typeof requestAnimationFrame === 'function' ? requestAnimationFrame(f) : (setTimeout(f, 16) as unknown as number));
export const unframe = (n: number): void => (typeof cancelAnimationFrame === 'function' ? cancelAnimationFrame(n) : clearTimeout(n));

/**
 * Keep a chip's wrapper placed as the page scrolls and resizes (and as the chip and its box change size). `place` is what
 * places it; the returned function schedules it for the next frame, `stop` ends it all.
 */
export function followChip(el: HTMLElement, w: () => Element | null, place: () => void): { soon: () => void; stop: () => void } {
  let id = 0;
  const soon = () => {
    if (!id) id = frame(() => ((id = 0), place()));
  };
  window.addEventListener('scroll', soon, { passive: true, capture: true });
  window.addEventListener('resize', soon);
  window.visualViewport?.addEventListener('resize', soon);
  window.visualViewport?.addEventListener('scroll', soon);
  // The chip itself (its words change), and the box it points into (it grows as the person types, and its lines move).
  const ro = typeof ResizeObserver === 'function' ? new ResizeObserver(soon) : null;
  ro?.observe(el);
  const box = w();
  if (box) ro?.observe(box);
  return {
    soon,
    stop() {
      unframe(id);
      id = 0;
      window.removeEventListener('scroll', soon, true);
      window.removeEventListener('resize', soon);
      window.visualViewport?.removeEventListener('scroll', soon);
      window.visualViewport?.removeEventListener('resize', soon);
      ro?.disconnect();
    },
  };
}

/** A new client id, one per page (a new request cancels the client's one before): `t-` and 16 hex digits. */
export function newClientId(): string {
  const b = new Uint8Array(8);
  const c = (globalThis as { crypto?: { getRandomValues?: (a: Uint8Array) => Uint8Array } }).crypto;
  if (c?.getRandomValues) c.getRandomValues(b);
  else for (let i = 0; i < b.length; i++) b[i] = Math.floor(Math.random() * 256);
  return `t-${Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('')}`;
}
