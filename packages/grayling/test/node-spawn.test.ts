// grayling/node starting the program: against a stand-in program (a script that makes a fake host), on Unix.
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { after, afterEach, describe, it } from 'node:test';
import { connect, GraylingError, type ConnectOptions, type Grayling } from '../src/node/index.js';
import { FakeHost, sleep, waitFor, type Frame } from './fake-host.js';

const skip = process.platform === 'win32' && 'the stand-in program is a shell script';
const FAST = { wait: 300, backoffMin: 20, backoffMax: 100, request: 3000, hello: 1000, start: 5000, replace: 3000 };

const homes: string[] = [];
const clients: Grayling[] = [];
const hosts: FakeHost[] = [];

function program(): string {
  const d = mkdtempSync(join(tmpdir(), 'gs-'));
  homes.push(d);
  const file = join(d, 'grayling');
  writeFileSync(file, `#!/bin/sh\nexec "${process.execPath}" "${fileURLToPath(new URL('./fake-program.js', import.meta.url))}" "$@"\n`);
  chmodSync(file, 0o755);
  return file;
}
const newHome = () => {
  const h = mkdtempSync(join(tmpdir(), 'gh-'));
  homes.push(h);
  return h;
};
const started = (home: string) => readdirSync(home).filter((n) => /^started-\d+\.json$/.test(n)).map((n) => JSON.parse(readFileSync(join(home, n), 'utf8')) as { argv: string[]; env: string[]; pid: number });
const framesOf = (home: string, pid: number): Frame[] => {
  const f = join(home, `frames-${pid}.jsonl`);
  return existsSync(f) ? readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)) : [];
};

afterEach(async () => {
  for (const g of clients.splice(0)) await g.close();
  for (const h of hosts.splice(0)) await h.stop().catch(() => {});
  // Every host the programs started, by pid, with SIGKILL (a program started from here may ignore SIGTERM).
  for (const h of homes) {
    if (!existsSync(h)) continue;
    for (const s of started(h)) {
      try {
        process.kill(s.pid, 'SIGKILL');
      } catch {
        // gone already
      }
    }
  }
});
after(() => homes.forEach((h) => rmSync(h, { recursive: true, force: true })));

async function conn(home: string, prog: string | null, o: ConnectOptions = {}) {
  const g = await connect({ home, program: prog, client: 'spawn-test', timeouts: FAST, ...o });
  clients.push(g);
  return g;
}

describe('starting the program', () => {
  it('no host: it starts `serve` detached with a short environment, and connects to it', { skip }, async () => {
    process.env.SECRET_TOKEN = 'do-not-pass-me';
    process.env.GRAYLING_FAKE = '';
    try {
      const home = newHome();
      const g = await conn(home, program());
      const [s] = started(home);
      assert.deepEqual(s.argv, ['serve']);
      assert.equal(g.host?.pid, s.pid);
      assert.notEqual(s.pid, process.pid);
      assert.ok(s.env.includes('PATH'));
      assert.ok(s.env.includes('GRAYLING_HOME'));
      assert.ok(!s.env.includes('SECRET_TOKEN'), 'the environment is short');
      assert.ok(!s.env.includes('NODE_OPTIONS'));
      if (process.platform === 'linux') {
        // Its own session: it is not ours to end with this process.
        const stat = readFileSync(`/proc/${s.pid}/stat`, 'utf8');
        const [, , pgrp, session] = stat.slice(stat.lastIndexOf(')') + 2).split(' ');
        assert.equal(Number(pgrp), s.pid);
        assert.equal(Number(session), s.pid);
      }
      // A second client finds it running and does not start another.
      const g2 = await conn(home, program());
      assert.equal(g2.host?.pid, s.pid);
      assert.equal(started(home).length, 1);
    } finally {
      delete process.env.SECRET_TOKEN;
    }
  });

  it('two clients at the same moment get one host (the second program ends at once, as the real one does)', { skip }, async () => {
    const home = newHome();
    const prog = program();
    const [a, b, c] = await Promise.all([conn(home, prog), conn(home, prog), conn(home, prog)]);
    assert.equal(a.host?.pid, b.host?.pid);
    assert.equal(b.host?.pid, c.host?.pid);
    // (More than one program may have been started; one host runs.)
    assert.ok(started(home).some((s) => s.pid === a.host?.pid));
  });

  it('start: false never starts one', { skip }, async () => {
    const home = newHome();
    await assert.rejects(connect({ home, start: false, program: program(), timeouts: FAST }), (e: GraylingError) => e.code === 'not-running');
    await sleep(100);
    assert.equal(started(home).length, 0);
  });

  it('a program that ends with an error is an error at once, with its exit code', { skip }, async () => {
    const home = newHome();
    const t = Date.now();
    await assert.rejects(conn(home, program(), { env: { ...process.env, GRAYLING_FAKE: 'exit1' } }), (e: GraylingError) => e.code === 'start-failed' && /exit 1/.test(e.message));
    assert.ok(Date.now() - t < 2000);
  });

  it('a program that cannot be run is an error that says which', { skip }, async () => {
    const home = newHome();
    await assert.rejects(conn(home, '/nonexistent/grayling'), (e: GraylingError) => e.code === 'start-failed' && /nonexistent/.test(e.message));
  });

  it('a program that ends with 0 (another holds the lock) is waited past: it is started again, and the host that comes is used', { skip }, async () => {
    const home = newHome();
    // The first program ends with 0 at once; the one started again after 0.5 s is told to serve, late.
    const prog = program();
    const g = await conn(home, prog, { env: { ...process.env, GRAYLING_FAKE: 'late' }, timeouts: { ...FAST, start: 8000 } });
    assert.ok(g.host);
    // A program that never brings a host is an error after the time given.
    const home2 = newHome();
    const t = Date.now();
    await assert.rejects(conn(home2, prog, { env: { ...process.env, GRAYLING_FAKE: 'exit0' }, timeouts: { ...FAST, start: 1200 } }), (e: GraylingError) => e.code === 'start-failed' && /did not answer in/.test(e.message));
    assert.ok(Date.now() - t >= 1100);
  });
});

describe('versions', () => {
  it('a client with a newer program asks the host to hand over, and starts its own; the others connect again by themselves', { skip }, async () => {
    const home = newHome();
    const old = await FakeHost.start(home, { engine: '0.1.0', replaceable: true, pid: 111 });
    hosts.push(old);
    // An older client on the old host, with things to put back.
    const a = await conn(home, null, { engine: '0.1.0', client: 'old-one' });
    await a.claim([{ exe: 'OldApp' }]);
    a.on('state', () => {});
    assert.equal(a.host?.engine, '0.1.0');

    const b = await conn(home, program(), { engine: '0.2.0', client: 'new-one', env: { ...process.env, GRAYLING_TEST_VERSION: '0.2.0' } });
    assert.equal(b.host?.engine, '0.2.0');
    assert.notEqual(b.host?.pid, 111);
    assert.deepEqual(old.frames('replace').map((f) => f.engine), ['0.2.0']);
    assert.equal(started(home).length, 1);

    // The older client was dropped, connected again to the new host (never starting a program: it has none) and put back what it had.
    await waitFor(() => a.host?.engine === '0.2.0', 5000, 'the old client to reconnect');
    assert.equal(a.host?.pid, b.host?.pid);
    const seen = framesOf(home, b.host!.pid);
    await waitFor(() => framesOf(home, b.host!.pid).some((f) => f.op === 'claim'), 3000, 'the claim put back');
    assert.deepEqual(framesOf(home, b.host!.pid).find((f) => f.op === 'claim')?.apps, [{ exe: 'OldApp' }]);
    assert.ok(framesOf(home, b.host!.pid).some((f) => f.op === 'watch' && f.events.includes('state')));
    void seen;
  });

  it('a host that is newer than the client’s program is used, and nothing is replaced', { skip }, async () => {
    const home = newHome();
    const host = await FakeHost.start(home, { engine: '0.3.0', replaceable: true });
    hosts.push(host);
    const g = await conn(home, program(), { engine: '0.2.0' });
    assert.equal(g.host?.engine, '0.3.0');
    assert.equal(host.frames('replace').length, 0);
    assert.equal(started(home).length, 0);
  });

  it('an equal version is used as it is; so is an older host that refuses to be replaced (busy), or that has no newer client (start: false)', { skip }, async () => {
    const home = newHome();
    const host = await FakeHost.start(home, { engine: '0.2.0' });
    hosts.push(host);
    await conn(home, program(), { engine: '0.2.0' });
    assert.equal(host.frames('replace').length, 0);

    host.handlers.set('replace', () => ({ error: { code: 'busy', message: 'started less than 10 s ago' } }));
    const g = await conn(home, program(), { engine: '0.5.0' });
    assert.equal(host.frames('replace').length, 1);
    assert.equal(g.host?.engine, '0.2.0');
    assert.equal(started(home).length, 0);

    const h = await conn(home, program(), { engine: '0.9.0', start: false });
    assert.equal(h.host?.engine, '0.2.0');
    assert.equal(host.frames('replace').length, 1);
  });

  it('the version of the program is asked of the program when it is not given', { skip }, async () => {
    const home = newHome();
    const host = await FakeHost.start(home, { engine: '0.2.0' });
    hosts.push(host);
    await conn(home, program(), { env: { ...process.env, GRAYLING_TEST_VERSION: '' } });
    // The stand-in says 0.1.0 when asked; that is the engine in hello.
    assert.equal(host.frames('hello')[0].engine, '0.1.0');
  });
});
