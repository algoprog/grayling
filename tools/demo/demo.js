// The page's side of the pictures: cards with a real grayling/web text box, answered by the real engine through
// `grayling http`, and the few things the film needs from the page (a caret, a key cap, a counter, a colour change on the
// word just taken). Nothing here moves by itself: the driver (film.mjs, stills.mjs) calls these with a time, takes a
// picture, and calls again, so the timing of the film does not depend on how fast this computer is.
import { attach, postTo } from '/web/web/index.js';

const q = new URLSearchParams(location.search);
const ENGINE = q.get('engine') ?? '/engine/v1/suggest';
document.documentElement.dataset.graylingTheme = q.get('theme') === 'light' ? 'light' : 'dark';
if (q.get('mode') === 'still') document.body.classList.add('still');
if (q.get('mode') === 'social') document.body.classList.add('social');

const stage = document.getElementById('stage');
const caretEl = document.getElementById('caret');
const state = { busy: 0, last: 0, input: 0, held: 0, heldMs: 0, log: [] };
// While `gate` is set, an answer from the engine waits here before the box gets it: the driver draws what the box shows before the
// answer, then lets it in, so that the picture before and the picture after are both real and neither depends on a race.
let gate = null;
let open = () => {};

// The engine's answer for the request the box made. (`grayling http` checks for words typed wrong only when the request says
// `fix: true`, as the Node client's does; `want: 'fix'` is the box's own.)
const post = postTo(ENGINE);
async function send(req, signal) {
  state.busy++;
  state.last = performance.now();
  const t0 = performance.now();
  try {
    const res = await post({ ...req, fix: true }, signal);
    state.log.push({ text: req.text.slice(-80), after: req.after, want: req.want, surface: req.surface, ms: Math.round(performance.now() - t0), res });
    if (gate && res) {
      state.heldMs = res.ms?.total ?? performance.now() - t0;
      state.held++;
      try { await gate; } finally { state.held--; }
    }
    return res;
  } finally {
    state.busy--;
    state.last = performance.now();
  }
}

const el = (tag, cls, text) => Object.assign(document.createElement(tag), cls ? { className: cls } : {}, text != null ? { textContent: text } : {});
const cards = new Map();

/** spec: { id, kind: 'mail'|'chat'|'note'|'box', rows?, who?, bubble?, title?, place, rows (textarea lines), text?, lang } */
function mount(spec) {
  const card = el('div', 'card ' + spec.kind);
  card.id = spec.id;
  if (spec.lang) card.lang = spec.lang;
  if (spec.top != null) card.style.top = spec.top + 'px';
  if (spec.kind === 'mail') for (const [k, v] of spec.rows) { const r = el('div', 'row'); r.append(el('span', 'k', k), el('span', 'v', v)); card.append(r); }
  if (spec.kind === 'note') card.append((() => { const r = el('div', 'row title'); r.append(el('span', 'v', spec.title)); return r; })());
  if (spec.kind === 'chat') card.append(el('div', 'who', spec.who), el('div', 'bubble', spec.bubble));
  const ta = el('textarea');
  ta.spellcheck = false;
  ta.setAttribute('autocomplete', 'off');
  if (spec.height) ta.style.height = spec.height + 'px';
  card.append(ta);
  if (spec.kind === 'chat') ta.classList.add('composer');
  stage.append(card);
  const context = spec.kind === 'chat' ? () => ({ reply: spec.bubble }) : undefined;
  const att = attach(ta, { send, place: spec.place ?? 'other', context, rest: 500 });
  ta.addEventListener('input', () => (state.input = performance.now()));
  cards.set(spec.id, { card, ta, att, spec });
  if (spec.text) ta.value = spec.text;
  return spec.id;
}

const C = (id) => cards.get(id);

/** Where the caret of a box is, in the stage's pixels: a copy of the box's text up to it, laid out the same way. */
function caretBox(ta) {
  const cs = getComputedStyle(ta);
  const m = el('div');
  for (const p of ['fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing', 'lineHeight', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth', 'boxSizing', 'wordBreak', 'tabSize', 'textIndent']) m.style[p] = cs[p];
  Object.assign(m.style, { position: 'absolute', visibility: 'hidden', left: '0', top: '0', width: ta.getBoundingClientRect().width + 'px', whiteSpace: 'pre-wrap', overflowWrap: 'break-word' });
  const at = ta.selectionStart ?? ta.value.length;
  const mark = el('span', '', '​');
  m.append(ta.value.slice(0, at), mark, ta.value.slice(at));
  stage.append(m);
  const r = mark.getBoundingClientRect();
  const mr = m.getBoundingClientRect();
  m.remove();
  const tr = ta.getBoundingClientRect();
  const s = stage.getBoundingClientRect();
  return { x: tr.left - s.left + (r.left - mr.left) - ta.scrollLeft, y: tr.top - s.top + (r.top - mr.top) - ta.scrollTop, h: r.height };
}

const api = {
  mount,
  theme(t) { document.documentElement.dataset.graylingTheme = t; },
  unmount(id) { const c = C(id); c.att.detach(); c.card.remove(); cards.delete(id); },
  show(id, opacity = 1) { C(id).card.style.opacity = String(opacity); },
  focus(id) { C(id).ta.focus(); },
  value(id) { return C(id).ta.value; },
  set(id, text, at) { const { ta } = C(id); ta.value = text; ta.setSelectionRange(at ?? text.length, at ?? text.length); ta.dispatchEvent(new Event('input', { bubbles: true })); },
  caretAt(id, at) { C(id).ta.setSelectionRange(at, at); },
  caret(id, on) {
    if (!on) return void (caretEl.style.opacity = '0');
    const b = caretBox(C(id).ta);
    Object.assign(caretEl.style, { left: b.x - 1.4 + 'px', top: b.y + 1 + 'px', height: Math.max(16, b.h - 2) + 'px', opacity: '1' });
  },
  /** The grey words, the chip and the marks that show now (what the real box drew). */
  seen() {
    const g = [...document.querySelectorAll('.grayling-grey')].map((e) => e.textContent).join('');
    const n = [...document.querySelectorAll('.grayling-grey-next')].map((e) => e.textContent).join('');
    const chip = document.querySelector('.grayling-chip-box');
    const marks = [...document.querySelectorAll('.grayling-mark')].map((e) => e.textContent);
    return { grey: g, next: n, chip: chip ? chip.textContent.replace(/\s+/g, ' ').trim() : '', marks };
  },
  /** Whether the box and the engine are quiet: nothing asked for, nothing typed or answered for `ms` milliseconds. */
  quiet(ms) { const now = performance.now(); return state.busy === 0 && now - state.last > ms && now - state.input > ms; },
  log() { return state.log; },
  status() { const now = performance.now(); return { busy: state.busy, held: state.held, heldMs: state.heldMs, sinceLast: now - state.last, sinceInput: now - state.input }; },
  hold(on) { if (on && !gate) gate = new Promise((r) => (open = r)); else if (!on && gate) { open(); gate = null; } },
  clearLog() { state.log.length = 0; },
  veil(on) { document.body.classList.toggle('veil', on); },
  /** The chip fading in (0 → 1), in place of its own CSS animation. */
  chipIn(p) {
    for (const c of document.querySelectorAll('.grayling-chip')) {
      const e = 1 - (1 - p) ** 2;
      c.style.opacity = String(e);
      c.style.transform = `translateY(${(1 - e) * 3}px)`;
    }
  },
  /** The word just taken, drawn over the box in the grey it had, going to the text's colour (p 0 → 1); null takes it away. */
  ghost(id, from, to, p) {
    for (const g of stage.querySelectorAll('.ghost')) g.remove();
    if (p == null) return;
    const { ta } = C(id);
    const cs = getComputedStyle(ta);
    const g = el('div', 'ghost');
    for (const k of ['fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'letterSpacing', 'lineHeight', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'borderTopWidth', 'borderRightWidth', 'borderBottomWidth', 'borderLeftWidth', 'boxSizing', 'wordBreak', 'tabSize']) g.style[k] = cs[k];
    const tr = ta.getBoundingClientRect();
    const s = stage.getBoundingClientRect();
    Object.assign(g.style, { left: tr.left - s.left + 'px', top: tr.top - s.top + 'px', width: tr.width + 'px', height: tr.height + 'px', whiteSpace: 'pre-wrap', overflowWrap: 'break-word', overflow: 'hidden' });
    const w = el('span', 'w', ta.value.slice(from, to));
    const mix = Math.round(p * 100);
    w.style.color = `color-mix(in srgb, var(--fg) ${mix}%, var(--grey))`;
    g.append(ta.value.slice(0, from), w);
    stage.append(g);
  },
  /** The key cap, `t` ms after the key went down (null: not there). */
  cap(t) {
    const c = document.getElementById('cap');
    if (t == null || t < 0) return void Object.assign(c.style, { opacity: '0', transform: 'none', borderColor: '', color: '' });
    const down = t < 100;
    const fade = t < 220 ? 1 : Math.max(0, 1 - (t - 220) / 320);
    Object.assign(c.style, {
      opacity: String(fade),
      transform: down ? 'translateY(1px)' : 'none',
      borderColor: down ? 'var(--accent)' : '',
      color: down ? 'var(--fg)' : '',
    });
  },
  /** The counter: text a at opacity oa over text b at opacity ob. */
  counter(a, oa = 1, b = '', ob = 0) {
    const A = document.getElementById('cnt-a');
    const B = document.getElementById('cnt-b');
    A.textContent = a == null ? '' : `keys saved ${a}`;
    A.style.opacity = String(oa);
    B.textContent = b === '' || b == null ? '' : `keys saved ${b}`;
    B.style.opacity = String(ob);
  },
  hideFoot(h) { document.getElementById('foot').style.visibility = h ? 'hidden' : ''; },
  rect(sel) { const e = document.querySelector(sel); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; },
  chipRect() { const e = document.querySelector('.grayling-chip-box'); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; },
};
window.demo = api;
window.demoReady = true;
