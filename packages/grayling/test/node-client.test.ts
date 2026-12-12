// grayling/node against a fake host written in JS: hello, every op, events, errors, a host that drops the connection or says
// nonsense, reconnecting, aborting, providing texts.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, afterEach, describe, it } from 'node:test';
import { connect, GraylingError, type ConnectOptions, type Grayling, type GraylingState, type TextCounts, type TextLine } from '../src/node/index.js';
import { FakeHost, counts, sleep, snakeState, waitFor } from './fake-host.js';

const homes: string[] = [];
const hosts: FakeHost[] = [];
const clients: Grayling[] = [];

const FAST = { wait: 300, backoffMin: 20, backoffMax: 100, request: 3000, hello: 1000, start: 1000, provideEvery: 150 };

async function setup(o: { host?: ConstructorParameters<typeof FakeHost>[1]; client?: ConnectOptions | false } = {}) {
  const home = mkdtempSync(join(tmpdir(), 'gn-'));
  homes.push(home);
  const host = await FakeHost.start(home, o.host);
  hosts.push(host);
  const g = o.client === false ? undefined : await connect({ home, program: null, client: 'tester', instance: 'i1', clientVersion: '9.9.9', timeouts: FAST, ...o.client });
  if (g) clients.push(g);
  return { home, host, g: g as Grayling };
}

afterEach(async () => {
  for (const g of clients.splice(0)) await g.close();
  for (const h of hosts.splice(0)) await h.stop().catch(() => {});
});
after(() => {
  for (const h of homes) rmSync(h, { recursive: true, force: true });
});

describe('connecting', () => {
  it('says hello with who it is, and tells who the host is', async () => {
    const { host, g } = await setup({ host: { engine: '0.3.0', pid: 4711 } });
    const hello = host.frames('hello')[0];
    assert.equal(hello.protocol, 1);
    assert.equal(hello.client, 'tester');
    assert.equal(hello.instance, 'i1');
    assert.equal(hello.version, '9.9.9');
    // No program here: the engine is this package's version.
    assert.match(hello.engine, /^\d+\.\d+\.\d+/);
    assert.deepEqual(g.host, { protocol: 1, engine: '0.3.0', pid: 4711 });
    assert.equal(g.connected, true);
    assert.equal(g.paths.data, g.paths.data);
  });

  it('refuses a name that is not a client name, before it connects', async () => {
    await assert.rejects(connect({ client: 'no spaces', program: null }), (e: GraylingError) => e.code === 'bad');
  });

  it('with no host, no program and start false: not-running; with start true but no program: no-program', async () => {
    const home = mkdtempSync(join(tmpdir(), 'gn-'));
    homes.push(home);
    await assert.rejects(connect({ home, start: false }), (e: GraylingError) => e.code === 'not-running');
    await assert.rejects(connect({ home, program: null }), (e: GraylingError) => e.code === 'no-program' && /installProgram/.test(e.message));
  });

  it('a protocol the host does not speak is a clear error, not a retry', async () => {
    const home = mkdtempSync(join(tmpdir(), 'gn-'));
    homes.push(home);
    hosts.push(await FakeHost.start(home, { protocols: [7, 8] }));
    const t = Date.now();
    await assert.rejects(connect({ home, program: null, timeouts: FAST }), (e: GraylingError) => {
      assert.equal(e.code, 'protocol');
      assert.deepEqual(e.protocols, [7, 8]);
      assert.match(e.message, /protocol/);
      assert.match(e.message, /Update/);
      return true;
    });
    assert.ok(Date.now() - t < 800);
  });

  it('a host that does not answer hello in time is an error', async () => {
    const home = mkdtempSync(join(tmpdir(), 'gn-'));
    homes.push(home);
    const host = await FakeHost.start(home);
    hosts.push(host);
    host.handlers.set('hello', () => 'ignore');
    // (hello is answered by the host's own code before handlers: use a raw server instead)
    await host.stop();
    const { createServer } = await import('node:net');
    const s = createServer(() => {});
    await new Promise<void>((r) => s.listen(host.socketPath, r));
    await assert.rejects(connect({ home, program: null, timeouts: { ...FAST, hello: 200 } }), (e: GraylingError) => e.code === 'timeout');
    s.close();
  });
});

describe('the ops, with names mapped both ways', () => {
  it('state: settings and status have the shape of SuggestStatus; language codes are not renamed', async () => {
    const { g } = await setup();
    const s = await g.state();
    assert.deepEqual(s.settings, { llm: 'auto', quant: 'q8', threads: 0, personalise: true, schedule: 'nightly', userWeight: 4, trainThreads: 0, trainGpu: true, mirror: '' });
    assert.equal(s.status.state, 'ready');
    assert.deepEqual(s.status.llm, { state: 'memory', freeMb: 100, totalMb: 4000, needMb: 8000 });
    assert.deepEqual(s.status.model, { kind: 'personal', trainedAt: 1700000000000, tokens: 12345, languages: { eng_Latn: 10, ell_Grek: 2 } });
    assert.equal(s.status.training.noGpu, 'no card');
    assert.deepEqual(s.status.training.progress, { done: 1, total: 4 });
    assert.deepEqual(s.status.stats, { requests: 3, p50Ms: 11, p90Ms: 30 });
    assert.equal(s.status.usage.total.typedThrough, 1);
    assert.equal(s.status.usage.week.fixKept, 3);
    assert.equal(s.status.usage.month?.fixKept, 4);
    assert.equal(s.status.usage.year?.fixKept, 5);
    assert.deepEqual(s.status.thresholds, { judged: 5, needed: 400, fitted: false });
    assert.equal(s.status.kept, 2);
    assert.equal(s.status.engine, '0.1.0');
  });

  it('warm gives the state', async () => {
    const { g, host } = await setup();
    assert.equal((await g.warm())?.status.state, 'ready');
    assert.equal(host.frames('warm').length, 1);
  });

  it('retry asks the host to try again now and gives the state', async () => {
    const { g, host } = await setup();
    assert.equal((await g.retry())?.status.state, 'ready');
    assert.equal(host.frames('retry').length, 1);
  });

  it('set sends snake_case and gives the new state', async () => {
    const { g, host } = await setup();
    const s = await g.set({ userWeight: 8, trainGpu: false });
    assert.deepEqual(host.frames('set')[0].settings, { user_weight: 8, train_gpu: false });
    assert.equal(s.settings.userWeight, 8);
    assert.equal(s.settings.trainGpu, false);
  });

  it('usage, resetUsage, keep, forgetKept, learn, session, claim, adopt, info', async () => {
    const { g, host } = await setup();
    const judged = { mix: { right: Array(40).fill(1), total: Array(40).fill(2) } };
    const u = await g.usage({ shown: 3, typedThrough: 2, midShown: 1 }, judged);
    assert.deepEqual(host.frames('usage')[0].counts, { shown: 3, typed_through: 2, mid_shown: 1 });
    assert.deepEqual(host.frames('usage')[0].judged, judged);
    assert.equal(u.usage.today.typedChars, 2);
    assert.deepEqual(u.thresholds, { judged: 5, needed: 400, fitted: false });
    await g.usage({ shown: 1 });
    assert.equal('judged' in host.frames('usage')[1], false);

    assert.equal((await g.resetUsage()).status.kept, 2);
    assert.equal(host.frames('usage.reset').length, 1);
    assert.equal(await g.keep('café'), 3);
    assert.equal(host.frames('keep')[0].word, 'café');
    await g.forgetKept();
    assert.equal(host.frames('kept.forget').length, 1);
    await g.learn('pause');
    assert.equal(host.frames('learn')[0].action, 'pause');

    await g.session('s1', ['a', 'b'], [true, false]);
    assert.deepEqual({ ...host.frames('session')[0], id: 0 }, { id: 0, op: 'session', session: 's1', texts: ['a', 'b'], own: [true, false] });
    await g.session('s2', ['c']);
    assert.equal('own' in host.frames('session')[1], false);

    await g.claim([{ bundle: 'com.hydor.app', exe: 'Hydor', wmClass: 'hydor' }]);
    assert.deepEqual(host.frames('claim')[0].apps, [{ bundle: 'com.hydor.app', exe: 'Hydor', wm_class: 'hydor' }]);

    const what = { usage: { since: 1, total: { typedThrough: 4 } }, kept: ['x'], venvGpu: '/v', models: ['/m'] };
    assert.deepEqual(await g.adopt(what), ['usage', 'kept']);
    const adopt = host.frames('adopt')[0];
    assert.equal(adopt.venv_gpu, '/v');
    assert.deepEqual(adopt.models, ['/m']);
    // What an earlier Hydor kept goes as it kept it (camelCase counts and all).
    assert.deepEqual(adopt.usage, { since: 1, total: { typedThrough: 4 } });

    const info = await g.info();
    assert.equal(info.workerMb, 50);
    assert.equal(info.llamaPid, 77);
    assert.equal(info.clients.length, 1);
    assert.equal(info.log.endsWith('host.log'), true);
  });

  it('stopHost asks the host to end and does not connect again', async () => {
    const { g, host } = await setup();
    await g.stopHost();
    assert.equal(host.frames('stop').length, 1);
    assert.equal(g.connected, false);
    await sleep(150);
    assert.equal(g.connected, false);
  });

  it('stopHost({ ifAlone }) leaves a host that another connection uses, and ends this client either way', async () => {
    const { home, host, g } = await setup();
    const other = await connect({ home, program: null, client: 'other', clientVersion: '9.9.9', timeouts: FAST });
    clients.push(other);
    assert.equal(await g.stopHost({ ifAlone: true }), false);
    assert.equal(host.frames('stop')[0].if_alone, true);
    assert.equal(g.connected, false);
    assert.equal(other.connected, true);
    await sleep(50);
    assert.equal(await other.stopHost({ ifAlone: true }), true);
  });

  it('an error of the host is a GraylingError with its code and message', async () => {
    const { g, host } = await setup();
    host.handlers.set('set', () => ({ error: { code: 'bad', message: 'threads: a whole number from 0 to 32' } }));
    await assert.rejects(g.set({ threads: 99 }), (e: GraylingError) => e instanceof GraylingError && e.code === 'bad' && e.message === 'threads: a whole number from 0 to 32');
    host.handlers.set('learn', () => ({ error: { code: 'cannot', message: 'learning is off' } }));
    await assert.rejects(g.learn('now'), (e: GraylingError) => e.code === 'cannot' && /off/.test(e.message));
    host.handlers.set('keep', () => ({ error: { code: 'op', message: 'not a request: keep' } }));
    await assert.rejects(g.keep('x'), (e: GraylingError) => e.code === 'op');
  });
});

describe('suggest', () => {
  it('sends the request in the host’s names, with the tab, and gives the response a text box takes', async () => {
    const { g, host } = await setup();
    const r = await g.suggest({ surface: 'chat', text: 'Hello wor', reply: 'r', prev: 'p', session: 's', after: ' x', apart: true, client: 'tab-1', typedWords: 50, contextWords: 80, next: true, cache: true, switch: false, words: false });
    assert.deepEqual(r, { word: 'ld', next: ' is', conf: 0.9, confNext: 0.6, show: true, showNext: true, plan: 'mix', lang: 'eng_Latn', model: 'base', ms: 12 });
    const f = host.frames('suggest')[0];
    assert.deepEqual({ ...f, id: 0 }, {
      id: 0, op: 'suggest', surface: 'chat', text: 'Hello wor', reply: 'r', prev: 'p', session: 's', after: ' x', apart: true, fix: true, precision: 0.2, next: true,
      cache: true, switch: false, words: false, typed_words: 50, context_words: 80, tab: 'tab-1',
    });
  });

  it('the tab can be given beside the request; fix and precision are the app’s to say', async () => {
    const { g, host } = await setup();
    await g.suggest({ surface: 'text', text: 'a', client: 'c1', fix: false, precision: 0.5, want: 'fix' }, { tab: 'other' });
    const f = host.frames('suggest')[0];
    assert.equal(f.tab, 'other');
    assert.equal(f.fix, false);
    assert.equal(f.precision, 0.5);
    assert.equal(f.want, 'fix');
    assert.equal('client' in f, false);
  });

  it('a request without next gets the next word; with next false it does not, whatever the host says', async () => {
    const { g } = await setup();
    assert.equal((await g.suggest({ surface: 'text', text: 'a' }))?.next, ' is');
    const r = await g.suggest({ surface: 'text', text: 'a', next: false });
    assert.equal(r?.next, '');
    assert.equal(r?.confNext, 0);
    assert.equal(r?.showNext, false);
  });

  it('why there was none: the host’s reasons, and ours', async () => {
    const { g, host } = await setup();
    for (const why of ['starting', 'dropped', 'memory', 'failed', 'off', 'elsewhere']) {
      host.handlers.set('suggest', () => ({ none: why }));
      assert.deepEqual(await g.suggestRaw({ surface: 'text', text: 'a' }), { response: null, why });
      assert.equal(await g.suggest({ surface: 'text', text: 'a' }), null);
    }
    const ac = new AbortController();
    ac.abort();
    assert.deepEqual(await g.suggestRaw({ surface: 'text', text: 'a' }, { signal: ac.signal }), { response: null, why: 'aborted' });
  });

  it('a fix that is not whole is left out; one that is comes with its fields', async () => {
    const { g, host } = await setup();
    const base = { word: '', next: '', conf: 0.1, conf_next: 0, theta: 0.5, show: false, show_next: false, plan: 'slm', ms: { total: 0, llm: 0, slm: 0 } };
    host.handlers.set('suggest', () => ({ ...base, fix: { back: 5, typed: 'teh', word: 'the', conf: 0.95, open: true } }));
    assert.deepEqual((await g.suggest({ surface: 'text', text: 'teh' }))?.fix, { back: 5, typed: 'teh', word: 'the', conf: 0.95, open: true });
    for (const bad of [{ back: -1, typed: 'a', word: 'b', conf: 0.5 }, { back: 1, typed: 'a', word: 'a', conf: 0.5 }, { back: 1, typed: 'a', word: 'b', conf: 2 }, { back: 1, typed: '', word: 'b', conf: 0.5 }, { back: 1, typed: 'a', word: 'x'.repeat(65), conf: 0.5 }]) {
      host.handlers.set('suggest', () => ({ ...base, fix: bad }));
      assert.equal((await g.suggest({ surface: 'text', text: 'teh' }))?.fix, undefined);
    }
  });

  it('closing the signal cancels the request on the host (target is its id) and the answer is nothing', async () => {
    const { g, host } = await setup();
    host.handlers.set('suggest', () => 'ignore');
    const ac = new AbortController();
    const p = g.suggestRaw({ surface: 'text', text: 'a' }, { signal: ac.signal });
    await waitFor(() => host.frames('suggest').length === 1, 2000, 'the suggest request');
    ac.abort();
    assert.deepEqual(await p, { response: null, why: 'aborted' });
    await waitFor(() => host.frames('cancel').length === 1, 2000, 'the cancel');
    assert.equal(host.frames('cancel')[0].target, host.frames('suggest')[0].id);
    // The answer that comes late is nobody's.
    host.handlers.delete('suggest');
    assert.equal((await g.suggest({ surface: 'text', text: 'b' }))?.word, 'ld');
  });

  it('a request nobody answers is nothing after the time given, and the host is told to cancel', async () => {
    const { g, host } = await setup({ client: { timeouts: { ...FAST, request: 150 } } });
    host.handlers.set('suggest', () => 'ignore');
    assert.deepEqual(await g.suggestRaw({ surface: 'text', text: 'a' }), { response: null, why: 'timeout' });
    await waitFor(() => host.frames('cancel').length === 1, 2000, 'the cancel');
  });
});

describe('events and watching', () => {
  it('state events go to whoever watches; the host is asked to watch only while someone does', async () => {
    const { g, host } = await setup();
    assert.equal(host.frames('watch').length, 0);
    const seen: GraylingState[] = [];
    const off = g.watch((s) => seen.push(s));
    await waitFor(() => host.frames('watch').length === 1, 2000, 'watch');
    assert.deepEqual(host.frames('watch')[0].events, ['state']);
    const st = snakeState('0.1.0');
    st.status.state = 'setting-up';
    st.status.detail = 'downloading';
    host.broadcast({ event: 'state', ...st });
    await waitFor(() => seen.length === 1, 2000, 'the state event');
    assert.equal(seen[0].status.state, 'setting-up');
    assert.equal(seen[0].status.detail, 'downloading');
    assert.equal(seen[0].status.model.languages?.eng_Latn, 10);
    off();
    await waitFor(() => host.frames('watch').length === 2, 2000, 'unwatch');
    assert.deepEqual(host.frames('watch')[1].events, []);
  });

  it('claims events are watched too, and carry the programs in camelCase', async () => {
    const { g, host } = await setup();
    const got: unknown[] = [];
    g.on('claims', (a) => got.push(a));
    await waitFor(() => host.frames('watch').length === 1, 2000, 'watch');
    assert.deepEqual(host.frames('watch')[0].events, ['claims']);
    host.broadcast({ event: 'claims', apps: [{ bundle: 'b', wm_class: 'w' }] });
    await waitFor(() => got.length === 1, 2000, 'the claims event');
    assert.deepEqual(got[0], [{ bundle: 'b', wmClass: 'w' }]);
  });

  it('a listener that throws does not stop the others', async () => {
    const { g, host } = await setup();
    let n = 0;
    g.on('state', () => {
      throw new Error('boom');
    });
    g.on('state', () => n++);
    await waitFor(() => host.frames('watch').length > 0, 2000, 'watch');
    host.broadcast({ event: 'state', ...snakeState('0.1.0') });
    await waitFor(() => n === 1, 2000, 'the second listener');
  });
});

describe('a host that says odd things', () => {
  it('lines that are not JSON, not objects, or answer nothing asked are ignored; answers still come', async () => {
    const { g, host } = await setup();
    host.handlers.set('state', (f, c) => {
      c.sendRaw('this is not json\n');
      c.sendRaw('[1,2,3]\n');
      c.sendRaw('"a string"\n');
      c.sendRaw('{"id": 9999, "ok": true}\n');
      c.sendRaw('{"nothing": 1}\n');
      c.sendRaw('\n\n');
      c.sendRaw('{"event": "nobody-knows-this", "x": 1}\n');
      return snakeState('0.1.0');
    });
    assert.equal((await g.state()).status.state, 'ready');
    assert.ok(g.garbage >= 3);
    assert.equal(g.connected, true);
  });

  it('an answer split over many writes, and two answers in one write, both come out right', async () => {
    const { g, host } = await setup();
    host.handlers.set('state', async (f, c) => {
      const line = JSON.stringify({ id: f.id, ...snakeState('0.1.0') }) + '\n';
      for (let i = 0; i < line.length; i += 7) {
        c.sendRaw(line.slice(i, i + 7));
        await sleep(0);
      }
      return 'ignore';
    });
    host.handlers.set('keep', (f, c) => {
      c.sendRaw(JSON.stringify({ id: f.id, kept: 1 }) + '\n' + JSON.stringify({ event: 'claims', apps: [] }) + '\n');
      return 'ignore';
    });
    assert.equal((await g.state()).status.state, 'ready');
    assert.equal(await g.keep('x'), 1);
    // A multi-byte character cut in two by the chunks reads whole.
    host.handlers.set('state', (f, c) => {
      const line = Buffer.from(JSON.stringify({ id: f.id, ...snakeState('0.1.0'), settings: { llm: 'auto' }, extra: 'ελληνικά' }) + '\n');
      const cut = line.indexOf(Buffer.from('ελλ')) + 1;
      c.sendRaw(line.subarray(0, cut));
      setTimeout(() => c.sendRaw(line.subarray(cut)), 20);
      return 'ignore';
    });
    assert.equal((await g.state()).status.state, 'ready');
  });

  it('a big line (a few MB) is fine; one over 8 MB ends the connection, and it connects again', async () => {
    const { g, host } = await setup();
    host.handlers.set('state', () => {
      const s = snakeState('0.1.0');
      (s.status.model as any).languages = Object.fromEntries(Array.from({ length: 60_000 }, (_, i) => [`l${i}_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx`, i]));
      return s;
    });
    const s = await g.state();
    assert.equal(Object.keys(s.status.model.languages ?? {}).length, 60_000);
    assert.equal(s.status.model.languages?.['l5_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'], 5);

    host.handlers.set('state', (f, c) => {
      // Over 8 MB and no line feed in it.
      c.sendRaw(Buffer.alloc(9 * 1024 * 1024, 0x61));
      return 'ignore';
    });
    const dropped = new Promise<string>((r) => g.on('disconnect', (d) => r(d.reason)));
    const asked = g.state();
    assert.match(await dropped, /longer than the protocol allows/);
    // (The ask that was out is answered as the host being down: the last state, failed.)
    host.handlers.delete('state');
    const st = await asked;
    assert.ok(st.status.state === 'failed' || st.status.state === 'ready');
    await waitFor(() => g.connected, 3000, 'to connect again');
    assert.equal((await g.state()).status.state, 'ready');
  });

  it('a request over 8 MB is refused before it is sent', async () => {
    const { g, host } = await setup();
    await assert.rejects(g.session('s', ['x'.repeat(9 * 1024 * 1024)]), (e: GraylingError) => e.code === 'bad');
    assert.equal(host.frames('session').length, 0);
    assert.equal(g.connected, true);
  });

  it('the host that says `replaced` is waited for: the request is made again on the new connection', async () => {
    const { g, host } = await setup();
    let first = true;
    host.handlers.set('state', (f, c) => {
      if (!first) return snakeState('0.9.0');
      first = false;
      setTimeout(() => host.drop(), 30);
      return { error: { code: 'replaced', message: 'this host is being replaced' } };
    });
    const s = await g.state();
    assert.equal(s.status.engine, '0.9.0');
    assert.equal(host.frames('state').length, 2);
  });
});

describe('the connection drops', () => {
  it('a request that was out when the host dropped the connection is nothing (suggest) or an error; the client connects again by itself', async () => {
    const { g, host } = await setup();
    host.handlers.set('suggest', () => 'ignore');
    host.handlers.set('keep', () => 'ignore');
    const events: string[] = [];
    g.on('disconnect', () => events.push('disconnect'));
    g.on('connect', () => events.push('connect'));
    const s = g.suggestRaw({ surface: 'text', text: 'a' });
    const k = g.keep('word');
    await waitFor(() => host.frames('suggest').length === 1 && host.frames('keep').length === 1, 2000, 'both requests');
    host.drop();
    assert.deepEqual(await s, { response: null, why: 'unavailable' });
    await assert.rejects(k, (e: GraylingError) => e.code === 'closed');
    await waitFor(() => events.join() === 'disconnect,connect', 3000, 'disconnect then connect');
    host.handlers.clear();
    assert.equal((await g.suggest({ surface: 'text', text: 'b' }))?.word, 'ld');
    assert.equal(host.frames('hello').length, 2);
  });

  it('watch, claim and provide are put back, and the watcher is told the state that it may have missed', async () => {
    const { g, host } = await setup();
    const seen: string[] = [];
    g.on('state', (s) => seen.push(s.status.state));
    await g.claim([{ exe: 'Hydor' }]);
    await g.provide(async () => ({ user: 0, agent: 0, doc: 0, fresh: 0 }), 1234);
    await waitFor(() => host.frames('watch').length === 1 && host.frames('provide').length === 1, 2000, 'the first set-up');
    assert.deepEqual(host.frames('provide')[0], { id: host.frames('provide')[0].id, op: 'provide', on: true, typed_at: 1234 });
    const before = host.received.length;
    host.drop();
    await waitFor(() => host.received.slice(before).some((f) => f.op === 'provide'), 3000, 'the provide again');
    const again = host.received.slice(before);
    const ops = again.map((f) => f.op);
    assert.deepEqual(ops.slice(0, 4), ['hello', 'watch', 'claim', 'provide']);
    assert.deepEqual(again.find((f) => f.op === 'watch')?.events, ['state']);
    assert.deepEqual(again.find((f) => f.op === 'claim')?.apps, [{ exe: 'Hydor' }]);
    assert.deepEqual(again.find((f) => f.op === 'provide'), { id: again.find((f) => f.op === 'provide')!.id, op: 'provide', on: true, typed_at: 1234 });
    await waitFor(() => seen.length >= 1, 2000, 'a state after the reconnect');
  });

  it('asks made while the host is away wait up to the time given, then answer as nothing; the state is the last known, failed', async () => {
    const { g, host, home } = await setup();
    const last = await g.state();
    assert.equal(last.status.state, 'ready');
    await host.stop();
    await waitFor(() => !g.connected, 2000, 'to notice');
    let t = Date.now();
    assert.deepEqual(await g.suggestRaw({ surface: 'text', text: 'a' }), { response: null, why: 'unavailable' });
    const waited = Date.now() - t;
    assert.ok(waited >= 250 && waited < 900, `waited ${waited} ms`);
    assert.equal(await g.warm(), null);
    await g.session('s', ['x']);
    const down = await g.state();
    assert.equal(down.status.state, 'failed');
    assert.match(down.status.detail ?? '', /not reachable/);
    assert.deepEqual(down.settings, last.settings);
    await assert.rejects(g.set({ threads: 1 }), (e: GraylingError) => e.code === 'unavailable');
    await assert.rejects(g.info(), (e: GraylingError) => e.code === 'unavailable');
    // It comes back: the client connects by itself, and a request made while it was away is answered.
    const again = await FakeHost.start(home);
    hosts.push(again);
    await waitFor(() => g.connected, 3000, 'to connect again');
    assert.equal((await g.state()).status.state, 'ready');
    assert.equal(again.frames('hello').length, 1);
    t = Date.now();
  });

  it('a request made just before the host is back waits for it and is answered', async () => {
    const { g, host, home } = await setup();
    await host.stop();
    await waitFor(() => !g.connected, 2000, 'to notice');
    const p = g.suggest({ surface: 'text', text: 'a' });
    await sleep(80);
    const again = await FakeHost.start(home);
    hosts.push(again);
    assert.equal((await p)?.word, 'ld');
  });

  it('close() ends it: no reconnecting, and what waits is let go', async () => {
    const { g, host, home } = await setup();
    await host.stop();
    await waitFor(() => !g.connected, 2000, 'to notice');
    const waiting = g.suggestRaw({ surface: 'text', text: 'a' });
    await g.close();
    assert.deepEqual(await waiting, { response: null, why: 'unavailable' });
    const again = await FakeHost.start(home);
    hosts.push(again);
    await sleep(250);
    assert.equal(again.frames('hello').length, 0);
    assert.equal(g.connected, false);
  });
});

describe('providing texts', () => {
  const texts = async (host: FakeHost, file: string, ref = 'r1') => {
    writeFileSync(file, '', { mode: 0o600 });
    host.broadcast({ event: 'texts', ref, file, since: 100, until: 900, fresh_since: 500 });
  };

  it('returned lines are written as JSON lines and counted; the host gets the counts', async () => {
    const { g, host, home } = await setup();
    let job: any;
    await g.provide((j) => {
      job = j;
      const lines: TextLine[] = [
        { kind: 'user', text: 'hello', ts: 600, session: 's', reply: 'Shall I fix it?' },
        { kind: 'user', text: 'old', ts: 200 },
        { kind: 'agent', text: 'hi there', ts: 700, reply: 'x' },
        { kind: 'doc', text: 'ünï', ts: 300 },
      ];
      return lines;
    });
    const file = join(home, 'texts.jsonl');
    await texts(host, file);
    await waitFor(() => host.frames('texts').length === 1, 3000, 'the texts reply');
    assert.deepEqual({ file: job.file, since: job.since, until: job.until, freshSince: job.freshSince, aborted: job.signal.aborted }, { file, since: 100, until: 900, freshSince: 500, aborted: false });
    const r = host.frames('texts')[0];
    assert.deepEqual({ ref: r.ref, user: r.user, agent: r.agent, doc: r.doc, fresh: r.fresh }, { ref: 'r1', user: 2, agent: 1, doc: 1, fresh: 1 });
    const written = readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l));
    assert.equal(written.length, 4);
    assert.deepEqual(written[0], { kind: 'user', text: 'hello', ts: 600, session: 's', reply: 'Shall I fix it?' }); // the reply a user line answered is handed over as it is
    assert.equal('reply' in written[1], false); // and a line without one has none
    assert.equal(written[3].text, 'ünï');
    // The file stays private.
    if (process.platform !== 'win32') assert.equal(statSync(file).mode & 0o777, 0o600); // Windows has no such modes (the folder's access rules keep it private)
  });

  it('an async iterable of lines works too; a provider that writes the file itself returns the counts', async () => {
    const { g, host, home } = await setup();
    await g.provide(async function* () {
      yield { kind: 'user', text: 'a', ts: 1 } satisfies TextLine;
      yield { kind: 'doc', text: 'b', ts: 2 } satisfies TextLine;
    } as never);
    const file = join(home, 't2.jsonl');
    await texts(host, file, 'r2');
    await waitFor(() => host.frames('texts').length === 1, 3000, 'reply');
    assert.equal(host.frames('texts')[0].user, 1);
    assert.equal(readFileSync(file, 'utf8').split('\n').length, 3);

    await g.provide((j) => {
      writeFileSync(j.file, '{"kind":"user","text":"mine","ts":1}\n');
      return { user: 1, agent: 0, doc: 0, fresh: 1 } satisfies TextCounts;
    });
    const f3 = join(home, 't3.jsonl');
    await texts(host, f3, 'r3');
    await waitFor(() => host.frames('texts').length === 2, 3000, 'reply 2');
    const r = host.frames('texts')[1];
    assert.deepEqual({ ref: r.ref, user: r.user, fresh: r.fresh }, { ref: 'r3', user: 1, fresh: 1 });
    assert.equal(readFileSync(f3, 'utf8'), '{"kind":"user","text":"mine","ts":1}\n');
  });

  it('a provider that throws, or gives a bad line, or gives nothing: the host is told with `error`', async () => {
    const { g, host, home } = await setup();
    await g.provide(() => {
      throw new Error('the notes folder is gone');
    });
    await texts(host, join(home, 'e1'), 'e1');
    await waitFor(() => host.frames('texts').length === 1, 3000, 'reply');
    assert.deepEqual({ ref: host.frames('texts')[0].ref, error: host.frames('texts')[0].error }, { ref: 'e1', error: 'the notes folder is gone' });
    await g.provide(() => [{ kind: 'bot', text: 'x', ts: 1 } as unknown as TextLine]);
    await texts(host, join(home, 'e2'), 'e2');
    await waitFor(() => host.frames('texts').length === 2, 3000, 'reply 2');
    assert.match(host.frames('texts')[1].error, /kind/);
    await g.provide((() => undefined) as never);
    await texts(host, join(home, 'e3'), 'e3');
    await waitFor(() => host.frames('texts').length === 3, 3000, 'reply 3');
    assert.match(host.frames('texts')[2].error, /neither/);
  });

  it('after provide(null) the host is told, and a texts event is answered with an error', async () => {
    const { g, host, home } = await setup();
    await g.provide(() => ({ user: 0, agent: 0, doc: 0, fresh: 0 }));
    await g.provide(null);
    assert.deepEqual(host.frames('provide').map((f) => f.on), [true, false]);
    await texts(host, join(home, 'n'), 'n1');
    await waitFor(() => host.frames('texts').length === 1, 3000, 'reply');
    assert.equal(typeof host.frames('texts')[0].error, 'string');
  });

  it('"the person typed" is sent at most once in the time given (a minute): the latest moment goes out at the end of it', async () => {
    const { g, host } = await setup();
    const fn = () => ({ user: 0, agent: 0, doc: 0, fresh: 0 });
    await g.provide(fn, 1);
    assert.equal(host.frames('provide').length, 1);
    await g.provide(fn, 2);
    await g.provide(fn, 3);
    await sleep(40);
    assert.equal(host.frames('provide').length, 1);
    await waitFor(() => host.frames('provide').length === 2, 2000, 'the second provide');
    assert.equal(host.frames('provide')[1].typed_at, 3);
    // The same moment again says nothing new.
    await sleep(200);
    await g.provide(fn, 3);
    assert.equal(host.frames('provide').length, 2);
  });
});

describe('the app’s settings and the host’s', () => {
  it('suggestState puts the host’s settings over the app’s own, and says off while the app has it off', async () => {
    const { suggestState, GRAYLING_SETTING_KEYS } = await import('../src/node/index.js');
    const { SUGGEST_DEFAULTS } = await import('../src/index.js');
    const { g } = await setup();
    const host = await g.state();
    const s = suggestState({ ...host, settings: { ...host.settings, userWeight: 9 } }, { ...SUGGEST_DEFAULTS, precision: 0.4 });
    assert.equal(s.settings.userWeight, 9);
    assert.equal(s.settings.precision, 0.4);
    assert.equal(s.status.state, 'ready');
    assert.equal('engine' in s.status, false);
    assert.equal(suggestState(host, { ...SUGGEST_DEFAULTS, enabled: false }).status.state, 'off');
    for (const k of GRAYLING_SETTING_KEYS) assert.ok(k in SUGGEST_DEFAULTS, k);
  });
});

// (counts is used by the fake host's state)
void counts;
