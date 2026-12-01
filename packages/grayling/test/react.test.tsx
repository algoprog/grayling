// createSuggest's hook, with react-dom in jsdom (which has no layout: every box is 0 × 0).
import assert from 'node:assert/strict';
import { afterEach, beforeEach, describe, it } from 'node:test';
import type { ReactNode } from 'react';
import type { Root } from 'react-dom/client';
import type { SuggestRequest, SuggestResponse } from '../src/index.js';
import type { CreateSuggestOptions } from '../src/react/index.js';
import { allowed, type Gate, type Place } from '../src/web/logic.js';
import { DEBOUNCE_MS } from '../src/web/suggester.js';
import { openPage, press, sleep, typeInto, type Page } from './dom.js';

// react-dom decides what a browser has when it is loaded: the page must exist before it is imported.
const page: Page = openPage();
const { act, StrictMode, useRef, useState } = await import('react');
const { createRoot } = await import('react-dom/client');
const { FixChip, GreyMirror, MidChip, createSuggest } = await import('../src/react/index.js');

const ans = (p: Partial<SuggestResponse>): SuggestResponse => ({ word: '', next: '', conf: 0.9, confNext: 0.9, show: true, showNext: true, plan: 'mix', ...p });
const send = (log: SuggestRequest[] = []) => async (req: SuggestRequest): Promise<SuggestResponse | null> => {
  log.push(req);
  if (/wor$/.test(req.text)) return ans({ word: 'ld', next: ' is' });
  // After Tab the box asks again, 30 ms later (DEBOUNCE_MS), about 'Hello world': an engine that has an answer says the next word. A stub that
  // had none (null) would clear the grey ' is' as soon as that request came back, so a test that looked at the box a little late (a slow
  // machine's `sleep(10)` taking over 30 ms) saw nothing there: the test, not the hook, raced.
  if (/Hello world$/.test(req.text)) return ans({ word: ' is', next: '', showNext: false });
  if (/\bteh $/.test(req.text)) return ans({ show: false, conf: 0, fix: { back: 4, typed: 'teh', word: 'the', conf: 0.9 } });
  if (/Hellox$/.test(req.text)) return ans({ word: 'es', showNext: false });
  return null;
};
const gateOn: Gate = { enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: true, spaceAfter: false };
const settle = (ms = DEBOUNCE_MS + 40) => act(async () => void (await sleep(ms)));

let host: HTMLElement;
let root: Root;
beforeEach(() => {
  page.touch = false;
  page.document.body.innerHTML = '<div id="root" style="position:relative"></div>';
  host = page.document.getElementById('root')!;
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
});

type Ac = 'none' | 'inline' | 'list' | 'both' | undefined;

function setup(o: Partial<CreateSuggestOptions> & { place?: Place; text?: string; off?: boolean; ac?: Ac } = {}) {
  const log: SuggestRequest[] = [];
  const gate = { current: gateOn };
  const listeners = new Set<() => void>();
  const s = createSuggest({ send: send(log), gate: () => gate.current, subscribe: (cb) => (listeners.add(cb), () => void listeners.delete(cb)), client: 'c1', ...o });
  const view: { cn: string; setCn?: (c: string) => void; setOff?: (b: boolean) => void; setAc?: (a: Ac) => void; ta?: HTMLTextAreaElement | null; hint?: boolean } = { cn: 'mine' };
  function Box({ wrap }: { wrap?: (n: ReactNode) => ReactNode }) {
    const ref = useRef<HTMLTextAreaElement>(null);
    const [value, setValue] = useState(o.text ?? 'Hello ');
    const [cn, setCn] = useState('mine');
    const [off, setOff] = useState(!!o.off);
    const [ac, setAc] = useState<Ac>(o.ac);
    view.setCn = setCn;
    view.setOff = setOff;
    view.setAc = setAc;
    const sg = s.useTextareaSuggest(ref, { place: o.place ?? 'chat', value, off, context: () => ({ reply: 'the reply' }) });
    view.hint = sg.shown;
    return (
      <div style={{ position: 'relative' }}>
        <textarea ref={(n) => {
            ref.current = n;
            view.ta = n;
          }} className={cn} aria-autocomplete={ac} value={value} onChange={(e) => setValue(e.target.value)} onKeyDown={(e) => void sg.onKeyDown(e)} />
        {sg.overlay}
      </div>
    );
  }
  const mount = async (strict = false) => {
    await act(async () => root.render(strict ? <StrictMode><Box /></StrictMode> : <Box />));
    view.ta!.focus();
    view.ta!.setSelectionRange(view.ta!.value.length, view.ta!.value.length);
    await act(async () => void view.ta!.dispatchEvent(new Event('focus')));
  };
  const type = (t: string) => act(async () => typeInto(view.ta!, t));
  const key = async (k: string) => {
    let taken = false;
    await act(async () => void (taken = press(view.ta!, k)));
    return taken;
  };
  const grey = () => [host.querySelector('.grayling-grey')?.textContent ?? null, host.querySelector('.grayling-grey-next')?.textContent ?? null];
  const chips = () => [...page.document.body.querySelectorAll('[data-grayling-chip]')] as HTMLElement[];
  return { s, log, gate, view, mount, type, key, grey, chips, notify: () => listeners.forEach((l) => l()), listeners };
}

describe('createSuggest: useTextareaSuggest', () => {
  it('draws the rest of the word and the next word in grey, in the box the textarea is in', async () => {
    const t = setup();
    await t.mount();
    await t.type('wor');
    await settle();
    assert.deepEqual(t.grey(), ['ld', ' is']);
    assert.equal(t.view.hint, true);
    const m = host.querySelector('.grayling-mirror') as HTMLElement;
    assert.equal(m.parentElement, host.firstElementChild, 'in the textarea parent');
    assert.equal(m.getAttribute('aria-hidden'), 'true');
    assert.equal(m.getAttribute('translate'), 'no');
    assert.equal(m.style.pointerEvents, 'none');
    assert.equal(t.log[0].surface, 'chat');
    assert.equal(t.log[0].reply, 'the reply');
    assert.equal(t.log[0].client, 'c1');
  });

  it('Tab takes the word (React sees the new text), then the next word; Esc hides', async () => {
    const t = setup();
    await t.mount();
    await t.type('wor');
    await settle();
    assert.equal(await t.key('Tab'), true);
    assert.equal(t.view.ta!.value, 'Hello world');
    await settle(10);
    assert.deepEqual(t.grey(), [' is', null]);
    assert.equal(await t.key('Escape'), true);
    assert.deepEqual(t.grey(), [null, null]);
    assert.equal(host.querySelector('.grayling-mirror'), null);
    assert.equal(t.view.hint, false);
    assert.equal(await t.key('Tab'), false);
  });

  it('typing a letter that is not the grey one works as it does without suggestions (a controlled box keeps the key)', async () => {
    const t = setup();
    await t.mount();
    await t.type('wor');
    await settle();
    await t.type('x');
    await settle();
    assert.equal(t.view.ta!.value, 'Hello worx');
    assert.deepEqual(t.grey(), [null, null]);
  });

  it('puts the class grayling-box on the textarea, and keeps it when a render sets another className', async () => {
    const t = setup();
    await t.mount();
    const ta = t.view.ta!;
    assert.deepEqual([...ta.classList].sort(), ['grayling-box', 'mine']);
    await act(async () => t.view.setCn!('other more'));
    assert.deepEqual([...ta.classList].sort(), ['grayling-box', 'more', 'other']);
    await act(async () => t.view.setCn!(''));
    await sleep(5);
    assert.ok(ta.classList.contains('grayling-box'));
  });

  it('loses the class when suggestions are off (the gate, the place, the off flag) and gets it back', async () => {
    const t = setup();
    await t.mount();
    const ta = t.view.ta!;
    t.gate.current = { ...gateOn, where: { ...gateOn.where, chat: false } };
    assert.equal(allowed(t.gate.current, 'chat'), false);
    await act(async () => t.notify());
    assert.ok(!ta.classList.contains('grayling-box'), 'the switch changed: subscribe told the hook');
    t.gate.current = gateOn;
    await act(async () => t.notify());
    assert.ok(ta.classList.contains('grayling-box'));
    await act(async () => t.view.setOff!(true));
    assert.ok(!ta.classList.contains('grayling-box'), 'off');
    await act(async () => t.view.setOff!(false));
    assert.ok(ta.classList.contains('grayling-box'));
  });

  it('aria-autocomplete says inline while suggestions are on, and the page value is back when they are off', async () => {
    const t = setup();
    await t.mount();
    const ta = t.view.ta!;
    assert.equal(ta.getAttribute('aria-autocomplete'), 'inline');
    await act(async () => t.view.setOff!(true));
    assert.equal(ta.hasAttribute('aria-autocomplete'), false);
    await act(async () => t.view.setOff!(false));
    assert.equal(ta.getAttribute('aria-autocomplete'), 'inline');
  });

  it('aria-autocomplete with the page own value: none becomes inline, list becomes both; a render that sets it again is followed', async () => {
    const t = setup({ ac: 'list' });
    await t.mount();
    const ta = t.view.ta!;
    assert.equal(ta.getAttribute('aria-autocomplete'), 'both');
    await act(async () => t.view.setAc!('none'));
    await sleep(5);
    assert.equal(ta.getAttribute('aria-autocomplete'), 'inline', 'React re-rendered its own value');
    await act(async () => t.view.setAc!('list'));
    await sleep(5);
    assert.equal(ta.getAttribute('aria-autocomplete'), 'both');
    await act(async () => t.view.setAc!(undefined));
    await sleep(5);
    assert.equal(ta.getAttribute('aria-autocomplete'), 'inline', 'React took its value away');
    await act(async () => t.view.setAc!('list'));
    await act(async () => t.view.setOff!(true));
    assert.equal(ta.getAttribute('aria-autocomplete'), 'list', 'off: the latest value of the page');
    await act(async () => t.view.setAc!('none'));
    assert.equal(ta.getAttribute('aria-autocomplete'), 'none', 'a render while it is off is the page own');
  });

  it('unmounting puts the page aria-autocomplete back', async () => {
    const t = setup({ ac: 'none' });
    await t.mount();
    const ta = t.view.ta!;
    assert.equal(ta.getAttribute('aria-autocomplete'), 'inline');
    await act(async () => root.render(<div />));
    assert.equal(ta.getAttribute('aria-autocomplete'), 'none');
    root = createRoot(host);
  });

  it('the class is there whether the box is focused or not', async () => {
    const t = setup();
    await t.mount();
    t.view.ta!.blur();
    assert.ok(t.view.ta!.classList.contains('grayling-box'));
  });

  it('unmounting takes the class, the mirror and the chips away, and stops the subscription', async () => {
    const t = setup();
    await t.mount();
    const ta = t.view.ta!;
    await t.type('wor');
    await settle();
    assert.equal(t.listeners.size, 1);
    await act(async () => root.render(<div />));
    assert.equal(host.querySelector('.grayling-mirror'), null);
    assert.ok(!ta.classList.contains('grayling-box'));
    assert.equal(t.listeners.size, 0);
    root = createRoot(host);
  });

  it('works under StrictMode (effects run twice)', async () => {
    const t = setup();
    await t.mount(true);
    assert.ok(t.view.ta!.classList.contains('grayling-box'));
    await t.type('wor');
    await settle();
    assert.deepEqual(t.grey(), ['ld', ' is']);
    assert.equal(t.listeners.size, 1);
  });

  it('a word typed wrong: a marks layer, a chip in the page body with Tab and ×', async () => {
    const t = setup({ text: 'I saw ' });
    await t.mount();
    await t.type('teh ');
    await settle();
    const marks = host.querySelectorAll('.grayling-mark');
    assert.equal(marks.length, 1);
    assert.equal(marks[0].textContent, 'teh');
    const c = t.chips();
    assert.equal(c.length, 1);
    assert.equal(c[0].parentElement, page.document.body);
    const [accept, keep] = [...c[0].querySelectorAll('button')];
    assert.equal(accept.getAttribute('aria-label'), 'Replace with the');
    assert.equal(keep.getAttribute('aria-label'), 'Keep as typed');
    assert.equal(accept.querySelector('kbd')?.textContent, 'Tab');
    assert.equal(accept.querySelector('.grayling-chip-strong')?.textContent, 'he');
    assert.equal(await t.key('Tab'), true);
    assert.equal(t.view.ta!.value, 'I saw the ');
    await settle(10);
    assert.equal(t.chips().length, 0);
  });

  it('a click on the chip takes the fix', async () => {
    const t = setup({ text: 'I saw ' });
    await t.mount();
    await t.type('teh ');
    await settle();
    await act(async () => t.chips()[0].querySelector('button')!.click());
    assert.equal(t.view.ta!.value, 'I saw the ');
  });

  it('a word suggested inside a text: a chip over the caret, a tap takes it', async () => {
    const t = setup({ text: 'Hello world today' });
    await t.mount();
    t.view.ta!.setSelectionRange(5, 5);
    await act(async () => void t.view.ta!.dispatchEvent(new Event('click', { bubbles: true })));
    await settle();
    await t.type('x');
    await settle();
    const c = t.chips();
    assert.equal(c.length, 1);
    assert.equal(c[0].querySelector('.grayling-chip-typed')?.textContent, 'Hellox');
    assert.equal(c[0].querySelector('.grayling-chip-rest')?.textContent, 'es');
    assert.equal(c[0].querySelector('button')!.getAttribute('aria-label'), 'Complete with Helloxes');
    assert.deepEqual(t.grey(), [null, null]);
    await act(async () => c[0].querySelector('button')!.click());
    assert.equal(t.view.ta!.value, 'Helloxes world today');
  });

  it('labels, classes, attributes and a kbd render prop come from the app', async () => {
    const t = setup({
      text: 'I saw ',
      labels: { replace: (w) => `Ersetzen durch ${w}`, keep: () => 'So lassen', complete: (w) => `Mit ${w} beenden`, tab: () => 'Tab ⇥' },
      classes: { chipBox: 'rounded border', chipPart: 'part', mark: 'my-mark', grey: 'text-fg-3', greyNext: 'text-fg-3/50', mirror: 'pointer-events-none absolute' },
      kbd: (l) => <b className="my-kbd">{l}</b>,
      attributes: { chip: { 'data-keeps-editing': '' }, grey: { 'data-tip': 'suggest' } },
    });
    await t.mount();
    await t.type('teh ');
    await settle();
    const c = t.chips()[0];
    assert.ok(c.hasAttribute('data-keeps-editing'));
    assert.ok(c.querySelector('.rounded.border'));
    const [accept, keep] = [...c.querySelectorAll('button')];
    assert.equal(accept.getAttribute('aria-label'), 'Ersetzen durch the');
    assert.equal(keep.getAttribute('aria-label'), 'So lassen');
    assert.equal(accept.querySelector('.my-kbd')?.textContent, 'Tab ⇥');
    assert.equal(accept.querySelector('kbd'), null);
    assert.ok(host.querySelector('.my-mark'));
    assert.equal(host.querySelector('.grayling-mark'), null);
    await t.key('Escape');
    await t.type('wor');
    await settle();
    assert.ok(host.querySelector('[data-tip="suggest"] .text-fg-3'));
    assert.ok(host.querySelector('.pointer-events-none.absolute'));
  });

  it('warm is called when the box gets the focus', async () => {
    let warmed = 0;
    const t = setup({ warm: () => warmed++ });
    await t.mount();
    assert.ok(warmed >= 1);
  });

  it('makeSuggester serves a box that is not a textarea (an adapter of your own)', async () => {
    const t = setup();
    let text = 'Hello wor';
    const told: (string | null)[] = [];
    const sug = t.s.makeSuggester(
      { place: 'notes', read: () => ({ before: text, after: '' }), insert: (s) => void (text += s), replace: () => false, context: () => ({}) },
      (v) => told.push(v.grey ? v.grey.word : null),
    );
    sug.sync();
    await sleep(DEBOUNCE_MS + 40);
    assert.deepEqual(told.at(-1), 'ld');
    assert.equal(t.log[0].surface, 'text');
    assert.equal(sug.key({ key: 'Tab', shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, preventDefault() {}, stopPropagation() {} }), true);
    assert.equal(text, 'Hello world');
    sug.reset();
  });
});

describe('createSuggest: what a screen reader is told', () => {
  const live = () => page.document.querySelector('[data-grayling-live]') as HTMLElement | null;

  it('puts a suggestion that has stood for 1.2 s in the live region, once, and takes the region away with the box', async () => {
    const t = setup();
    await t.mount();
    await t.type('wor');
    await settle();
    assert.deepEqual(t.grey(), ['ld', ' is']);
    assert.equal(live()?.textContent, '', 'not at once');
    await settle(1_300);
    assert.equal(live()?.textContent, 'Suggestion: world. Tab takes it.');
    assert.equal(live()?.getAttribute('aria-live'), 'polite');
    assert.equal(page.document.querySelectorAll('[data-grayling-live]').length, 1);
    // The chips are hidden from screen readers; the grey text was already.
    await t.key('Escape');
    await settle(10);
    assert.equal(live()?.textContent, '', 'cleared when hidden');
    await act(async () => root.unmount());
    assert.equal(live(), null, 'gone with the box');
    root = createRoot(host);
  });

  it('is off with `announce: false`', async () => {
    const t = setup({ announce: false });
    await t.mount();
    await t.type('wor');
    await settle(1_300);
    assert.deepEqual(t.grey(), ['ld', ' is']);
    assert.equal(live(), null);
  });

  it('hides the chips from a screen reader', async () => {
    await act(async () => root.render(<MidChip typed="wo" word="rld" anchor={() => null} within={() => null} onTake={() => {}} />));
    assert.equal((page.document.body.querySelector('[data-grayling-chip]') as HTMLElement).getAttribute('aria-hidden'), 'true');
  });
});

describe('the pieces on their own', () => {
  it('GreyMirror draws the text before the caret unseen and the grey words after it', async () => {
    const ta = page.document.createElement('textarea');
    host.append(ta);
    await act(async () => root.render(<GreyMirror ta={ta} before="Hello wor" grey={{ word: 'ld', next: ' is' }} />));
    const m = host.querySelector('.grayling-mirror')!;
    assert.equal(m.firstElementChild!.textContent, 'Hello wor');
    assert.equal(m.querySelector('.grayling-grey')!.textContent, 'ld');
    assert.equal(m.querySelector('.grayling-grey-next')!.textContent, ' is');
  });

  it('FixChip and MidChip draw in the page body; on a touch screen no key is shown', async () => {
    page.touch = true;
    const calls: string[] = [];
    await act(async () =>
      root.render(
        <>
          <FixChip fix={{ start: 0, end: 3, typed: 'teh', word: 'the', tab: false }} anchor={() => null} within={() => null} onAccept={() => calls.push('accept')} onKeep={() => calls.push('keep')} />
          <MidChip typed="wo" word="rld" anchor={() => null} within={() => null} onTake={() => calls.push('take')} />
        </>,
      ),
    );
    const chips = [...page.document.body.querySelectorAll('[data-grayling-chip]')] as HTMLElement[];
    assert.equal(chips.length, 2);
    assert.equal(page.document.body.querySelector('kbd'), null);
    chips[0].querySelectorAll('button')[0].click();
    chips[0].querySelectorAll('button')[1].click();
    chips[1].querySelector('button')!.click();
    assert.deepEqual(calls, ['accept', 'keep', 'take']);
    // With no anchor, the chip stays hidden.
    assert.equal(chips[0].style.visibility, 'hidden');
  });

  it('a dimmed Tab when the grey word owns it', async () => {
    await act(async () => root.render(<FixChip fix={{ start: 0, end: 3, typed: 'teh', word: 'the', tab: false }} anchor={() => null} within={() => null} onAccept={() => {}} onKeep={() => {}} />));
    assert.ok(page.document.body.querySelector('.grayling-chip-dim kbd'));
    await act(async () => root.render(<FixChip fix={{ start: 0, end: 3, typed: 'teh', word: 'the', tab: true }} anchor={() => null} within={() => null} onAccept={() => {}} onKeep={() => {}} />));
    assert.equal(page.document.body.querySelector('.grayling-chip-dim'), null);
  });

  it('createSuggest gives the chips with its look on them (an editor draws them itself), and the × can be the app\'s own icon', async () => {
    const s = createSuggest({ send: send(), gate: () => gateOn, client: 'c1', classes: { chipClose: 'my-close', chipBox: 'my-box' }, labels: { keep: () => 'Behalten' }, icons: { close: <svg data-mine="x" /> } });
    await act(async () =>
      root.render(
        <>
          <s.FixChip fix={{ start: 0, end: 3, typed: 'teh', word: 'the', tab: true }} anchor={() => null} within={() => null} onAccept={() => {}} onKeep={() => {}} />
          <s.MidChip typed="wo" word="rld" anchor={() => null} within={() => null} onTake={() => {}} />
        </>,
      ),
    );
    const close = page.document.body.querySelector('button.my-close') as HTMLElement;
    assert.ok(close, 'the app\'s class');
    assert.equal(close.getAttribute('aria-label'), 'Behalten');
    assert.ok(close.querySelector('svg[data-mine]'), 'its own icon, not the package\'s');
    assert.equal(page.document.body.querySelectorAll('.my-box').length, 2);
    // Without an icon of its own, the package's is drawn.
    const plain = createSuggest({ send: send(), gate: () => gateOn, client: 'c2' });
    await act(async () => root.render(<plain.FixChip fix={{ start: 0, end: 3, typed: 'teh', word: 'the', tab: true }} anchor={() => null} within={() => null} onAccept={() => {}} onKeep={() => {}} />));
    assert.ok(page.document.body.querySelector('.grayling-chip-close svg'));
  });
});
