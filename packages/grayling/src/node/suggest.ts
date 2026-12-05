/** `suggest`: the request to the wire, the answer back, and what an app's settings make of a request. */
import type { SuggestFix, SuggestResponse, SuggestSettings } from '../index.js';
import type { CorrectEdit, CorrectRequest, Correction, GraylingRequestOptions, GraylingSuggestRequest, NoneWhy, SuggestOutcome } from './types.js';
import { snake, type Wire } from './wire.js';

const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);

/** The `suggest` request as it goes over the wire. `tab`: a newer request of the same tab drops the one before it. */
export function suggestToWire(req: GraylingSuggestRequest, tab?: string): Wire {
  const w: Wire = { surface: req.surface, text: req.text };
  for (const k of ['reply', 'prev', 'doc', 'session', 'after'] as const) if (req[k] !== undefined) w[k] = req[k];
  if (req.apart) w.apart = true;
  if (req.want) w.want = req.want;
  w.fix = req.fix ?? true;
  w.precision = req.precision ?? 0.2;
  for (const k of ['next', 'cache', 'switch', 'words', 'typedWords', 'contextWords'] as const) if (req[k] !== undefined) w[snake(k)] = req[k];
  const t = tab ?? req.client;
  if (t) w.tab = t;
  return w;
}

/** A word typed wrong, when it is whole: the host's words are checked again, as a page must not be sent half a fix. */
function fixOf(f: unknown): SuggestFix | undefined {
  if (!f || typeof f !== 'object') return undefined;
  const { back, typed, word, conf, open } = f as Record<string, unknown>;
  const text = (v: unknown): v is string => typeof v === 'string' && v.length > 0 && [...v].length <= 64;
  if (typeof back !== 'number' || !Number.isInteger(back) || back < 0) return undefined;
  if (!text(typed) || !text(word) || typed === word) return undefined;
  if (typeof conf !== 'number' || !Number.isFinite(conf) || conf < 0 || conf > 1) return undefined;
  return { back, typed, word, conf, ...(open === true ? { open: true } : {}) };
}

/** The host's answer (`{"none": why}` or an `Answer`) as the response a text box takes. */
export function outcomeFromWire(a: Wire, req: Pick<GraylingSuggestRequest, 'next'>): SuggestOutcome<SuggestResponse> {
  if (typeof a.none === 'string') return { response: null, why: a.none as NoneWhy };
  const next = req.next !== false && typeof a.next === 'string' ? a.next : '';
  const out: SuggestResponse = {
    word: typeof a.word === 'string' ? a.word : '',
    next,
    conf: num(a.conf),
    confNext: next ? num(a.conf_next) : 0,
    show: !!a.show,
    showNext: !!a.show && !!a.show_next && !!next,
  };
  if (a.plan === 'mix' || a.plan === 'llm' || a.plan === 'slm') out.plan = a.plan;
  if (typeof a.lang === 'string' && a.lang) out.lang = a.lang;
  if (a.model === 'base' || a.model === 'personal') out.model = a.model;
  const fix = fixOf(a.fix);
  if (fix) out.fix = fix;
  const ms = a.ms && typeof a.ms === 'object' ? num((a.ms as Record<string, unknown>).total) : 0;
  if (ms) out.ms = ms;
  return { response: out };
}

/** The `correct` request as it goes over the wire (`tab`: a newer request of the box drops the one before it). */
export function correctToWire(req: CorrectRequest, tab?: string): Wire {
  const w: Wire = { text: req.text, mode: req.mode ?? 'fix' };
  if (req.before !== undefined) w.before = req.before;
  if (req.lang !== undefined) w.lang = req.lang;
  if (tab) w.tab = tab;
  return w;
}

/** The host's answer to `correct` (`{"none": why}` or a correction): edits that do not fit a text of this length are left out. */
export function correctionFromWire(a: Wire, req: Pick<CorrectRequest, 'text'>): SuggestOutcome<Correction> {
  if (typeof a.none === 'string') return { response: null, why: a.none as NoneWhy };
  if (typeof a.text !== 'string' || !Array.isArray(a.edits)) return { response: null, why: 'failed' };
  const n = [...req.text].length;
  const edits: CorrectEdit[] = [];
  let at = 0;
  for (const e of a.edits as Record<string, unknown>[]) {
    const { start, end, replacement, kind } = e;
    if (!Number.isInteger(start) || !Number.isInteger(end) || typeof replacement !== 'string' || typeof kind !== 'string') continue;
    if ((start as number) < at || (end as number) < (start as number) || (end as number) > n) continue;
    edits.push({ start: start as number, end: end as number, replacement, kind });
    at = end as number;
  }
  const ms = a.ms && typeof a.ms === 'object' ? num((a.ms as Record<string, unknown>).total) : 0;
  return { response: { text: a.text, edits, ...(ms ? { ms } : {}) } };
}

/**
 * What an app's own settings make of a request, as Hydor's service does: false when nothing is to be suggested (suggestions are
 * off, or off where the request comes from, or the word inside a text / the fix alone is off), else the options of the request.
 */
export function optionsFor(s: SuggestSettings, req: Pick<GraylingSuggestRequest, 'surface' | 'want' | 'after' | 'session'>): GraylingRequestOptions | false {
  if (!s.enabled) return false;
  const w = s.where;
  if (!(req.surface === 'chat' ? w.chat : req.surface === 'doc' ? w.docs : w.other || w.notes)) return false;
  if (req.want === 'fix' ? !s.fixTypos : req.after !== undefined && !s.midText) return false;
  // Inside a text (with the word to fit before what follows): no next word, no session cache.
  const inside = req.after !== undefined && req.want !== 'fix';
  return {
    fix: s.fixTypos,
    precision: s.precision,
    next: s.nextWord && !inside,
    cache: s.sessionCache && req.surface === 'chat' && !!req.session && !inside,
    switch: s.switchByLanguage,
    typedWords: s.typedWords,
    contextWords: s.contextWords,
  };
}
