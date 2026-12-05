// grayling/node against the real `grayling` program with the fake brain (GRAYLING_FAKE=1: no models, no set-up, answers from a short
// list of words). Set GRAYLING_TEST_PROGRAM to the built program; without it these are skipped.
import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, afterEach, describe, it } from 'node:test';
import { connect, GraylingError, paths, type ConnectOptions, type Grayling } from '../src/node/index.js';
import { waitFor } from './fake-host.js';

const PROGRAM = process.env.GRAYLING_TEST_PROGRAM;
const skip = !PROGRAM ? 'GRAYLING_TEST_PROGRAM is not set' : process.platform === 'win32' ? 'Unix sockets' : false;

const homes: string[] = [];
const clients: Grayling[] = [];
const pids = new Set<number>();
const newHome = () => {
  const h = mkdtempSync(join(tmpdir(), 'gr-fake-'));
  homes.push(h);
  return h;
};
const kill9 = (pid: number) => {
  try {
    process.kill(pid, 'SIGKILL');
  } catch {
    // gone
  }
};
afterEach(async () => {
  for (const g of clients.splice(0)) await g.close();
  for (const h of homes) {
    try {
      pids.add((JSON.parse(readFileSync(join(h, 'engine.json'), 'utf8')) as { pid: number }).pid);
    } catch {
      // no host
    }
  }
  for (const p of pids) kill9(p);
  pids.clear();
});
after(() => {
  for (const h of homes) {
    try {
      const s = paths({ home: h }).socket;
      if (s.kind === 'unix' && s.path.startsWith('/tmp/grayling-')) rmSync(dirname(s.path), { recursive: true, force: true });
    } catch {
      // not there
    }
    rmSync(h, { recursive: true, force: true });
  }
});

const fake = (home: string, o: ConnectOptions = {}): Promise<Grayling> =>
  connect({ home, program: PROGRAM, client: 'fake-test', env: { ...process.env, GRAYLING_FAKE: '1' }, timeouts: { start: 20_000, wait: 8000 }, ...o }).then((g) => {
    clients.push(g);
    if (g.host) pids.add(g.host.pid);
    return g;
  });

/** Asks until the (fake) brain has loaded: the first request starts it and is answered `starting`. */
async function suggest(g: Grayling, text: string, more: Record<string, unknown> = {}) {
  for (let i = 0; i < 200; i++) {
    const r = await g.suggestRaw({ surface: 'text', text, ...more });
    if (r.why !== 'starting') return r;
    await new Promise((x) => setTimeout(x, 25));
  }
  throw new Error('the fake brain did not load');
}

describe('the fake brain', { skip }, () => {
  it('is ready at once, with no language model', async () => {
    const g = await fake(newHome());
    const s = await g.state();
    assert.equal(s.status.state, 'ready');
    assert.equal(s.status.llm.state, 'off');
    assert.match(s.status.llm.detail ?? '', /GRAYLING_FAKE/);
    assert.equal(s.status.model.kind, 'base');
  });

  it('completes the longest word of the list from three letters, says a next word, and gives the same answer every time', async () => {
    const g = await fake(newHome());
    const a = await suggest(g, 'Thanks, tha');
    assert.equal(a.response?.word, 'nks');
    assert.equal(a.response?.next, ' for');
    assert.equal(a.response?.show, true);
    const b = await g.suggest({ surface: 'text', text: 'Thanks, tha' });
    assert.deepEqual({ ...b, ms: 0 }, { ...a.response, ms: 0 });
    // Two letters are not enough; a word that is not in the list has nothing.
    assert.equal((await g.suggest({ surface: 'text', text: 'see th' }))?.show, false);
    assert.equal((await g.suggest({ surface: 'text', text: 'qqq zzy' }))?.show, false);
    // Other languages.
    assert.equal((await g.suggest({ surface: 'text', text: 'Bonj' }))?.word, 'our');
    assert.equal((await g.suggest({ surface: 'text', text: 'Ευχαρ' }))?.word, 'ιστώ');
    // A text with the rest of its word after the caret is left alone.
    assert.equal((await g.suggest({ surface: 'text', text: 'tha', after: 'nks' }))?.show, false);
  });

  it('fixes a dozen misspellings when asked, and the person can keep one as typed', async () => {
    const g = await fake(newHome());
    const first = await suggest(g, 'I will definately ', { fix: true });
    assert.deepEqual(first.response?.fix, { back: 11, typed: 'definately', word: 'definitely', conf: 0.95 });
    for (const [wrong, right] of [['recieve', 'receive'], ['teh', 'the'], ['seperate', 'separate'], ['occured', 'occurred'], ['untill', 'until'], ['tommorow', 'tomorrow'], ['wich', 'which'], ['adress', 'address'], ['goverment', 'government'], ['beleive', 'believe'], ['accomodate', 'accommodate']]) {
      const r = await g.suggest({ surface: 'text', text: `x ${wrong} `, fix: true });
      assert.equal(r?.fix?.word, right, wrong);
    }
    assert.equal((await g.suggest({ surface: 'text', text: 'x teh ', fix: false }))?.fix, undefined, 'only when asked');
    assert.equal(await g.keep('teh'), 1);
    assert.equal((await g.suggest({ surface: 'text', text: 'x teh ', fix: true }))?.fix, undefined, 'a kept word is never a typo again');
  });

  it('keeps the settings, the counts and what was judged in files, and the next host has them', async () => {
    const home = newHome();
    const g = await fake(home);
    await g.set({ threads: 3, personalise: false });
    await g.usage({ shown: 5, taken: 2 }, { mix: { right: Array(40).fill(1), total: Array(40).fill(2) } });
    assert.equal((await g.state()).status.usage.total.shown, 5);
    assert.deepEqual(JSON.parse(readFileSync(join(home, 'settings.json'), 'utf8')), { threads: 3, personalise: false });
    await g.stopHost();
    await waitFor(() => !g.connected, 8000, 'the host to end');
    const again = await fake(home, { client: 'fake-test' });
    const s = await again.state();
    assert.equal(s.settings.threads, 3);
    assert.equal(s.settings.personalise, false);
    assert.equal(s.status.usage.total.taken, 2);
    assert.equal(s.status.thresholds.judged, 80);
  });

  it('takes a session as its own, with the client’s name in front', async () => {
    const g = await fake(newHome());
    await g.session('chat-1', ['one', 'two'], [true, false]);
    const r = await suggest(g, 'tha', { surface: 'chat', session: 'chat-1', reply: 'ok' });
    assert.equal(r.response?.word, 'nks');
  });

  it('adopts what an earlier Hydor kept, once', async () => {
    const home = newHome();
    const hydor = mkdtempSync(join(tmpdir(), 'gr-hydor-'));
    homes.push(hydor);
    const personal = join(hydor, 'personal');
    mkdirSync(personal);
    for (const f of ['model.safetensors', 'config.json', 'meta.json']) writeFileSync(join(personal, f), f);
    writeFileSync(join(personal, 'state.json'), JSON.stringify({ trainedAt: 1_700_000_000_000, since: 1 }));
    const g = await fake(home, { client: 'hydor' });
    const what = {
      usage: { since: 1_700_000_000_000, total: { shown: 9, typedThrough: 3 }, days: {} },
      kept: ['teh', 'wich'],
      settings: { llm: 'off', userWeight: 8 },
      personal,
    };
    assert.deepEqual((await g.adopt(what)).sort(), ['kept', 'personal', 'settings', 'usage']);
    const s = await g.state();
    assert.deepEqual([s.status.usage.total.shown, s.status.usage.total.typedThrough, s.status.kept, s.settings.llm, s.settings.userWeight], [9, 3, 2, 'off', 8]);
    assert.equal(readFileSync(join(home, 'personal', 'model.safetensors'), 'utf8'), 'model.safetensors');
    assert.deepEqual(await g.adopt(what), []);
    await assert.rejects(g.adopt({ personal: 'relative' }), (e: GraylingError) => e.code === 'cannot');
  });

  it('corrects whole sentences with the edits for the text asked about', async () => {
    const g = await fake(newHome());
    await suggest(g, 'tha'); // (the brain has loaded)
    const text = 'i will definately recieve teh message.';
    const c = await g.correct({ text });
    assert.equal(c?.text, 'I will definitely receive the message.');
    assert.deepEqual(c?.edits[0], { start: 0, end: 1, replacement: 'I', kind: 'case' });
    // applying the edits from the last to the first gives the text
    const chars = [...text];
    for (const e of [...(c?.edits ?? [])].reverse()) chars.splice(e.start, e.end - e.start, ...e.replacement);
    assert.equal(chars.join(''), c?.text);
    const imp = await g.correct({ text: 'That is a very good plan.', mode: 'improve' });
    assert.equal(imp?.text, 'That is a great plan.');
    const none = await g.correctRaw({ text: 'All is well.' });
    assert.deepEqual([none.response, none.why], [null, 'nothing to fix']);
    // too long: the host refuses it (an error of the host, not a none)
    await assert.rejects(g.correct({ text: 'x'.repeat(401) }), (e: GraylingError) => e.code === 'bad');
  });
});
