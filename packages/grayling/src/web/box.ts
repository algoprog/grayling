// One <textarea> or <input type="text"> as the suggester sees it: reading it, putting words in it, the events that make the
// suggester look again, and the class it carries while suggestions are on in it. Shared by `attach` and the React hook.
import { insertInto, isFocused, replaceIn, type TextBox } from './dom.js';
import { allowed, type Gate, type Place } from './logic.js';
import type { Adapter, Suggester } from './suggester.js';
import { BOX_CLASS } from './ui.js';

type Context = ReturnType<Adapter['context']>;

/** What a box's adapter needs to know from outside, each read when it is needed. */
export interface BoxState {
  place: Place;
  context?: () => Context;
  /** Suggestions are off in this box (a read-only box, a password box). */
  off?: boolean;
}

/** The adapter of one box: the suggester reads the box and writes into it through this. */
export class BoxAdapter implements Adapter {
  /** An input method (Japanese, Chinese, an accent key…) is composing. */
  composing = false;
  constructor(
    private box: () => TextBox | null,
    private state: () => BoxState,
  ) {}
  get place(): Place {
    return this.state().place;
  }
  read() {
    const el = this.box();
    if (!el || this.state().off || !isFocused(el)) return null;
    const a = el.selectionStart ?? 0;
    const z = el.selectionEnd ?? a;
    return { before: el.value.slice(0, a), after: el.value.slice(z), selected: a !== z, ...(a !== z ? { picked: el.value.slice(a, z) } : {}), composing: this.composing };
  }
  insert(text: string) {
    const el = this.box();
    if (el) insertInto(el, text);
  }
  replace(start: number, end: number, word: string) {
    const el = this.box();
    return !!el && replaceIn(el, start, end, word);
  }
  context() {
    return this.state().context?.() ?? {};
  }
}

/**
 * The box's own events, so that the suggester looks again after each: typing, a composition, the focus, a click, a key up, a
 * caret move. Returns what takes them off. `warm` is called when the box gets the focus.
 */
export function bindBox(el: TextBox, ctl: Pick<Suggester, 'sync' | 'reset'>, ad: { composing: boolean }, warm?: () => void): () => void {
  // Never while the box's own event is still being handled: these listeners run before a framework's onChange, and a grey
  // word hidden or changed right there re-rendered the box with the text it had before the key, so a controlled
  // textarea put that text back. The key was lost: with a suggestion showing, Backspace and any letter but the
  // grey one did nothing. The check waits for the event to be over (a task later), once per burst of events.
  let pending: ReturnType<typeof setTimeout> | undefined;
  const sync = () => {
    if (pending === undefined) pending = setTimeout(() => ((pending = undefined), ctl.sync()), 0);
  };
  const start = () => ((ad.composing = true), sync());
  const end = () => ((ad.composing = false), sync());
  const focus = () => (warm?.(), sync());
  const blur = () => {
    clearTimeout(pending);
    pending = undefined;
    ad.composing = false;
    ctl.reset();
  };
  const doc = el.ownerDocument;
  const sel = () => isFocused(el) && sync();
  const on: [EventTarget, string, EventListener][] = [
    [el, 'input', sync],
    [el, 'compositionstart', start],
    [el, 'compositionend', end],
    [el, 'focus', focus],
    [el, 'blur', blur],
    [el, 'click', sync],
    [el, 'keyup', sync],
    [doc, 'selectionchange', sel],
  ];
  for (const [t, n, f] of on) t.addEventListener(n, f);
  if (isFocused(el)) focus();
  return () => {
    clearTimeout(pending);
    pending = undefined;
    on.forEach(([t, n, f]) => t.removeEventListener(n, f));
  };
}

/** Whether suggestions are on in a box in `place` now: the switches allow the place, and the box is not off. */
export const isOn = (gate: () => Gate, s: BoxState): boolean => !s.off && allowed(gate(), s.place);

const AUTOCOMPLETE = 'aria-autocomplete';

/** What `aria-autocomplete` says while suggestions are on, given what the page set (`null`: nothing): a box that completes inline says so. */
const saying = (page: string | null): string => (page === 'inline' || page === 'both' ? page : page === 'list' ? 'both' : 'inline');

/** How many boxes were given an `id` of ours. */
let named = 0;

/**
 * Keep the class `grayling-box` and `aria-autocomplete` on a box exactly while `on()` says so, even when something else (a framework's
 * render) rewrites the box's attributes. Both say, to the desktop app and to assistive technology, that the box completes by itself,
 * so that suggestions never show twice in it: `aria-autocomplete` is `inline` when the page gave none or `none`, `both` when it gave
 * `list` (and what it gave when that already says inline). Firefox shows neither of them to accessibility clients on macOS, but a box's
 * `id`: one without an `id` gets `grayling-box-…`. What the page set is put back when `on()` says no, and by `stop`; a page
 * that changes it meanwhile is followed. Returns `refresh` (check now) and what stops it.
 */
export function keepBoxClass(el: Element, on: () => boolean): { refresh: () => void; stop: () => void } {
  // What the page set, and what we put there (`null`: nothing of ours is on the box).
  let page = el.getAttribute(AUTOCOMPLETE);
  let ours: string | null = null;
  const put = (v: string | null) => {
    if (v === null) el.removeAttribute(AUTOCOMPLETE);
    else if (el.getAttribute(AUTOCOMPLETE) !== v) el.setAttribute(AUTOCOMPLETE, v);
  };
  let id: string | null = null;
  const name = (want: boolean) => {
    if (id !== null && el.id !== id) id = null; // the page gave it an id of its own
    if (want && !el.id) el.id = id = `${BOX_CLASS}-${++named}`;
    else if (!want && id !== null) {
      el.removeAttribute('id');
      id = null;
    }
  };
  const refresh = () => {
    const want = on();
    if (el.classList.contains(BOX_CLASS) !== want) el.classList.toggle(BOX_CLASS, want);
    name(want);
    // A value that is not the one we put is the page's, also when it changed it meanwhile.
    const cur = el.getAttribute(AUTOCOMPLETE);
    if (ours === null || cur !== ours) page = cur;
    const target = want ? saying(page) : page;
    ours = target === page ? null : target;
    put(target);
  };
  refresh();
  // A render that sets the box's className drops the class, one that sets the attribute drops ours: put back (a change that is already
  // right does nothing, so no loop).
  const mo = typeof MutationObserver === 'function' ? new MutationObserver(refresh) : null;
  mo?.observe(el, { attributes: true, attributeFilter: ['class', 'id', AUTOCOMPLETE] });
  return {
    refresh,
    stop() {
      mo?.disconnect();
      el.classList.remove(BOX_CLASS);
      name(false);
      if (ours !== null && el.getAttribute(AUTOCOMPLETE) === ours) put(page);
      ours = null;
    },
  };
}
