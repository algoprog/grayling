// connect({ install }): no program of its own. With an engine running it connects at once and gets the program in the background,
// so that it can start one when that engine ends; with none it gets the program first. Against a stand-in release server and the
// stand-in program (test/fake-program.ts), on Unix.
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { after, afterEach, describe, it } from 'node:test';
import { connect, type Grayling, type InstallProgress, type ProgramManifest } from '../src/node/index.js';
import { packageVersion } from '../src/node/version.js';
import { sha256, tarGz } from './archives.js';
import { FakeHost, waitFor } from './fake-host.js';

const skip = process.platform === 'win32' && 'the stand-in program is a shell script';
const FAST = { wait: 300, backoffMin: 20, backoffMax: 100, request: 3000, hello: 1000, start: 5000, replace: 3000 };
const T = 'x86_64-unknown-linux-gnu';
const version = packageVersion();

const homes: string[] = [];
const clients: Grayling[] = [];
const hosts: FakeHost[] = [];
const servers: Server[] = [];
const home = () => {
  const h = mkdtempSync(join(tmpdir(), 'gi-'));
  homes.push(h);
  return h;
};
const started = (h: string) => readdirSync(h).filter((n) => /^started-\d+\.json$/.test(n)).map((n) => JSON.parse(readFileSync(join(h, n), 'utf8')) as { pid: number });

afterEach(async () => {
  for (const g of clients.splice(0)) await g.close();
  for (const h of hosts.splice(0)) await h.stop().catch(() => {});
  for (const s of servers.splice(0)) {
    s.closeAllConnections();
    await new Promise((r) => s.close(r));
  }
  for (const h of homes) if (existsSync(h)) for (const s of started(h)) try { process.kill(s.pid, 'SIGKILL'); } catch { /* gone */ }
});
after(() => homes.forEach((h) => rmSync(h, { recursive: true, force: true })));

/** A release server whose program is a script that runs the stand-in program. */
async function release(ok = true) {
  const wrapper = `#!/bin/sh\nexec "${process.execPath}" "${fileURLToPath(new URL('./fake-program.js', import.meta.url))}" "$@"\n`;
  const archive = tarGz([{ name: `grayling-${version}-${T}/grayling`, data: Buffer.from(wrapper) }]);
  const file = `grayling-${version}-${T}.tar.gz`;
  let hits = 0;
  const s = createServer((req, res) => {
    hits++;
    if (!ok || req.url !== `/${file}`) {
      res.writeHead(404);
      return void res.end();
    }
    res.writeHead(200, { 'content-length': archive.length });
    res.end(archive);
  });
  servers.push(s);
  await new Promise<void>((r) => s.listen(0, '127.0.0.1', r));
  const manifest: ProgramManifest = { version, targets: { [T]: { file, size: archive.length, sha256: sha256(archive) } } };
  const progress: InstallProgress[] = [];
  const install = { baseUrl: `http://127.0.0.1:${(s.address() as AddressInfo).port}`, manifest, target: T as typeof T, progress: (p: InstallProgress) => progress.push(p) };
  return { install, progress, hits: () => hits };
}

async function conn(h: string, install: object) {
  const g = await connect({ home: h, client: 'install-test', timeouts: FAST, install: install as never, env: { ...process.env, GRAYLING_BIN: '', GRAYLING_FAKE: '' } });
  clients.push(g);
  return g;
}

describe('connect with install', () => {
  it('an engine runs: connected at once, the program comes in the background, and it starts an engine when that one ends', { skip }, async () => {
    const h = home();
    const host = await FakeHost.start(h);
    hosts.push(host);
    const r = await release();
    const g = await conn(h, r.install);
    assert.equal(g.connected, true);
    assert.equal(g.host?.pid, process.pid, 'the engine that ran is the one it connected to');
    await waitFor(() => g.hasProgram, 5000, 'the program');
    assert.ok(r.progress.some((p) => p.phase === 'download') && r.progress.some((p) => p.phase === 'unpack'), 'the download was told');
    assert.equal(g.programError, undefined);
    assert.deepEqual(started(h), [], 'nothing was started: an engine ran');
    // The engine ends: with its own program the client starts one.
    await host.stop();
    await waitFor(() => started(h).length === 1 && g.connected && g.host?.pid === started(h)[0].pid, 8000, 'an engine of its own');
  });

  it('no engine runs: the program first, then an engine of its own', { skip }, async () => {
    const h = home();
    const r = await release();
    const g = await conn(h, r.install);
    assert.equal(g.hasProgram, true);
    assert.equal(g.connected, true);
    assert.equal(started(h).length, 1);
    assert.equal(g.host?.pid, started(h)[0].pid);
  });

  it('a download that fails leaves a connected client as it is, and says why', { skip }, async () => {
    const h = home();
    hosts.push(await FakeHost.start(h));
    const r = await release(false);
    const g = await conn(h, r.install);
    await waitFor(() => !!g.programError, 5000, 'the error');
    assert.equal(g.connected, true);
    assert.equal(g.hasProgram, false);
    assert.match(String(g.programError), /404/);
  });

  it('with no engine and a download that fails, connecting fails with the reason', { skip }, async () => {
    const r = await release(false);
    await assert.rejects(conn(home(), r.install), /404/);
  });

  it('a program that is found is used and nothing is downloaded', { skip }, async () => {
    const h = home();
    const r = await release();
    const g = await connect({ home: h, client: 'install-test', timeouts: FAST, install: r.install as never, program: process.execPath, start: true, env: { ...process.env, GRAYLING_FAKE: 'exit1' } }).catch(() => null);
    if (g) clients.push(g);
    assert.equal(r.hits(), 0);
  });

  it('whoever watches the state is told at once when the engine goes (and the real one comes back with it)', { skip }, async () => {
    const h = home();
    const host = await FakeHost.start(h);
    hosts.push(host);
    const g = await connect({ home: h, program: null, client: 'install-test', timeouts: FAST });
    clients.push(g);
    const seen: string[] = [];
    g.on('state', (s) => seen.push(`${s.status.state}:${s.status.detail ?? ''}`));
    host.drop();
    await waitFor(() => seen.some((x) => /^failed:.*not reachable/.test(x)), 3000, 'the failed state');
    await waitFor(() => seen.some((x) => /^ready:/.test(x)), 5000, 'the host again');
  });
});
