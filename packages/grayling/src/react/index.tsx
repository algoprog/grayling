// Word suggestions in a React text box: `createSuggest(options)` gives `useTextareaSuggest`, which draws the grey rest of the
// word after the caret (and the next word, dimmer) with a mirror of the textarea laid over it, and handles the keys that take
// it; and `makeSuggester`, for a box that is not a plain textarea (an editor: give it your own adapter). The pieces it draws
// are exported on their own as well: GreyMirror, FixChip, MidChip and Layer.
import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent as ReactKeyboard, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import type { SuggestCounts, SuggestPlan, SuggestRequest, SuggestResponse } from '../index.js';
import { BoxAdapter, bindBox, isOn, keepBoxClass } from '../web/box.js';
import { LAYER_STYLE, MIRROR_STYLE, followBox, followChip, isTouch, placeChip, placeMirror, segments, typedLetters, type TextBox } from '../web/dom.js';
import { chipsOf, diffLetters, moveSpot, type FixView, type Gate, type Grey, type Place, type Spot, type View } from '../web/logic.js';
import { Announcer, spokenOf } from '../web/announce.js';
import { Suggester, type Adapter } from '../web/suggester.js';
import { CLOSE_ICON, DEFAULT_CLASSES, DEFAULT_LABELS, type Attributes, type Classes, type Labels } from '../web/ui.js';

export { newClientId, typedLetters } from '../web/dom.js';
// For a box that is not a textarea (`makeSuggester`): `new Announcer(document, { labels })`, then `announcer.show(spokenOf(view, before))` whenever the view
// changes, `announcer.listen(box)` for composing, and `announcer.destroy()` when the box goes.
export { ANNOUNCE_MS, Announcer, spokenOf, type AnnouncerOptions, type Spoken } from '../web/announce.js';
export { BOX_CLASS, DEFAULT_CLASSES, DEFAULT_LABELS, type Attributes, type Classes, type Labels } from '../web/ui.js';
export { insertInto, replaceIn } from '../web/dom.js';

type Context = ReturnType<Adapter['context']>;

/** How the pieces look and read: every part is optional (the defaults are the package's own class names and English words). */
export interface Look {
  classes?: Partial<Classes>;
  labels?: Partial<Labels>;
  /** Draws the key beside a word on a chip (default: a <kbd> with the label; give your own key component here). */
  kbd?: (label: string) => ReactNode;
  /** Extra attributes for some elements (an app's own hooks). */
  attributes?: Attributes;
  /** Icons drawn with the app's own icon set instead of the package's (the × that keeps a word as typed). */
  icons?: { close?: ReactNode };
}

const look = (l: Look) => ({ c: { ...DEFAULT_CLASSES, ...l.classes }, t: { ...DEFAULT_LABELS, ...l.labels } });

const Key = ({ label, l }: { label: string; l: Look }) => <>{l.kbd ? l.kbd(label) : <kbd className={look(l).c.kbd}>{label}</kbd>}</>;

/** Whether the screen has no hover (a phone or a tablet): there is no Tab key to show, and the chip is the button. */
function useTouch(): boolean {
  const [touch, setTouch] = useState(isTouch);
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const q = matchMedia('(hover:none)');
    const on = () => setTouch(q.matches);
    on();
    q.addEventListener('change', on);
    return () => q.removeEventListener('change', on);
  }, []);
  return touch;
}

/**
 * A layer laid exactly over a textarea's inside (same font, wrapping, padding, width and scroll, kept in step as it grows and
 * scrolls) that lets the pointer through. Returns the layer's ref; the layer draws its own content.
 */
function useMirror(ta: TextBox | null) {
  const box = useRef<HTMLDivElement>(null);
  const place = () => {
    if (box.current && ta) placeMirror(box.current, ta);
  };
  // Measured after every draw (the textarea grows with its text), and again as it resizes or scrolls.
  useLayoutEffect(place);
  useEffect(() => (ta ? followBox(place, ta) : undefined), [ta]); // eslint-disable-line react-hooks/exhaustive-deps
  return box;
}

/**
 * The textarea's text, wrapped as the textarea wraps it: its text up to the caret unseen, then the grey words. Laid
 * over the textarea, it lets the pointer through and is hidden from screen readers and from translation.
 */
export function GreyMirror({ ta, before, grey, ...l }: { ta: TextBox | null; before: string; grey: Grey } & Look) {
  const box = useMirror(ta);
  const { c } = look(l);
  return (
    <div ref={box} aria-hidden="true" translate="no" className={c.mirror} style={MIRROR_STYLE}>
      <span style={{ visibility: 'hidden' }}>{before}</span>
      <span {...l.attributes?.grey}>
        <span className={c.grey}>{grey.word}</span>
        {grey.next && <span className={c.greyNext}>{grey.next}</span>}
      </span>
    </div>
  );
}

const MARKS_STYLE = { ...MIRROR_STYLE, color: 'transparent' } as const;

/**
 * Exactly the textarea's text, its letters unseen, with each word typed wrong marked (so that nothing shifts), and an empty
 * span at the caret where a chip points at. `markRef` is given the first mark's span of `fixAt` (a chip points at its first
 * line), `caretRef` the span at `caret` when there is one.
 */
export function MarksMirror({ ta, text, marks, fixAt, caret, markRef, caretRef, ...l }: { ta: TextBox | null; text: string; marks: Spot[]; fixAt: number | null; caret: number | null; markRef: RefObject<HTMLElement | null>; caretRef: RefObject<HTMLElement | null> } & Look) {
  const box = useMirror(ta);
  const { c } = look(l);
  return (
    <div ref={box} aria-hidden="true" translate="no" className={c.marks} style={MARKS_STYLE} {...l.attributes?.marks}>
      {segments(text, marks, fixAt, caret).map((s, i) =>
        'caret' in s ? (
          <span key={`c${i}`} ref={caretRef} />
        ) : s.marked ? (
          <span key={i} ref={s.first ? markRef : undefined} className={c.mark}>
            {s.text}
          </span>
        ) : (
          <Fragment key={i}>{s.text}</Fragment>
        ),
      )}
      {/* A textarea has an empty last line after a line break, which a block of text has only when something stands on it. */}
      {text.endsWith('\n') && '​'}
    </div>
  );
}

interface LayerProps extends Look {
  /** Where it points at, on the screen now (null: nowhere, so nothing shows). */
  anchor: () => DOMRect | null;
  /** The box the place is in: the chip is hidden while the place is scrolled out of it. */
  within: () => Element | null;
  children: ReactNode;
}

const keepFocus = (e: { preventDefault(): void }) => e.preventDefault();

/** The fixed layer, in the page's body: placed above its anchor, or below it, and inside the screen. It never takes the focus. */
export function Layer({ anchor, within, children, ...l }: LayerProps) {
  const ref = useRef<HTMLDivElement>(null);
  const fns = useRef({ anchor, within });
  fns.current = { anchor, within };
  const place = useCallback(() => {
    if (ref.current) placeChip(ref.current, fns.current.anchor(), fns.current.within());
  }, []);
  // Measured after every draw (the words change), and again as the page scrolls or resizes.
  useLayoutEffect(place);
  useEffect(() => (ref.current ? followChip(ref.current, () => fns.current.within(), place).stop : undefined), [place]);
  const { c } = look(l);
  return createPortal(
    // Never takes the focus: a press on it must leave the caret where it is in the box.
    <div ref={ref} data-grayling-chip="" aria-hidden="true" {...l.attributes?.chip} className={c.layer} style={LAYER_STYLE} onPointerDown={keepFocus} onMouseDown={keepFocus}>
      <div className={c.chip}>{children}</div>
    </div>,
    document.body,
  );
}

/** The right word for one typed wrong: its changed letters strong, then Tab (dim when the grey word's Tab is the box's), then × to keep the word as typed. */
export function FixChip({ fix, anchor, within, onAccept, onKeep, ...l }: { fix: FixView; anchor: () => DOMRect | null; within: () => Element | null; onAccept: () => void; onKeep: () => void } & Look) {
  const touch = useTouch();
  const d = diffLetters(fix.typed, fix.word);
  const { c, t } = look(l);
  return (
    <Layer anchor={anchor} within={within} {...l}>
      <div className={c.chipBox}>
        <span aria-hidden="true" className={c.chipBar} />
        <button type="button" tabIndex={-1} aria-label={t.replace(fix.word)} className={c.chipPart} onClick={onAccept}>
          <span translate="no">
            {d.pre}
            <span className={c.chipStrong}>{d.mid}</span>
            {d.post}
          </span>
          {!touch && (fix.tab ? <Key label={t.tab()} l={l} /> : <span className={c.chipDim}><Key label={t.tab()} l={l} /></span>)}
        </button>
        {l.icons?.close ? (
          <button type="button" tabIndex={-1} aria-label={t.keep()} className={c.chipClose} onClick={onKeep}>
            {l.icons.close}
          </button>
        ) : (
          <button type="button" tabIndex={-1} aria-label={t.keep()} className={c.chipClose} onClick={onKeep} dangerouslySetInnerHTML={{ __html: CLOSE_ICON }} />
        )}
      </div>
    </Layer>
  );
}

/** A word suggested inside a text: the letters already typed in the text colour, the rest in grey, and Tab; a tap takes it. */
export function MidChip({ typed, word, anchor, within, onTake, ...l }: { typed: string; word: string; anchor: () => DOMRect | null; within: () => Element | null; onTake: () => void } & Look) {
  const touch = useTouch();
  const { c, t } = look(l);
  return (
    <Layer anchor={anchor} within={within} {...l}>
      <div className={c.chipBox}>
        <button type="button" tabIndex={-1} aria-label={t.complete(typed + word)} className={c.chipPart} onClick={onTake}>
          <span translate="no">
            <span className={c.chipTyped}>{typed}</span>
            <span className={c.chipRest}>{word}</span>
          </span>
          {!touch && <Key label={t.tab()} l={l} />}
        </button>
      </div>
    </Layer>
  );
}

/** What `createSuggest` needs from the app. */
export interface CreateSuggestOptions extends Look {
  /** Asks the engine (a POST to your server, a message to it…): the answer, or null when there is nothing to show. */
  send: (req: SuggestRequest, signal: AbortSignal) => Promise<SuggestResponse | null>;
  /** The switches, read each time they matter (see `Gate`). */
  gate: () => Gate;
  /** Called when the switches change (a settings store's subscribe): the boxes look again. Return what stops it. */
  subscribe?: (cb: () => void) => () => void;
  /** Called when a box gets the focus (to start the engine, say). */
  warm?: () => void;
  /** Told what suggestions did, as counts only (see `UsageBatch`). */
  count?: (c: Partial<SuggestCounts>) => void;
  /** Told whether a guess, shown or not, was right: how sure it was and which plan made it, never the word. */
  judge?: (plan: SuggestPlan, conf: number, right: boolean) => void;
  /** Told which word the person kept as typed (Esc on its fix). */
  keep?: (word: string) => void;
  /** This page's client id: a new request cancels the client's one before (see `newClientId`). */
  client: string;
  /**
   * Tell a screen reader about a suggestion that has stood for 1.2 s, in a polite live region that cannot be seen (default true; the words are
   * `labels.suggestion` and `labels.correction`). `useTextareaSuggest` does it for its box; a `makeSuggester` box can use `Announcer`.
   */
  announce?: boolean;
  /** How long the caret rests before its word is checked (ms). */
  rest?: number;
}

export interface TextareaSuggest {
  /** Offer a key press first: Tab, → at the end, Esc; true when it was taken (the box's own handling is then skipped). */
  onKeyDown: (e: ReactKeyboard<HTMLTextAreaElement>) => boolean;
  /** Draw it after the textarea, in the box it is in (the textarea's parent must be positioned: relative, say). */
  overlay: ReactNode;
  /** A word is suggested now (for a hint). */
  shown: boolean;
}

export interface TextareaSuggestOptions {
  place: Place;
  /** The textarea's text (the hook asks again when it changes). */
  value: string;
  /** What goes with the text (read when a request goes out, so it may be a function of the latest state). */
  context?: () => Context;
  /** Suggestions are off in this box. */
  off?: boolean;
}

export function createSuggest(o: CreateSuggestOptions) {
  const lk: Look = { classes: o.classes, labels: o.labels, kbd: o.kbd, attributes: o.attributes, icons: o.icons };
  const outside = { send: o.send, gate: o.gate, client: o.client, count: o.count, judge: o.judge, keep: o.keep, rest: o.rest };
  /** A suggester for the box `adapter` reaches; `on` is told what to show (the grey word, the marks, the chip) whenever any of it changes. */
  const makeSuggester = (adapter: Adapter, on: (v: View) => void) => new Suggester(adapter, on, outside);

  /**
   * Word suggestions for the textarea in `ref`. `value` is its text (the hook asks again when it changes); `context`
   * gives what goes with it (read when a request goes out, so it may be a function of the latest state).
   */
  function useTextareaSuggest(ref: RefObject<HTMLTextAreaElement | null>, opt: TextareaSuggestOptions): TextareaSuggest {
    const [view, setView] = useState<{ v: View; before: string } | null>(null);
    const markRef = useRef<HTMLElement | null>(null);
    const caretRef = useRef<HTMLElement | null>(null);
    const opts = useRef(opt);
    opts.current = opt;
    const made = useRef<{ ad: BoxAdapter; ctl: Suggester } | null>(null);
    if (!made.current) {
      const ad = new BoxAdapter(() => ref.current, () => opts.current);
      const ctl = makeSuggester(ad, (v) => setView(v.grey || v.marks.length || v.fix ? { v, before: ref.current ? ref.current.value.slice(0, ref.current.selectionStart) : '' } : null));
      made.current = { ad, ctl };
    }
    const { ad, ctl } = made.current;

    // What a screen reader is told (a polite live region, one for the page).
    const ann = useRef<Announcer | null>(null);
    useEffect(() => {
      if (o.announce === false) return;
      const a = new Announcer(document, { labels: o.labels });
      ann.current = a;
      return () => {
        a.destroy();
        ann.current = null;
      };
    }, []);
    useEffect(() => {
      ann.current?.show(view && spokenOf(view.v, view.before));
    }, [view]);

    // The class the box carries while suggestions are on in it. A render that sets the box's className drops it: put back after
    // every render, and by the observer in between.
    const cls = useRef<{ el: Element; k: ReturnType<typeof keepBoxClass> } | null>(null);
    useEffect(() => {
      const el = ref.current;
      if (cls.current && cls.current.el !== el) (cls.current.k.stop(), (cls.current = null));
      if (!cls.current && el) cls.current = { el, k: keepBoxClass(el, () => isOn(o.gate, opts.current)) };
      else cls.current?.k.refresh();
    });
    useEffect(
      () => () => {
        cls.current?.k.stop();
        cls.current = null;
      },
      [],
    );

    // The textarea's own events, on whichever element the ref holds now (a box may appear after the component did).
    const bound = useRef<HTMLTextAreaElement | null>(null);
    const unbind = useRef<(() => void) | null>(null);
    useEffect(() => {
      const el = ref.current;
      if (el === bound.current) return;
      unbind.current?.();
      bound.current = el;
      if (!el) return;
      const stop = bindBox(el, ctl, ad, o.warm);
      const unlisten = ann.current?.listen(el);
      unbind.current = () => (stop(), unlisten?.());
    });
    useEffect(
      () => () => {
        unbind.current?.();
        bound.current = null;
        ctl.reset();
      },
      [],
    );

    // Text set from outside (a draft coming back, a send emptying the box), and the switches turned on or off.
    useEffect(() => {
      ctl.sync();
    }, [opt.value, opt.off, opt.place]);
    useEffect(
      () =>
        o.subscribe?.(() => {
          cls.current?.k.refresh();
          ctl.sync();
        }),
      [],
    );

    // What is drawn: the grey word at the end of a text, the marks on words typed wrong, and the chips over the text.
    const el = ref.current;
    let overlay: ReactNode = null;
    if (view) {
      const { v, before } = view;
      const { fix, mid } = chipsOf(v);
      const text = el?.value ?? opt.value;
      // A letter typed since the box was last read moves the words after it: drawn with them, not a letter off until it is read again.
      const marks = v.marks.flatMap((m) => moveSpot(m, ctl.text, text) ?? []);
      const rectOf = (n: HTMLElement | null) => (n?.isConnected ? (n.getClientRects()[0] ?? n.getBoundingClientRect()) : null);
      overlay = (
        <>
          {v.grey && !v.mid && <GreyMirror ta={el} before={before} grey={v.grey} {...lk} />}
          {(marks.length > 0 || mid) && <MarksMirror ta={el} text={text} marks={marks} fixAt={fix ? (moveSpot(fix, ctl.text, text)?.start ?? null) : null} caret={mid ? before.length : null} markRef={markRef} caretRef={caretRef} {...lk} />}
          {fix && <FixChip fix={fix} anchor={() => rectOf(markRef.current)} within={() => ref.current} onAccept={() => ctl.accept()} onKeep={() => ctl.keep()} {...lk} />}
          {mid && <MidChip typed={typedLetters(before)} word={mid.word} anchor={() => rectOf(caretRef.current)} within={() => ref.current} onTake={() => ctl.tab()} {...lk} />}
        </>
      );
    }

    return {
      onKeyDown: (e) => ctl.key({ key: e.key, shiftKey: e.shiftKey, ctrlKey: e.ctrlKey, metaKey: e.metaKey, altKey: e.altKey, isComposing: e.nativeEvent.isComposing, preventDefault: () => e.preventDefault(), stopPropagation: () => e.stopPropagation() }),
      overlay,
      shown: !!view?.v.grey,
    };
  }

  /** The chips with this app's look already on them (for a box that is not a textarea: an editor draws them itself). */
  const bound = {
    FixChip: (p: Parameters<typeof FixChip>[0]) => <FixChip {...lk} {...p} />,
    MidChip: (p: Parameters<typeof MidChip>[0]) => <MidChip {...lk} {...p} />,
  };

  return { useTextareaSuggest, makeSuggester, ...bound };
}
