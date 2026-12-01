// Word suggestions for a plain <textarea> or <input type="text">, with no framework: `attach(el, options)`.
import type { SuggestCounts, SuggestPlan, SuggestRequest, SuggestResponse } from '../index.js';
import { Announcer, spokenOf } from './announce.js';
import { BoxAdapter, bindBox, isOn, keepBoxClass } from './box.js';
import { newClientId, type TextBox } from './dom.js';
import type { Gate, Place, View } from './logic.js';
import { Overlay, type OverlayOptions, type Shown } from './overlay.js';
import { Suggester, type Adapter } from './suggester.js';
import type { Attributes, Classes, Labels } from './ui.js';

type Context = ReturnType<Adapter['context']>;

/** How a box gets an answer: given the request and a signal that says when it is no longer wanted. null: nothing to show. */
export type Send = (req: SuggestRequest, signal: AbortSignal) => Promise<SuggestResponse | null>;

export interface AttachOptions {
  /** A POST endpoint that takes a SuggestRequest as JSON and answers a SuggestResponse as JSON, or 204 for nothing. */
  url?: string;
  /** Extra headers for the POST to `url` (an authorization header, say). */
  headers?: Record<string, string>;
  /** Cookies and the like for the POST to `url` (fetch's `credentials`). */
  credentials?: RequestCredentials;
  /** Your own way to get an answer (used instead of `url`). */
  send?: Send;
  /** Where the box is (`other`: any text box; `chat`: a message to an agent; `docs`; `notes`). Decides what is sent and which `gate` switches count. */
  place?: Place;
  /** What goes with the text: the reply being answered (chat), the document before the paragraph (docs), the session. Read when a request goes out. */
  context?: () => Context;
  /** The switches, when you have them (see `Gate`). Else the simple ones below are used. */
  gate?: () => Gate;
  /** Simple switches: on at all (default true), a word inside a text (default true), words typed wrong (default true). */
  enabled?: boolean | (() => boolean);
  midText?: boolean;
  fixTypos?: boolean;
  /** A space after a word that Tab or → takes, as a phone's keyboard puts one, taken back when punctuation is typed next (default true). */
  spaceAfter?: boolean | (() => boolean);
  /** Called when the switches change from outside (return what stops it): the box looks again. */
  subscribe?: (cb: () => void) => () => void;
  /** Called when the box gets the focus (to start the engine, say). */
  warm?: () => void;
  /** This client's id: a new request cancels the client's one before (default: one for this page). */
  client?: string;
  labels?: Partial<Labels>;
  classes?: Partial<Classes>;
  attributes?: Attributes;
  /** The key drawn beside a word on a chip (default: a <kbd> with the label). */
  kbd?: OverlayOptions['kbd'];
  /**
   * Tell a screen reader about a suggestion that has stood for 1.2 s, in a polite live region that cannot be seen (default true; the words are
   * `labels.suggestion` and `labels.correction`). A web page cannot tell whether a screen reader runs, so this is for everyone.
   */
  announce?: boolean;
  /** Told what suggestions did, as counts only (see `UsageBatch`). */
  onCount?: (c: Partial<SuggestCounts>) => void;
  /** Told whether a guess, shown or not, was right: how sure it was and which plan made it, never the word. */
  onJudge?: (plan: SuggestPlan, conf: number, right: boolean) => void;
  /** Told which word the person kept as typed (Esc on its fix). */
  onKeep?: (word: string) => void;
  /** How long the caret rests before its word is checked (ms). */
  rest?: number;
}

export interface Attached {
  /** Take everything away again: the listeners, the mirror, the chips, the class. */
  detach(): void;
  /** Look at the box and the switches again (after changing what `gate` or `enabled` says). */
  refresh(): void;
}

/** A POST to `url`: the request as JSON, the answer as JSON, or null for a 204. */
export function postTo(url: string, o: { headers?: Record<string, string>; credentials?: RequestCredentials } = {}): Send {
  return async (req, signal) => {
    const res = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json', ...o.headers }, body: JSON.stringify(req), signal, ...(o.credentials ? { credentials: o.credentials } : {}) });
    if (res.status === 204) return null;
    if (!res.ok) throw new Error(`suggest: ${res.status}`);
    return (await res.json()) as SuggestResponse | null;
  };
}

/** The switches when none were given: everything on, in every place. */
export function simpleGate(o: { enabled?: boolean | (() => boolean); midText?: boolean; fixTypos?: boolean; spaceAfter?: boolean | (() => boolean) } = {}): () => Gate {
  return () => ({
    enabled: typeof o.enabled === 'function' ? o.enabled() : (o.enabled ?? true),
    state: 'ready',
    where: { chat: true, docs: true, notes: true, other: true },
    browser: true,
    midText: o.midText ?? true,
    fixTypos: o.fixTypos ?? true,
    spaceAfter: typeof o.spaceAfter === 'function' ? o.spaceAfter() : (o.spaceAfter ?? true),
  });
}

/**
 * Give a <textarea> or <input type="text"> word suggestions: the rest of the word being typed in grey after the caret (Tab
 * takes it, → takes it and the next word, Esc hides it), a chip over the caret for a word suggested inside a text, and a mark
 * with a chip for a word typed wrong.
 */
export function attach(el: TextBox, options: AttachOptions = {}): Attached {
  const send = options.send ?? (options.url ? postTo(options.url, options) : null);
  if (!send) throw new Error('grayling attach: give `url` or `send`');
  const gate = options.gate ?? simpleGate(options);
  const state = { place: options.place ?? 'other', context: options.context } as const;
  const ad = new BoxAdapter(() => el, () => state);
  let shown: Shown | null = null;
  const announcer = options.announce === false ? null : new Announcer(el.ownerDocument, { labels: options.labels });
  const overlay = new Overlay(el, {
    classes: options.classes,
    labels: options.labels,
    attributes: options.attributes,
    kbd: options.kbd,
    onAccept: () => ctl.accept(),
    onKeep: () => ctl.keep(),
    onTake: () => ctl.tab(),
  });
  const redraw = () => overlay.update(shown, ctl.text);
  const ctl = new Suggester(
    ad,
    (v: View) => {
      shown = v.grey || v.marks.length || v.fix ? { v, before: el.value.slice(0, el.selectionStart ?? 0) } : null;
      redraw();
      announcer?.show(shown && spokenOf(shown.v, shown.before));
    },
    { send, gate, client: options.client ?? newClientId(), count: options.onCount, judge: options.onJudge, keep: options.onKeep, rest: options.rest },
  );
  const cls = keepBoxClass(el, () => isOn(gate, state));
  const refresh = () => (cls.refresh(), ctl.sync());
  const unbind = bindBox(el, ctl, ad, options.warm);
  // A letter typed moves the marks after it: drawn with the text as it is now, before the suggester has looked again.
  const typed = () => (cls.refresh(), shown && redraw());
  el.addEventListener('input', typed);
  el.addEventListener('focus', cls.refresh);
  const key = (e: KeyboardEvent) =>
    void ctl.key({ key: e.key, shiftKey: e.shiftKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, altKey: e.altKey, isComposing: e.isComposing, preventDefault: () => e.preventDefault(), stopPropagation: () => e.stopPropagation() });
  // In the capture phase, so that the box's own Tab handling (a form's, an editor's) never gets the key a suggestion takes.
  (el as HTMLElement).addEventListener('keydown', key, true);
  const unsub = options.subscribe?.(refresh);
  const unlisten = announcer?.listen(el);
  ctl.sync();
  let gone = false;
  return {
    refresh,
    detach() {
      if (gone) return;
      gone = true;
      unsub?.();
      unlisten?.();
      el.removeEventListener('input', typed);
      el.removeEventListener('focus', cls.refresh);
      (el as HTMLElement).removeEventListener('keydown', key, true);
      unbind();
      ctl.reset();
      overlay.destroy();
      announcer?.destroy();
      cls.stop();
    },
  };
}
