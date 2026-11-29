// grayling/node against the real program with the REAL models, against the Python engine's answers. NOT in the normal run:
//   GRAYLING_TEST_PROGRAM=<a release build of grayling>  GRAYLING_REAL_HOME=/tmp/<a folder that `grayling setup` made>
//   GRAYLING_REAL_JSON=<dev/real/real.json>  GRAYLING_LLAMA_SERVER=<llama-server>  GRAYLING_REAL_N=300  npm test
// It starts the host in GRAYLING_REAL_HOME (never the real data folder), asks the first N requests of real.json one after another, and
// prints the differences from the Python's answers and the time of a request as this client sees it.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, it, after } from 'node:test';
import { connect, type Grayling } from '../src/node/index.js';
import { sleep } from './fake-host.js';

const { GRAYLING_TEST_PROGRAM: PROGRAM, GRAYLING_REAL_HOME: HOME, GRAYLING_REAL_JSON: JSON_FILE } = process.env;
const skip = !PROGRAM || !HOME || !JSON_FILE ? 'GRAYLING_TEST_PROGRAM, GRAYLING_REAL_HOME and GRAYLING_REAL_JSON are not all set' : process.platform === 'win32' ? 'Unix' : false;

let g: Grayling | undefined;
after(async () => {
  const pid = g?.host?.pid;
  const llama = (await g?.info().catch(() => undefined))?.llamaPid;
  await g?.close();
  for (const p of [llama, pid]) {
    try {
      if (p) process.kill(p, 'SIGKILL');
    } catch {
      // gone
    }
  }
});

const pct = (v: number[], q: number) => [...v].sort((a, b) => a - b)[Math.min(v.length - 1, Math.floor(v.length * q))];

describe('the real models through the Node client', { skip }, () => {
  it('give the Python’s words (n requests), and say how long they took', { timeout: 600_000 }, async () => {
    assert.ok(HOME!.startsWith('/tmp/'), 'GRAYLING_REAL_HOME must be a folder in /tmp');
    const real = JSON.parse(readFileSync(JSON_FILE!, 'utf8')) as {
      requests: Record<string, unknown>[];
      session: { id: string; texts: string[]; own: boolean[] };
      runs: { name: string; word_conf: string; answers: Record<string, any>[] }[];
    };
    const n = Number(process.env.GRAYLING_REAL_N ?? 300);
    const want = real.runs.find((r) => r.name === 'both' && r.word_conf === 'marg')!.answers;
    g = await connect({ home: HOME, program: PROGRAM, client: 'node-real-models', env: { ...process.env, HF_ENDPOINT: 'http://127.0.0.1:9' }, timeouts: { start: 30_000, wait: 20_000 } });
    // Set up (linked, nothing downloaded), the engine loaded, the language model up.
    await g.warm();
    const t0 = Date.now();
    for (;;) {
      const s = await g.state();
      assert.notEqual(s.status.state, 'failed', s.status.detail);
      if (s.status.llm.state === 'ready') break;
      assert.ok(Date.now() - t0 < 240_000, 'the language model did not come up');
      await sleep(200);
    }
    console.error(`ready: language model up ${((Date.now() - t0) / 1000).toFixed(1)} s after the first warm`);
    await g.session(real.session.id, real.session.texts, real.session.own);
    const times: number[] = [];
    let differ = 0;
    let wordDiffer = 0;
    let none = 0;
    for (let i = 0; i < n; i++) {
      const t = performance.now();
      const r = await g.suggestRaw(real.requests[i] as never);
      times.push(performance.now() - t);
      if (!r.response) {
        none++;
        console.error(`  #${i}: no answer: ${r.why}`);
        continue;
      }
      const a = r.response;
      const w = want[i];
      const bad: string[] = [];
      if (a.word !== w.word) bad.push(`word ${w.word} / ${a.word}`);
      if (a.next !== w.next) bad.push(`next ${w.next} / ${a.next}`);
      if (a.show !== w.show || a.showNext !== w.show_next) bad.push('show');
      if (a.plan !== w.plan) bad.push(`plan ${w.plan} / ${a.plan}`);
      if ((a.lang ?? null) !== (w.lang ?? null)) bad.push('lang');
      if (Math.abs(a.conf - w.conf) > 5e-3) bad.push(`conf ${w.conf} / ${a.conf}`);
      if (JSON.stringify(a.fix && [a.fix.back, a.fix.typed, a.fix.word]) !== JSON.stringify(w.fix && [w.fix.back, w.fix.typed, w.fix.word])) bad.push('fix');
      if (bad.length) {
        differ++;
        wordDiffer += bad.some((b) => /^(word|next|fix)/.test(b)) ? 1 : 0;
        console.error(`  #${i} ${JSON.stringify(real.requests[i].text)}: ${bad.join('; ')}`);
      }
    }
    const info = await g.info();
    console.error(`${times.length} requests: ${differ} differ in some field, ${wordDiffer} in a word, ${none} unanswered; this client saw p50 ${pct(times, 0.5).toFixed(1)} ms, p90 ${pct(times, 0.9).toFixed(1)} ms`);
    console.error(`host pid ${info.pid}, ${info.workerMb} MB resident; llama-server pid ${info.llamaPid}`);
    assert.equal(none, 0);
    assert.equal(wordDiffer, 0);
  });
});
