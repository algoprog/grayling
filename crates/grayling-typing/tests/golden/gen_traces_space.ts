// The traces of `typing_traces_space.json`: the same kind of random scenarios as `gen_traces.ts` made, but run through THIS repository's TypeScript
// `Suggester` (packages/grayling, built to dist), with the space after a word that Tab or → takes on in most of them (and off in the rest),
// engine answers that carry a `lang` (English, French, Japanese or none), and `; : ! - %` among the typed pieces (ASCII only: the Rust offsets are bytes). The Rust tests
// (tests/differential.rs) replay them and demand the same. To make the file again, from the repository's folder:
//
//   (cd packages/grayling && npm ci && npm run build)
//   mkdir /tmp/gen && cp crates/grayling-typing/tests/golden/gen_traces_space.ts /tmp/gen/gen.mts && cd /tmp/gen
//   <typescript>/bin/tsc gen.mts --module nodenext --moduleResolution nodenext --target es2022 --skipLibCheck   # imports are relative to this folder: fix them
//   node gen.mjs <repo>/crates/grayling-typing/tests/golden/typing_traces_space.json 30
//
// (A scenario where an answer and a timer fall on the same millisecond is left out: the order of the two would be a matter of the clock.)
import { writeFileSync } from 'node:fs';
import { Suggester, type Adapter } from '../../../../packages/grayling/dist/web/suggester.js';
import type { Field, Gate, Place } from '../../../../packages/grayling/dist/web/logic.js';
import type { SuggestRequest, SuggestResponse } from '../../../../packages/grayling/dist/index.js';

let vnow = 0;
let tseq = 0;
interface T { due: number; seq: number; fn: () => void; kind: 's' | 'd' }
const timers = new Map<number, T>();
(globalThis as any).setTimeout = (fn: () => void, ms: number) => {
  const seq = ++tseq;
  timers.set(seq, { due: vnow + ms, seq, fn, kind: 's' });
  return seq;
};
(globalThis as any).clearTimeout = (id: number) => void timers.delete(id);
Date.now = () => vnow;

const flush = async () => {
  for (let i = 0; i < 30; i++) await Promise.resolve();
};

let tied = false;
async function advance(ms: number) {
  const target = vnow + ms;
  for (;;) {
    let best: T | undefined;
    for (const t of timers.values()) if (t.due <= target && (!best || t.due < best.due || (t.due === best.due && t.seq < best.seq))) best = t;
    if (!best) break;
    for (const t of timers.values()) if (t !== best && t.due === best.due && (t.kind === 'd' || best.kind === 'd')) tied = true;
    timers.delete(best.seq);
    vnow = Math.max(vnow, best.due);
    best.fn();
    await flush();
  }
  vnow = Math.max(vnow, target);
}

// ---- the random numbers
function rng(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const WORDS = ['hello', 'world', 'the', 'there', 'that', 'this', 'typo', 'receive', 'which', 'and', 'beautiful', 'kubernetes', 'today', 'tomorrow', 'cat', 'category'];
const TYPOS: Record<string, string> = { teh: 'the', recieve: 'receive', wich: 'which', adn: 'and', tpyo: 'typo', beatif: 'beautiful', taht: 'that' };
const FRAGS = ['teh ', 'recieve ', 'adn', ' the', 'wich', 'hello ', 'wor', 'ld', 'tpyo', '.', ',', ' ', '  ', '\n', '(', ')', '"', "don't", 'a', 'the cat', 'kubern', 'beatif', 'taht ', 'x', 'th', 'e', 'ca', 't', 'I saw teh', ' and ', 'hel', 'lo', '?', 'recie', 'v', 'wh', ';', ':', '!', '-', '%', ' ,', 'a b c'];

const hash = (s: string) => {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  return h >>> 0;
};

const word = (h: number) => WORDS[h % WORDS.length];

function fixOf(req: SuggestRequest, h: number): SuggestResponse['fix'] | undefined {
  const text = req.text;
  const trailing = /[^\p{L}']*$/u.exec(text)![0];
  const prefix = text.slice(0, text.length - trailing.length);
  const w = /[\p{L}']*$/u.exec(prefix)![0];
  const afterLetters = /^[\p{L}']*/u.exec(req.after ?? '')![0];
  if (!w) return undefined;
  if (!trailing) {
    const typed = w + afterLetters;
    if (TYPOS[typed]) return { back: w.length, typed, word: TYPOS[typed], conf: 0.9, ...(h % 4 === 0 ? { open: true } : {}) };
    if (!afterLetters && w.length >= 3) {
      const k = Object.keys(TYPOS).find((x) => x.startsWith(w) && x.length > w.length);
      if (k) return { back: w.length, typed: w, word: TYPOS[k], conf: 0.8, open: true };
    }
    return undefined;
  }
  if (trailing.length <= 4 && TYPOS[w]) return { back: w.length + trailing.length, typed: w, word: TYPOS[w], conf: 0.95 };
  return undefined;
}

function oracle(req: SuggestRequest, n: number): { delay: number | null; answer: SuggestResponse | null } {
  const h = (hash(`${req.text}|${req.after ?? ''}|${req.want ?? ''}|${req.apart ? 1 : 0}`) ^ Math.imul(n + 1, 2654435761)) >>> 0;
  const d = (h >>> 3) % 100;
  const delay = d < 55 ? 0 : d < 75 ? 3 + ((h >>> 9) % 23) : d < 90 ? 26 + ((h >>> 9) % 115) : d < 95 ? 200 + ((h >>> 9) % 700) : d < 98 ? 3000 + ((h >>> 9) % 1200) : null;
  const fix = fixOf(req, h);
  if (req.want === 'fix') {
    if ((h >>> 12) % 5 === 0) return { delay, answer: null };
    return { delay, answer: { word: '', next: '', conf: 0, confNext: 0, show: false, showNext: false, ...(fix ? { fix } : {}) } };
  }
  const cat = (h >>> 8) % 10;
  if (cat === 0) return { delay, answer: null };
  const tok = /[\p{L}']*$/u.exec(req.text)![0];
  const endsSpace = req.text === '' || /\s$/.test(req.text);
  let w = '';
  if (tok) {
    const c = WORDS.filter((x) => x.startsWith(tok.toLowerCase()) && x.length > tok.length);
    if (c.length) w = c[h % c.length].slice(tok.length);
  } else w = (endsSpace ? '' : ' ') + word(h);
  const next = ' ' + word(h >>> 5);
  const conf = ((h >>> 11) % 90 + 5) / 100;
  const confNext = ((h >>> 14) % 90 + 5) / 100;
  const lang = [undefined, 'eng_Latn', 'fra_Latn', 'jpn_Jpan'][(h >>> 20) % 4];
  const base: SuggestResponse = { word: w, next, conf, confNext, show: cat <= 6, showNext: (h & 1) === 0 && cat <= 6, plan: (['mix', 'llm', 'slm'] as const)[h % 3], ...(lang ? { lang } : {}) };
  if (cat === 9) {
    base.word = '';
    base.next = '';
    base.show = false;
    base.showNext = false;
    delete (base as any).plan;
  }
  if (fix && (h >>> 17) % 10 < 6) base.fix = fix;
  return { delay, answer: base };
}

const BASE_GATES: Gate[] = [
  { enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: true },
  { enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: false, fixTypos: true },
  { enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: false },
  { enabled: false, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: true },
  { enabled: true, state: 'starting', where: { chat: false, docs: true, notes: true, other: true }, browser: true, midText: true, fixTypos: true },
  { enabled: true, state: 'ready', where: { chat: true, docs: true, notes: true, other: true }, browser: true, midText: false, fixTypos: false },
];
const GATES: Gate[] = [...BASE_GATES.map((g) => ({ ...g, spaceAfter: true })), ...BASE_GATES.map((g) => ({ ...g, spaceAfter: false }))];

const PLACES: Place[] = ['chat', 'docs', 'notes', 'other'];

type Json = unknown;

async function scenario(seed: number) {
  const r = rng(seed);
  const pick = <X,>(a: readonly X[]) => a[Math.floor(r() * a.length)];
  const place = pick(PLACES);
  const rest = r() < 0.5 ? 40 : 500;
  const initial = r() < 0.3 ? '' : pick(FRAGS) + pick(FRAGS);
  timers.clear();
  vnow = 1000 + Math.floor(r() * 1000);
  tied = false;
  const box = { text: initial, caret: initial.length, focused: true, sel: null as null | [number, number], composing: false };
  const read = (): Field | null => {
    if (!box.focused) return null;
    if (box.sel) {
      const [a, z] = box.sel;
      return { before: box.text.slice(0, a), after: box.text.slice(z), selected: true, picked: box.text.slice(a, z), composing: box.composing };
    }
    return { before: box.text.slice(0, box.caret), after: box.text.slice(box.caret), composing: box.composing };
  };
  let ev: Json[] = [];
  let gate = GATES[0];
  const reqs: { delay: number | null; answer: SuggestResponse | null }[] = [];
  const ad: Adapter = {
    place,
    read,
    insert: (s) => {
      ev.push(['insert', s]);
      box.text = box.text.slice(0, box.caret) + s + box.text.slice(box.caret);
      box.caret += s.length;
    },
    replace: (a, z, w) => {
      ev.push(['replace', a, z, w]);
      const tailLen = box.text.length - Math.max(box.caret, z);
      box.text = box.text.slice(0, a) + w + box.text.slice(z);
      box.caret = box.text.length - tailLen;
    },
    context: () => ({ reply: 'the reply', prev: 'prev msg', doc: 'the doc', session: 's1' }),
  };
  const canon = (o: any): any => (Array.isArray(o) ? o.map(canon) : o && typeof o === 'object' ? Object.fromEntries(Object.keys(o).sort().filter((k) => o[k] !== undefined).map((k) => [k, canon(o[k])])) : o);
  let n = 0;
  const s = new Suggester(ad, (v) => ev.push(['view', canon({ grey: v.grey, mid: v.mid, marks: v.marks, fix: v.fix })]), {
    send: (req, signal) => {
      const i = n++;
      ev.push(['ask', i, canon(req)]);
      signal.addEventListener('abort', () => ev.push(['cancel', i]));
      const o = oracle(req, i);
      reqs.push(o);
      if (o.delay === null) return new Promise(() => {});
      if (o.delay === 0) return Promise.resolve(o.answer);
      return new Promise((res) => {
        const seq = ++tseq;
        timers.set(seq, { due: vnow + o.delay!, seq, kind: 'd', fn: () => res(o.answer) });
      });
    },
    gate: () => gate,
    client: 'tab1',
    count: (c) => {
      const nz = Object.fromEntries(Object.entries(c).filter(([, v]) => !!v));
      if (Object.keys(nz).length) ev.push(['count', canon(nz)]);
    },
    judge: (plan, conf, right) => ev.push(['judge', plan, conf, right]),
    keep: (w) => ev.push(['keep', w]),
    rest,
  });
  const key = (k: string) => ({ key: k, shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, isComposing: false, preventDefault() {}, stopPropagation() {} });
  const state = () => ({
    text: box.text,
    caret: box.caret,
    grey: s.grey,
    mid: !!s.grey && s.mid,
    marks: s.marks.map((m) => canon({ typed: m.typed, word: m.word, open: m.open, left: m.left, at: m.at, conf: m.conf })),
  });
  let lastText = '\u0000';
  const ops: Json[] = [];
  const trace: Json[] = [];
  const doOp = async (op: any) => {
    ops.push(op);
    ev = [];
    switch (op.op) {
      case 'type':
        for (const c of Array.from(op.s as string)) {
          box.text = box.text.slice(0, box.caret) + c + box.text.slice(box.caret);
          box.caret += c.length;
          s.sync();
        }
        break;
      case 'raw':
        box.text = box.text.slice(0, box.caret) + op.s + box.text.slice(box.caret);
        box.caret += op.s.length;
        break;
      case 'back':
        if (box.caret > 0) {
          box.text = box.text.slice(0, box.caret - 1) + box.text.slice(box.caret);
          box.caret--;
        }
        s.sync();
        break;
      case 'move':
        box.caret = Math.min(op.n, box.text.length);
        s.sync();
        break;
      case 'sync':
        s.sync();
        break;
      case 'focus':
        box.focused = op.v;
        s.sync();
        break;
      case 'select':
        box.sel = [Math.min(op.a, box.text.length), Math.min(op.z, box.text.length)];
        s.sync();
        break;
      case 'unselect':
        box.sel = null;
        s.sync();
        break;
      case 'compose':
        box.composing = op.v;
        s.sync();
        break;
      case 'key': {
        const taken = s.key(key(op.k));
        ev.push(['taken', taken]);
        break;
      }
      case 'accept':
        s.accept();
        break;
      case 'keep':
        s.keep();
        break;
      case 'tab':
        s.tab();
        break;
      case 'reset':
        s.reset();
        break;
      case 'gate':
        gate = GATES[op.i];
        break;
      case 'advance':
        await advance(op.ms);
        break;
      case 'clock':
        vnow += op.ms;
        break;
    }
    await flush();
    const st: any = state();
    if (st.text === lastText) delete st.text;
    else lastText = st.text;
    trace.push({ ev, state: st });
  };

  const total = 60 + Math.floor(r() * 90);
  for (let i = 0; i < total; i++) {
    const x = r();
    const g = s.grey;
    if (x < 0.3) {
      let t: string;
      if (g && r() < 0.6) {
        const all = g.word + g.next;
        const chars = Array.from(all);
        t = chars.slice(0, 1 + Math.floor(r() * Math.min(chars.length, 4))).join('');
      } else t = pick(FRAGS);
      await doOp({ op: 'type', s: t });
      if (r() < 0.7) await doOp({ op: 'advance', ms: pick([28, 31, 35, 41, 47, 53, 66, 90, 140, 520, 33, 36]) });
    } else if (x < 0.46) await doOp({ op: 'advance', ms: pick([1, 5, 9, 17, 29, 31, 37, 44, 52, 61, 77, 95, 130, 250, 480, 520, 700]) + Math.floor(r() * 3) });
    else if (x < 0.65) {
      // Part of a word, Tab or → once an answer has had time to come, then often what is typed next after the added space: punctuation, or a letter.
      if (r() < 0.8) await doOp({ op: 'type', s: pick([' ', ' ', '']) + pick(['hel', 'wor', 'the', 'tod', 'cat', 'kub', 'thi', 'whi', 'and', 'bea']) });
      await doOp({ op: 'advance', ms: pick([40, 60, 120, 600]) });
      await doOp({ op: 'key', k: r() < 0.75 ? 'Tab' : 'ArrowRight' });
      if (r() < 0.75) await doOp({ op: 'type', s: pick(['.', ',', ';', ':', '!', '?', ')', 'x', ' ', "'", '-', '%', ',,', '(']) });
    }
    else if (x < 0.69) await doOp({ op: 'key', k: 'Escape' });
    else if (x < 0.75) await doOp({ op: 'back' });
    else if (x < 0.81) await doOp({ op: 'move', n: Math.floor(r() * (box.text.length + 1)) });
    else if (x < 0.83) await doOp({ op: 'accept' });
    else if (x < 0.85) await doOp({ op: 'keep' });
    else if (x < 0.86) await doOp({ op: 'tab' });
    else if (x < 0.875) {
      await doOp({ op: 'focus', v: false });
      if (r() < 0.5) await doOp({ op: 'advance', ms: pick([40, 120, 600]) });
      await doOp({ op: 'focus', v: true });
    }
    else if (x < 0.9) {
      const a = Math.floor(r() * (box.text.length + 1));
      await doOp({ op: 'select', a, z: Math.min(box.text.length, a + Math.floor(r() * 8)) });
      if (r() < 0.5) await doOp({ op: 'advance', ms: pick([40, 120, 600]) });
      await doOp({ op: 'unselect' });
    }
    else if (x < 0.91) {
      await doOp({ op: 'compose', v: true });
      await doOp({ op: 'type', s: pick(['ab', 'x', 'teh']) });
      await doOp({ op: 'compose', v: false });
    }
    else if (x < 0.93) await doOp({ op: 'gate', i: r() < 0.7 ? 0 : r() < 0.7 ? 1 + Math.floor(r() * 2) : Math.floor(r() * GATES.length) });
    else if (x < 0.94) await doOp({ op: 'reset' });
    else if (x < 0.96) await doOp({ op: 'raw', s: pick(['a', 'bc', 'teh', 'pasted text here']) });
    else if (x < 0.975) await doOp({ op: 'clock', ms: pick([3001, 3500, 100]) });
    else await doOp({ op: 'sync' });
  }
  await doOp({ op: 'advance', ms: 5000 });
  return { seed, place, rest, initial, gates: GATES, ops, reqs, trace, tied };
}

const out = process.argv[2];
const count = Number(process.argv[3] ?? 40);
const all: any[] = [];
let seed = 1;
while (all.length < count) {
  const sc = await scenario(seed++);
  if (sc.tied) continue;
  all.push(sc);
}
writeFileSync(out, JSON.stringify(all));
console.log(`wrote ${all.length} scenarios (seeds up to ${seed - 1}), ops ${all.reduce((n, s) => n + s.ops.length, 0)}, requests ${all.reduce((n, s) => n + s.reqs.length, 0)}`);
