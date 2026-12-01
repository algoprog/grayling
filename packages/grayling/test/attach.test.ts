// attach(): word suggestions in a plain <textarea> and <input type="text">, in jsdom (which has no layout: every box is 0 × 0).
import assert from 'node:assert/strict';
import { afterEach, beforeEach, describe, it } from 'node:test';
import type { SuggestRequest, SuggestResponse } from '../src/index.js';
import { attach, postTo, simpleGate, type Attached } from '../src/web/attach.js';
import { DEBOUNCE_MS } from '../src/web/suggester.js';
import { openPage, press, sleep, typeInto, type Page } from './dom.js';

const settle = () => sleep(DEBOUNCE_MS + 40);
const ans = (p: Partial<SuggestResponse>): SuggestResponse => ({ word: '', next: '', conf: 0.9, confNext: 0.9, show: true, showNext: true, plan: 'mix', ...p });
const fixAns = (back: number, typed: string, word: string): SuggestResponse => ans({ show: false, conf: 0, fix: { back, typed, word, conf: 0.9 } });

/** The words a fake engine knows: completes "wor" to "world is", "teh" is a typo of "the". */
const fake = (log: SuggestRequest[] = []) => async (req: SuggestRequest): Promise<SuggestResponse | null> => {
  log.push(req);
  if (/wor$/.test(req.text)) return ans({ word: 'ld', next: ' is' });
  if (/\bteh $/.test(req.text) || /\bteh$/.test(req.text)) return fixAns(3 + (req.text.endsWith(' ') ? 1 : 0), 'teh', 'the');
  if (/Hellox$/.test(req.text)) return ans({ word: 'es', next: '', showNext: false });
  return null;
};

let page: Page;
let at: Attached | null = null;
beforeEach(() => {
  page = openPage();
});
afterEach(() => {
  at?.detach();
  at = null;
  page.close();
});

const make = (tag: 'textarea' | 'input', text = ''): HTMLTextAreaElement | HTMLInputElement => {
  const el = page.document.createElement(tag);
  if (el instanceof page.window.HTMLInputElement) el.type = 'text';
  el.value = text;
  page.document.getElementById('root')!.append(el);
  el.focus();
  el.setSelectionRange(text.length, text.length);
  return el;
};
const mirror = (el: Element) => el.nextElementSibling as HTMLElement | null;
const greyOf = (el: Element) => {
  const m = mirror(el);
  return m?.classList.contains('grayling-mirror') ? [m.querySelector('.grayling-grey')?.textContent ?? '', m.querySelector('.grayling-grey-next')?.textContent ?? ''] : null;
};
const chips = () => [...page.document.body.querySelectorAll('[data-grayling-chip]')] as HTMLElement[];

describe('attach: a textarea', () => {
  it('draws the rest of the word and the next word in grey when typing', async () => {
    const el = make('textarea', 'Hello ');
    at = attach(el, { send: fake() });
    typeInto(el, 'wor');
    await settle();
    assert.deepEqual(greyOf(el), ['ld', ' is']);
    // The mirror is aria-hidden, lets the pointer through, and is over the box.
    const m = mirror(el)!;
    assert.equal(m.getAttribute('aria-hidden'), 'true');
    assert.equal(m.style.pointerEvents, 'none');
    assert.equal(m.style.position, 'absolute');
    // Its first part is the text before the caret, unseen, so that the grey words sit right after it.
    assert.equal((m.firstElementChild as HTMLElement).textContent, 'Hello wor');
    assert.equal((m.firstElementChild as HTMLElement).style.visibility, 'hidden');
  });

  it('Tab takes the word (and the next word becomes the grey word), → at the end takes both', async () => {
    const el = make('textarea', 'Hello ');
    const events: string[] = [];
    at = attach(el, { send: fake(), spaceAfter: false });
    el.addEventListener('keydown', (e) => events.push(`own:${e.defaultPrevented}`));
    typeInto(el, 'wor');
    await settle();
    assert.equal(press(el, 'Tab'), true, 'Tab was taken (default prevented)');
    assert.equal(el.value, 'Hello world');
    assert.deepEqual(greyOf(el), [' is', '']);
    assert.equal(press(el, 'ArrowRight'), true);
    assert.equal(el.value, 'Hello world is');
    assert.equal(greyOf(el), null);
    // The box's own handler saw Tab already prevented: the capture listener comes first.
    assert.equal(events[0], 'own:true');
  });

  it('→ takes the word and the next', async () => {
    const el = make('textarea', 'Hello wor');
    at = attach(el, { send: fake(), spaceAfter: false });
    typeInto(el, '');
    el.dispatchEvent(new Event('focus'));
    await settle();
    assert.deepEqual(greyOf(el), ['ld', ' is']);
    assert.equal(press(el, 'ArrowRight'), true);
    assert.equal(el.value, 'Hello world is');
  });

  it('Esc hides the grey words; Tab then is the box own', async () => {
    const el = make('textarea', 'Hello ');
    at = attach(el, { send: fake() });
    typeInto(el, 'wor');
    await settle();
    assert.ok(greyOf(el));
    assert.equal(press(el, 'Escape'), true);
    assert.equal(greyOf(el), null);
    assert.equal(mirror(el), null, 'the mirror is taken away');
    assert.equal(press(el, 'Tab'), false);
    assert.equal(el.value, 'Hello wor');
  });

  it('typing the grey letters uses them up with no new request', async () => {
    const log: SuggestRequest[] = [];
    const el = make('textarea', 'Hello ');
    at = attach(el, { send: fake(log) });
    typeInto(el, 'wor');
    await settle();
    const n = log.length;
    typeInto(el, 'l');
    await settle();
    assert.deepEqual(greyOf(el), ['d', ' is']);
    assert.equal(log.length, n);
  });

  it('puts the class grayling-box on the box while suggestions are on, and takes it off when they are off', () => {
    let on = true;
    const el = make('textarea');
    at = attach(el, { send: fake(), enabled: () => on });
    assert.ok(el.classList.contains('grayling-box'));
    on = false;
    at.refresh();
    assert.ok(!el.classList.contains('grayling-box'));
    on = true;
    at.refresh();
    assert.ok(el.classList.contains('grayling-box'));
  });

  describe('an id, for browsers that show accessibility clients no class (Firefox)', () => {
    it('a box without one gets grayling-box-… while suggestions are on, each its own, and loses it again', () => {
      let on = true;
      const el = make('textarea');
      const other = make('textarea');
      at = attach(el, { send: fake(), enabled: () => on });
      const b = attach(other, { send: fake() });
      assert.match(el.id, /^grayling-box-\d+$/);
      assert.match(other.id, /^grayling-box-\d+$/);
      assert.notEqual(el.id, other.id);
      b.detach();
      assert.equal(other.hasAttribute('id'), false);
      on = false;
      at.refresh();
      assert.equal(el.hasAttribute('id'), false);
      on = true;
      at.refresh();
      assert.match(el.id, /^grayling-box-/);
      at.detach();
      at = null;
      assert.equal(el.hasAttribute('id'), false);
    });

    it('the page own id is left alone, also one it sets or takes away later', async () => {
      const el = make('textarea');
      el.id = 'message';
      at = attach(el, { send: fake() });
      assert.equal(el.id, 'message');
      el.removeAttribute('id');
      await sleep(10);
      assert.match(el.id, /^grayling-box-/);
      el.id = 'later';
      await sleep(10);
      assert.equal(el.id, 'later');
      at.detach();
      at = null;
      assert.equal(el.id, 'later');
    });
  });

  describe('aria-autocomplete: the box says that it completes by itself', () => {
    const ac = (el: Element) => el.getAttribute('aria-autocomplete');

    it('inline while suggestions are on when the page gave none, and gone again when they are off', () => {
      let on = true;
      const el = make('textarea');
      at = attach(el, { send: fake(), enabled: () => on });
      assert.equal(ac(el), 'inline');
      on = false;
      at.refresh();
      assert.equal(el.hasAttribute('aria-autocomplete'), false, 'what the page set (nothing) is back');
      on = true;
      at.refresh();
      assert.equal(ac(el), 'inline');
    });

    it('with the page own value: none becomes inline, list becomes both, inline and both stay; each is put back', () => {
      for (const [mine, shown] of [['none', 'inline'], ['list', 'both'], ['inline', 'inline'], ['both', 'both']]) {
        let on = true;
        const el = make('input');
        el.setAttribute('aria-autocomplete', mine);
        at = attach(el, { send: fake(), enabled: () => on });
        assert.equal(ac(el), shown, mine);
        on = false;
        at.refresh();
        assert.equal(ac(el), mine, `${mine} back when off`);
        on = true;
        at.refresh();
        assert.equal(ac(el), shown, mine);
        at.detach();
        assert.equal(ac(el), mine, `${mine} back after detach`);
        at = null;
      }
    });

    it('follows the page when it changes the value meanwhile, and puts its latest back', async () => {
      let on = true;
      const el = make('textarea');
      at = attach(el, { send: fake(), enabled: () => on });
      assert.equal(ac(el), 'inline');
      el.setAttribute('aria-autocomplete', 'list');
      await sleep(10);
      assert.equal(ac(el), 'both', 'the page gave list while it is on');
      el.setAttribute('aria-autocomplete', 'none');
      await sleep(10);
      assert.equal(ac(el), 'inline');
      el.removeAttribute('aria-autocomplete');
      await sleep(10);
      assert.equal(ac(el), 'inline', 'the page took its value away: still ours');
      el.setAttribute('aria-autocomplete', 'list');
      await sleep(10);
      on = false;
      at.refresh();
      assert.equal(ac(el), 'list', 'the page latest value, not the first');
    });

    it('a page that changes it while suggestions are off is not overwritten', async () => {
      const el = make('textarea');
      el.setAttribute('aria-autocomplete', 'list');
      at = attach(el, { send: fake(), enabled: () => false });
      assert.equal(ac(el), 'list');
      el.setAttribute('aria-autocomplete', 'none');
      await sleep(10);
      assert.equal(ac(el), 'none');
    });

    it('detach puts the page value back, or takes ours away, and stops following', async () => {
      const el = make('textarea');
      at = attach(el, { send: fake() });
      assert.equal(ac(el), 'inline');
      at.detach();
      assert.equal(el.hasAttribute('aria-autocomplete'), false);
      el.setAttribute('aria-autocomplete', 'none');
      await sleep(10);
      assert.equal(ac(el), 'none', 'nothing watches it any more');
      at = null;
      const el2 = make('textarea');
      el2.setAttribute('aria-autocomplete', 'list');
      const a2 = attach(el2, { send: fake() });
      el2.setAttribute('aria-autocomplete', 'none'); // the page changed it, and the detach comes before the box looked
      a2.detach();
      assert.equal(ac(el2), 'none', 'what the page set last');
      a2.detach();
    });
  });

  it('keeps the class when something rewrites the box className', async () => {
    const el = make('textarea');
    at = attach(el, { send: fake() });
    el.className = 'a b';
    await sleep(10);
    assert.deepEqual([...el.classList].sort(), ['a', 'b', 'grayling-box']);
    el.className = '';
    await sleep(10);
    assert.ok(el.classList.contains('grayling-box'));
  });

  it('follows the gate: a place turned off has no class and no requests', async () => {
    const log: SuggestRequest[] = [];
    const g = { ...simpleGate()(), where: { chat: true, docs: true, notes: true, other: false } };
    const el = make('textarea', 'Hello ');
    at = attach(el, { send: fake(log), gate: () => g, place: 'other' });
    assert.ok(!el.classList.contains('grayling-box'));
    typeInto(el, 'wor');
    await settle();
    assert.equal(log.length, 0);
    assert.equal(greyOf(el), null);
  });

  it('subscribe: the switches changing from outside make the box look again', async () => {
    let on = false;
    let notify = () => {};
    const el = make('textarea');
    at = attach(el, { send: fake(), enabled: () => on, subscribe: (cb) => ((notify = cb), () => (notify = () => {})) });
    assert.ok(!el.classList.contains('grayling-box'));
    on = true;
    notify();
    assert.ok(el.classList.contains('grayling-box'));
  });

  it('detach takes everything away: the mirror, the chips, the class and the listeners', async () => {
    const log: SuggestRequest[] = [];
    const el = make('textarea', 'Hello ');
    const before = el.className;
    at = attach(el, { send: fake(log) });
    typeInto(el, 'wor');
    await settle();
    assert.ok(mirror(el));
    at.detach();
    assert.equal(mirror(el), null);
    assert.equal(chips().length, 0);
    assert.ok(!el.classList.contains('grayling-box'));
    assert.equal(el.className, before);
    const n = log.length;
    typeInto(el, 'l');
    await settle();
    assert.equal(log.length, n, 'no more requests');
    assert.equal(press(el, 'Tab'), false, 'Tab is the box own again');
    at.detach(); // twice is fine
    at = null;
  });

  it('sends the place, the context and the client id', async () => {
    const log: SuggestRequest[] = [];
    const el = make('textarea', 'Hello ');
    at = attach(el, { send: fake(log), place: 'chat', context: () => ({ reply: 'the reply', session: 's1' }), client: 'tab-x' });
    typeInto(el, 'wor');
    await settle();
    assert.deepEqual(log[0], { surface: 'chat', text: 'Hello wor', client: 'tab-x', reply: 'the reply', session: 's1' });
  });

  it('counts, judges and keeps are reported without any text', async () => {
    const counts: Record<string, number>[] = [];
    const el = make('textarea', 'Hello ');
    at = attach(el, { send: fake(), onCount: (c) => counts.push(c as Record<string, number>) });
    typeInto(el, 'wor');
    await settle();
    press(el, 'Tab');
    const sum = (k: string) => counts.reduce((a, c) => a + (c[k] ?? 0), 0);
    assert.equal(sum('shown'), 2, 'the word, and the next word that became the grey word');
    assert.equal(sum('taken'), 1);
    assert.equal(sum('saved'), 1);
    assert.ok(counts.every((c) => Object.values(c).every((v) => typeof v === 'number')));
  });

  it('a word typed wrong: a mark, a chip with the right word, Tab puts it in, labels and classes are the app own', async () => {
    const el = make('textarea', 'I saw ');
    at = attach(el, { send: fake(), labels: { replace: (w) => `Ersetzen durch ${w}`, keep: () => 'So lassen', tab: () => 'Tab' }, classes: { chipBox: 'my-box' }, kbd: (l) => Object.assign(page.document.createElement('span'), { textContent: `[${l}]` }) });
    typeInto(el, 'teh');
    await settle();
    typeInto(el, ' ');
    await settle();
    const marks = mirror(el)!.querySelectorAll('.grayling-mark');
    assert.equal(marks.length, 1);
    assert.equal(marks[0].textContent, 'teh');
    const c = chips();
    assert.equal(c.length, 1);
    assert.ok(c[0].querySelector('.my-box'));
    const accept = c[0].querySelector('button')!;
    assert.equal(accept.getAttribute('aria-label'), 'Ersetzen durch the');
    assert.equal(c[0].querySelectorAll('button')[1].getAttribute('aria-label'), 'So lassen');
    assert.equal(accept.textContent, 'the[Tab]');
    assert.equal(c[0].querySelector('.grayling-chip-strong')?.textContent, 'he', 'the letters that differ are strong');
    // The chip never takes the focus.
    const down = new Event('mousedown', { bubbles: true, cancelable: true });
    c[0].dispatchEvent(down);
    assert.equal(down.defaultPrevented, true);
    assert.equal(press(el, 'Tab'), true);
    assert.equal(el.value, 'I saw the ');
    assert.equal(chips().length, 0);
  });

  it('a click on the chip takes the fix; × keeps the word as typed', async () => {
    const kept: string[] = [];
    const el = make('textarea', 'I saw ');
    at = attach(el, { send: fake(), onKeep: (w) => kept.push(w) });
    typeInto(el, 'teh ');
    await settle();
    chips()[0].querySelectorAll('button')[1].click();
    assert.deepEqual(kept, ['teh']);
    assert.equal(el.value, 'I saw teh ');
    assert.equal(chips().length, 0);
    assert.equal(mirror(el)?.classList.contains('grayling-marks') ?? false, false);
  });

  it('a word suggested inside a text: a chip over the caret, the letters typed in the text colour, a tap takes it', async () => {
    const el = make('textarea', 'Hello world today');
    at = attach(el, { send: fake() });
    el.setSelectionRange(5, 5);
    el.dispatchEvent(new Event('click', { bubbles: true }));
    await settle();
    typeInto(el, 'x');
    await settle();
    const c = chips();
    assert.equal(c.length, 1);
    assert.equal(c[0].querySelector('.grayling-chip-typed')?.textContent, 'Hellox');
    assert.equal(c[0].querySelector('.grayling-chip-rest')?.textContent, 'es');
    assert.equal(c[0].querySelector('button')!.getAttribute('aria-label'), 'Complete with Hellox' + 'es');
    assert.equal(greyOf(el), null, 'no grey text after the caret: more text follows on the line');
    c[0].querySelector('button')!.click();
    assert.equal(el.value, 'Helloxes world today');
  });

  it('simple switches: midText false shows nothing inside a text', async () => {
    const log: SuggestRequest[] = [];
    const el = make('textarea', 'Hello world today');
    at = attach(el, { send: fake(log), midText: false });
    el.setSelectionRange(5, 5);
    el.dispatchEvent(new Event('click', { bubbles: true }));
    typeInto(el, 'x');
    await settle();
    assert.equal(chips().length, 0);
    assert.equal(log.length, 0);
  });

  it('needs a url or a send', () => {
    assert.throws(() => attach(make('textarea'), {}), /url.*send/);
  });
});

describe('attach: a one-line input', () => {
  it('draws the grey words after the caret too, on one line', async () => {
    const el = make('input', 'Hello ');
    at = attach(el, { send: fake(), spaceAfter: false });
    typeInto(el, 'wor');
    await settle();
    assert.deepEqual(greyOf(el), ['ld', ' is']);
    assert.equal(mirror(el)!.style.whiteSpace, 'pre');
    assert.ok(el.classList.contains('grayling-box'));
    press(el, 'Tab');
    assert.equal(el.value, 'Hello world');
    at.detach();
    at = null;
    assert.equal(mirror(el), null);
    assert.ok(!el.classList.contains('grayling-box'));
  });
});

describe('attach: url', () => {
  const realFetch = globalThis.fetch;
  afterEach(() => {
    globalThis.fetch = realFetch;
  });

  it('POSTs the request as JSON and shows the JSON answer; a 204 shows nothing', async () => {
    const calls: { url: string; init: RequestInit }[] = [];
    let status = 200;
    globalThis.fetch = (async (url: string, init: RequestInit) => {
      calls.push({ url, init });
      return status === 204 ? new Response(null, { status: 204 }) : new Response(JSON.stringify(ans({ word: 'ld', next: '' })), { status: 200, headers: { 'content-type': 'application/json' } });
    }) as typeof fetch;
    const el = make('textarea', 'Hello ');
    at = attach(el, { url: '/api/suggest', headers: { authorization: 'Bearer x' } });
    typeInto(el, 'wor');
    await settle();
    assert.equal(calls.length, 1);
    assert.equal(calls[0].url, '/api/suggest');
    assert.equal(calls[0].init.method, 'POST');
    assert.deepEqual(calls[0].init.headers, { 'content-type': 'application/json', authorization: 'Bearer x' });
    assert.equal(JSON.parse(calls[0].init.body as string).text, 'Hello wor');
    assert.deepEqual(greyOf(el), ['ld', '']);
    status = 204;
    press(el, 'Escape');
    typeInto(el, 'x');
    await settle();
    assert.equal(greyOf(el), null);
  });

  it('postTo: an error status is an error (the box shows nothing)', async () => {
    globalThis.fetch = (async () => new Response('no', { status: 500 })) as typeof fetch;
    await assert.rejects(postTo('/x')({ surface: 'text', text: 'a' }, new AbortController().signal), /500/);
  });
});
