// grayling/node against the real `grayling` program. Set GRAYLING_TEST_PROGRAM to the built program
// (cargo build -p grayling-host; GRAYLING_TEST_PROGRAM=target/debug/grayling); without it these are skipped.
import assert from 'node:assert/strict';
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { after, afterEach, describe, it } from 'node:test';
import { connect, GraylingError, paths, type ConnectOptions, type Grayling } from '../src/node/index.js';
import { sleep, waitFor } from './fake-host.js';

const PROGRAM = process.env.GRAYLING_TEST_PROGRAM;
const skip = !PROGRAM ? 'GRAYLING_TEST_PROGRAM is not set' : process.platform === 'win32' ? 'Unix sockets' : false;

const homes: string[] = [];
const pids = new Set<number>();
const clients: Grayling[] = [];
const children: ChildProcess[] = [];

const newHome = (prefix = 'gr-') => {
  const h = mkdtempSync(join(tmpdir(), prefix));
  homes.push(h);
  return h;
};
const hostPid = (home: string): number | undefined => {
  try {
    return (JSON.parse(readFileSync(join(home, 'engine.json'), 'utf8')) as { pid: number }).pid;
  } catch {
    return undefined;
  }
};
const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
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
  for (const c of children.splice(0)) c.kill('SIGKILL');
  // Every host that was started, by pid, with SIGKILL (a program started from here may ignore SIGTERM).
  for (const h of homes) {
    const p = hostPid(h);
    if (p) pids.add(p);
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

// A host started here must never download anything, nor take models from the person's own folders: the first suggestion starts a
// set-up, so it has nowhere to go (a closed port) and no cache of Hydor's to link from.
process.env.HF_ENDPOINT = 'http://127.0.0.1:9';
process.env.XDG_CACHE_HOME = mkdtempSync(join(tmpdir(), 'gr-cache-'));
after(() => rmSync(process.env.XDG_CACHE_HOME!, { recursive: true, force: true }));

const TIMINGS = 'replace_min_age=0';
const real = (home: string, o: ConnectOptions = {}): Promise<Grayling> =>
  connect({ home, program: PROGRAM, client: 'real-test', timeouts: { start: 20_000, wait: 8000 }, ...o }).then((g) => {
    clients.push(g);
    if (g.host) pids.add(g.host.pid);
    return g;
  });

describe('the real host', { skip }, () => {
  it('connects (starting it), and the socket Node computes is the one the host listens on', async () => {
    const home = newHome();
    const g = await real(home);
    assert.equal(g.host?.protocol, 1);
    assert.equal(g.host?.pid, hostPid(home));
    const info = JSON.parse(readFileSync(join(home, 'engine.json'), 'utf8')) as { socket: string; pid: number };
    const p = paths({ home });
    assert.equal(p.socket.kind === 'unix' && p.socket.path, info.socket);
    assert.equal((await g.info()).data, home);
  });

  it('a long data folder: the socket moves to /tmp by the digest, and Node names it as the host does', async () => {
    const base = mkdtempSync(join(tmpdir(), 'gr-'));
    homes.push(base);
    const home = join(base, 'x'.repeat(80));
    homes.push(home); // (its socket folder in /tmp is removed with it)
    const g = await real(home);
    const info = JSON.parse(readFileSync(join(home, 'engine.json'), 'utf8')) as { socket: string };
    assert.match(info.socket, /^\/tmp\/grayling-\d+-[0-9a-f]{12}\/engine\.sock$/);
    const p = paths({ home });
    assert.equal(p.socket.kind === 'unix' && p.socket.path, info.socket);
    assert.ok(g.connected);
  });

  it('the state, settings, counts and kept words, with the host’s own checks', async () => {
    const home = newHome();
    const g = await real(home);
    const s = await g.state();
    assert.deepEqual(Object.keys(s.settings).sort(), ['llm', 'mirror', 'personalise', 'quant', 'schedule', 'threads', 'trainGpu', 'trainThreads', 'userWeight']);
    assert.ok(['waiting', 'setting-up', 'starting', 'ready', 'failed', 'off'].includes(s.status.state));
    assert.equal(typeof s.status.engine, 'string');
    assert.equal((await g.set({ threads: 3, llm: 'off' })).settings.threads, 3);
    assert.equal((await g.state()).settings.llm, 'off');
    await assert.rejects(g.set({ threads: 99 }), (e: GraylingError) => e.code === 'bad' && /threads/.test(e.message));
    await assert.rejects(g.set({ nope: 1 } as never), (e: GraylingError) => e.code === 'bad' && /not a setting/.test(e.message));
    assert.equal((await g.set({ mirror: 'https://hf-mirror.com' })).settings.mirror, 'https://hf-mirror.com');
    await assert.rejects(g.set({ mirror: 'http://hf-mirror.com' }), (e: GraylingError) => e.code === 'bad' && /mirror/.test(e.message));
    assert.equal((await g.set({ mirror: '' })).settings.mirror, '');
    const u = await g.usage({ shown: 4, typedThrough: 2, midShown: 1 });
    assert.equal(u.usage.total.shown, 4);
    assert.equal(u.usage.today.typedThrough, 2);
    await assert.rejects(g.usage({ shown: 99999 }), (e: GraylingError) => e.code === 'bad');
    await assert.rejects(g.usage({ nope: 1 } as never), (e: GraylingError) => e.code === 'bad');
    assert.equal(await g.keep('café'), 1);
    assert.equal((await g.state()).status.kept, 1);
    assert.equal((await g.forgetKept()).status.kept, 0);
    assert.equal((await g.resetUsage()).status.usage.total.shown, 0);
    await g.claim([{ exe: 'Hydor', bundle: 'com.hydor.app' }]);
    const r = await g.suggestRaw({ surface: 'text', text: 'Hello wor' });
    assert.equal(r.response, null);
    assert.equal(typeof r.why, 'string');
  });

  it('watching: the state comes when it changes', async () => {
    const home = newHome();
    const g = await real(home);
    const seen: string[] = [];
    g.watch((s) => seen.push(String(s.settings.threads)));
    await sleep(100);
    await g.set({ threads: 5 });
    await waitFor(() => seen.includes('5'), 5000, 'the state event');
  });
});

describe('many at once, killed, replaced, idle', { skip }, () => {
  /** A Node process that connects when told, and says which host it got. */
  function child(home: string, instance: string, env: Record<string, string> = {}) {
    const c = spawn(process.execPath, [fileURLToPath(new URL('./real-child.js', import.meta.url)), instance], {
      env: { ...process.env, GRAYLING_HOME: home, GRAYLING_TEST_PROGRAM: PROGRAM!, ...env },
      stdio: ['pipe', 'pipe', 'inherit'],
    });
    children.push(c);
    const out = createInterface({ input: c.stdout! })[Symbol.asyncIterator]();
    return {
      go: () => c.stdin!.write('go\n'),
      said: async () => JSON.parse((await out.next()).value as string) as { pid?: number; engine?: string; error?: string },
      done: () => new Promise<void>((r) => (c.once('exit', () => r()), c.stdin!.write('done\n'))),
    };
  }

  it('two Node processes that connect at the same moment get one host (several rounds)', async () => {
    for (let round = 0; round < 6; round++) {
      const home = newHome();
      const a = child(home, 'a');
      const b = child(home, 'b');
      const c = child(home, 'c');
      a.go();
      b.go();
      c.go();
      const [x, y, z] = await Promise.all([a.said(), b.said(), c.said()]);
      for (const r of [x, y, z]) assert.equal(r.error, undefined, `round ${round}: ${r.error}`);
      assert.equal(x.pid, y.pid, `round ${round}`);
      assert.equal(y.pid, z.pid, `round ${round}`);
      pids.add(x.pid!);
      const g = await real(home, { start: false });
      assert.equal(g.host?.pid, x.pid);
      assert.equal((await g.info()).clients.length, 4);
      assert.deepEqual((await g.info()).clients.map((k) => k.instance).sort(), ['', 'a', 'b', 'c']);
      await Promise.all([a.done(), b.done(), c.done()]);
    }
  });

  it('kill -9 on the host: the client notices, starts it again, and puts back what it watched and claimed', async () => {
    const home = newHome();
    const g = await real(home);
    const first = g.host!.pid;
    const states: string[] = [];
    g.watch((s) => states.push(s.status.state));
    await g.claim([{ exe: 'Hydor' }]);
    const gone = new Promise<void>((r) => g.on('disconnect', () => r()));
    const back = new Promise<void>((r) => g.on('connect', () => r()));
    kill9(first);
    await gone;
    await back;
    assert.notEqual(g.host?.pid, first);
    assert.ok(!alive(first));
    pids.add(g.host!.pid);
    assert.equal((await g.state()).status.engine.length > 0, true);
    // The claim is the new host's: ask who is claiming through a second connection that watches claims.
    const other = await real(home, { start: false, client: 'other' });
    const claims = new Promise<unknown>((r) => other.on('claims', (a) => a.some((x) => x.exe === 'Hydor') && r(a)));
    await other.state();
    await Promise.race([claims, sleep(5000).then(() => Promise.reject(new Error('the claim was not put back')))]);
    await waitFor(() => states.length > 0, 5000, 'a state after the reconnect');
  });

  it('a host that was asked to stop (stop op) comes back for a client that still wants it', async () => {
    const home = newHome();
    const g = await real(home);
    const first = g.host!.pid;
    const back = new Promise<void>((r) => g.on('connect', () => r()));
    await (g as unknown as { call(op: string): Promise<unknown> }).call('stop');
    await back;
    assert.notEqual(g.host?.pid, first);
    pids.add(g.host!.pid);
  });

  it('a client with a newer program replaces the host; the older client connects again to the new one', async () => {
    const home = newHome();
    const old = await real(home, { env: { ...process.env, GRAYLING_TEST_VERSION: '0.1.0', GRAYLING_TEST_TIMINGS: TIMINGS } });
    const oldPid = old.host!.pid;
    assert.equal(old.host?.engine, '0.1.0');
    await old.claim([{ exe: 'OldApp' }]);
    const reconnected = new Promise<void>((r) => old.on('connect', () => r()));

    const fresh = await real(home, { client: 'newer', env: { ...process.env, GRAYLING_TEST_VERSION: '0.2.0', GRAYLING_TEST_TIMINGS: TIMINGS } });
    assert.equal(fresh.host?.engine, '0.2.0');
    assert.notEqual(fresh.host?.pid, oldPid);
    await reconnected;
    assert.equal(old.host?.engine, '0.2.0', 'the older client uses the newer host');
    assert.equal(old.host?.pid, fresh.host?.pid);
    await waitFor(() => !alive(oldPid), 6000, 'the old host to end');
    // Both are on the new host, and the older one’s claim was put back.
    assert.equal((await fresh.info()).clients.length, 2);
    const seen: unknown[] = [];
    fresh.on('claims', (a) => seen.push(a));
    await old.claim([{ exe: 'OldApp' }]);
    await waitFor(() => JSON.stringify(seen).includes('OldApp'), 5000, 'the claim in the new host');
  });

  it('a host that was only just started refuses to be replaced (busy), and the newer client uses it', async () => {
    const home = newHome();
    const old = await real(home, { env: { ...process.env, GRAYLING_TEST_VERSION: '0.1.0' } });
    const fresh = await real(home, { client: 'newer', env: { ...process.env, GRAYLING_TEST_VERSION: '0.2.0' } });
    assert.equal(fresh.host?.engine, '0.1.0');
    assert.equal(fresh.host?.pid, old.host?.pid);
  });

  it('the host ends by itself when no client has been connected for a while', async () => {
    const home = newHome();
    const g = await real(home, { env: { ...process.env, GRAYLING_TEST_TIMINGS: 'idle_exit=700' } });
    const pid = g.host!.pid;
    await sleep(1500);
    assert.ok(alive(pid), 'it stays while a client is connected');
    await g.close();
    await waitFor(() => !alive(pid), 8000, 'the host to end');
    assert.equal(existsSync(join(home, 'engine.json')), false);
  });
});
