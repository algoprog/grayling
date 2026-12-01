// Clients of one person and one data folder whose environments differ (the Rust twin: crates/grayling-host/tests/environments.rs). On
// Linux the socket is in $XDG_RUNTIME_DIR/grayling when that is set and in <data>/run when it is not, so a host started by a service (no
// XDG_RUNTIME_DIR) and a client started from a terminal (which has one) compute different sockets. The host says where it listens in
// engine.json, and the client goes there when the socket it computed does not answer. The data folder comes from HOME here, not from
// GRAYLING_HOME, which fixes the socket too and would hide the difference. Needs GRAYLING_TEST_PROGRAM (the built program).
import assert from 'node:assert/strict';
import { spawn, type ChildProcess } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, describe, it } from 'node:test';
import { connect, paths, type Grayling } from '../src/node/index.js';
import { announcedSocket } from '../src/node/paths.js';
import { waitFor } from './fake-host.js';

const PROGRAM = process.env.GRAYLING_TEST_PROGRAM;
const skip = !PROGRAM ? 'GRAYLING_TEST_PROGRAM is not set' : process.platform !== 'linux' ? 'the socket depends on XDG_RUNTIME_DIR on Linux only' : false;

const scratches: string[] = [];
const children: ChildProcess[] = [];
after(() => {
  for (const c of children) c.kill('SIGKILL');
  for (const s of scratches) rmSync(s, { recursive: true, force: true });
});

/** A process's environment: the home folder (so the data folder), and the runtime folder (undefined: not set). */
const envOf = (home: string, runtime: string | undefined): NodeJS.ProcessEnv => ({
  PATH: process.env.PATH,
  HOME: home,
  GRAYLING_FAKE: '1',
  XDG_CACHE_HOME: join(home, 'no-cache'),
  HF_ENDPOINT: 'http://127.0.0.1:9',
  ...(runtime ? { XDG_RUNTIME_DIR: runtime } : {}),
});

/** The `grayling serve` processes that have this entry (NAME=value) in their environment (read from /proc). */
function hostsWith(entry: string): number[] {
  const out: number[] = [];
  for (const name of readdirSync('/proc')) {
    if (!/^\d+$/.test(name)) continue;
    try {
      const cmd = readFileSync(`/proc/${name}/cmdline`, 'utf8').replace(/\0/g, ' ');
      if (!cmd.includes('grayling') || !cmd.includes(' serve')) continue;
      const stat = readFileSync(`/proc/${name}/stat`, 'utf8');
      if (stat.slice(stat.lastIndexOf(') ') + 2).startsWith('Z')) continue;
      if (readFileSync(`/proc/${name}/environ`, 'utf8').split('\0').includes(entry)) out.push(Number(name));
    } catch {
      // gone, or not ours
    }
  }
  return out;
}

async function scenario(hostRuntime: string | undefined, clientRuntime: string | undefined, options: { start: boolean }): Promise<void> {
  const scratch = mkdtempSync(join(tmpdir(), 'gr-env-'));
  scratches.push(scratch);
  const home = join(scratch, 'home');
  mkdirSync(home);
  const runtime = (name: string | undefined) => {
    if (!name) return undefined;
    const d = join(scratch, name);
    mkdirSync(d, { recursive: true });
    chmodSync(d, 0o700);
    return d;
  };
  const hostEnv = envOf(home, runtime(hostRuntime));
  const clientEnv = envOf(home, runtime(clientRuntime));
  assert.notDeepEqual(paths({ env: hostEnv }).socket, paths({ env: clientEnv }).socket, 'the test needs two different sockets');

  const host = spawn(PROGRAM!, ['serve'], { env: hostEnv, stdio: 'ignore' });
  children.push(host);
  await waitFor(() => existsInfo(paths({ env: hostEnv }).info), 10_000, 'the host to come up');

  let g: Grayling | undefined;
  try {
    g = await connect({ program: PROGRAM!, env: clientEnv, client: 'env-test', start: options.start, timeouts: { start: 6000, wait: 8000 } });
    assert.equal(g.host?.pid, host.pid, 'the client is connected to the host that runs');
    let word: string | undefined;
    for (let i = 0; i < 200 && !word; i++) {
      const r = await g.suggestRaw({ surface: 'text', text: 'Thanks, tha' });
      word = r.response?.word;
      if (!word) await new Promise((x) => setTimeout(x, 25));
    }
    assert.equal(word, 'nks');
  } finally {
    await g?.close();
  }
  // One host ran all along: none was added by the client.
  await new Promise((x) => setTimeout(x, 300));
  assert.deepEqual(hostsWith(`HOME=${home}`), [host.pid]);
  host.kill('SIGKILL');
}

function existsInfo(file: string): boolean {
  try {
    return JSON.parse(readFileSync(file, 'utf8')).pid > 0;
  } catch {
    return false;
  }
}

describe('a client whose environment differs from the host starter', { skip }, () => {
  it('finds a host started by a service (no XDG_RUNTIME_DIR) from a terminal (one)', async () => {
    await scenario(undefined, 'run-terminal', { start: true });
  });
  it('finds a host started from a terminal from a service, and from another session', async () => {
    await scenario('run-terminal', undefined, { start: true });
    await scenario('run-terminal', 'run-other', { start: true });
  });
  it('finds it too when it may not start one', async () => {
    await scenario(undefined, 'run-terminal', { start: false });
  });
});

describe('engine.json', { skip: process.platform === 'win32' ? 'Unix sockets' : false }, () => {
  it('names a socket only when it is a socket of this person and another than the computed one', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'gr-info-'));
    scratches.push(dir);
    const p = paths({ env: { HOME: '/h', GRAYLING_HOME: join(dir, 'data') } });
    mkdirSync(join(dir, 'data'));
    const net = await import('node:net');
    const sock = join(dir, 'a.sock');
    const server = net.createServer().listen(sock);
    await new Promise((r) => server.once('listening', r));
    try {
      const said = (text: string) => {
        writeFileSync(p.info, text);
        return announcedSocket(p, 'linux');
      };
      assert.deepEqual(said(JSON.stringify({ pid: 1, socket: sock })), { kind: 'unix', path: sock });
      assert.equal(said(JSON.stringify({ socket: p.socket.kind === 'unix' ? p.socket.path : '' })), undefined, 'the computed one is no news');
      for (const bad of ['', '{', '[]', '{"socket":3}', '{"socket":"a.sock"}', '{"socket":"/nonexistent/x.sock"}', '{"socket":"/etc/passwd"}', `{"socket":"${sock}\\u0000x"}`]) {
        assert.equal(said(bad), undefined, bad);
      }
      rmSync(p.info);
      assert.equal(announcedSocket(p, 'linux'), undefined);
      // Windows: one of Grayling's pipes only.
      writeFileSync(p.info, JSON.stringify({ socket: '\\\\.\\pipe\\grayling-0123456789abcdef' }));
      assert.deepEqual(announcedSocket(p, 'windows'), { kind: 'pipe', name: '\\\\.\\pipe\\grayling-0123456789abcdef' });
      writeFileSync(p.info, JSON.stringify({ socket: '\\\\.\\pipe\\other' }));
      assert.equal(announcedSocket(p, 'windows'), undefined);
    } finally {
      server.close();
    }
  });
});
