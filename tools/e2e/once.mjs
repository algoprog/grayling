#!/usr/bin/env node
// Proof that Grayling never runs twice: one engine host per person and computer, whoever starts it, in any order, at the same time,
// and after any of it dies. Clients: the desktop app, grayling/node as Hydor calls it (client `hydor`, with its claims), the command
// line (`grayling suggest`, `grayling try`), the Python Client and `grayling http`. See docs/notes-once.md.
//
//   node tools/e2e/once.mjs --program <grayling> [--desktop <grayling-desktop>] [--python <python with grayling>]
//                           [--package <packages/grayling, built>] [--rounds 20] [--checks 1,2,3,4,5,6,7] [--out <folder for the log>]
//   (with the real models and the memory they take: tools/e2e/once-real.mjs; a box with a page and an input method: tools/e2e/once-ibus.mjs)
//
// Node 22 or newer, no packages. `GRAYLING_FAKE=1` and a scratch GRAYLING_HOME and XDG folders for everything it starts (the program is
// copied into the scratch folder, so that the processes of the test are told from any other `grayling serve` of the computer by their
// command line, not by a pid file). The desktop app needs a display and a session bus: on Linux run this under
// `xvfb-run -a dbus-run-session -- node tools/e2e/once.mjs …`. A client that is not there (no app, no Python package, no terminal) is
// left out with a notice. Exit code 0 when every check that ran passed.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { pathToFileURL } from 'node:url';

const WIN = process.platform === 'win32';
const MAC = process.platform === 'darwin';
const self = new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1');
const argv = process.argv.slice(2);
const opt = (k, d) => (argv.includes(`--${k}`) ? argv[argv.indexOf(`--${k}`) + 1] : d);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const exe = (n) => (WIN ? `${n}.exe` : n);

// ---- the child that is a grayling/node client, run as Hydor runs it ----------------------------------------------------------------

if (argv[0] === '--child-node') {
  const { connect } = await import(pathToFileURL(path.join(process.env.ONCE_PACKAGE, 'dist/node/index.js')).href);
  const say = (k, v) => console.log(JSON.stringify({ k, v: v ?? null }));
  // Exactly Hydor's call (server/suggest/service.ts): client hydor, no program given (GRAYLING_BIN finds it), install on, claims, state watched.
  const g = await connect({ client: 'hydor', instance: '', clientVersion: '0.125.0', env: process.env, install: { progress() {} } });
  await g.claim([{ bundle: 'com.hydor.app', exe: 'Hydor', wmClass: 'hydor' }]);
  g.on('state', (s) => say('state', { threads: s.settings.threads, state: s.status.state }));
  g.on('connect', (h) => say('connect', h.pid));
  say('ready', g.host.pid);
  readline.createInterface({ input: process.stdin }).on('line', async (line) => {
    if (line === 'suggest') say('suggest', (await g.suggest({ surface: 'text', text: 'Please thank', client: 'once' }))?.word ?? null);
    if (line === 'hello') say('hello', g.host?.pid ?? null);
  });
  await new Promise(() => {});
}

// ---- the report --------------------------------------------------------------------------------------------------------------------

const results = [];
const out = opt('out', '');
const logLines = [];
const log = (s) => {
  console.log(s);
  logLines.push(s);
};
function record(check, name, ok, detail = '') {
  results.push({ check, name, ok });
  log(`${ok ? 'PASS' : 'FAIL'}  ${check}  ${name}${detail ? `  (${detail})` : ''}`);
}
const skipped = [];
function skip(what, why) {
  skipped.push(what);
  log(`SKIP  ${what}: ${why}`);
}

// ---- processes ----------------------------------------------------------------------------------------------------------------------

function psAll() {
  // (A listing that failed is not an empty computer: Windows' PowerShell fails now and then under load. Tried again, then said.)
  let last;
  for (let i = 0; i < 4; i++) {
    try {
      return psOnce();
    } catch (e) {
      last = e;
    }
  }
  throw new Error(`the process list failed: ${last?.message}`);
}
function psOnce() {
  {
    if (WIN) {
      const o = execFileSync('powershell', ['-NoProfile', '-Command', 'Get-CimInstance Win32_Process | ForEach-Object { "$($_.ProcessId)`t$($_.ParentProcessId)`t$($_.CommandLine)" }'], { encoding: 'utf8', maxBuffer: 1 << 26 });
      return o.split(/\r?\n/).filter(Boolean).map((l) => {
        const [pid, ppid, ...c] = l.split('\t');
        return { pid: Number(pid), ppid: Number(ppid), cmd: (c.join('\t') || '').replace(/"/g, '') };
      });
    }
    const o = execFileSync('ps', ['-axo', 'pid=,ppid=,args='], { encoding: 'utf8', maxBuffer: 1 << 26 });
    return o.split('\n').filter(Boolean).map((l) => {
      const m = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(l);
      return m ? { pid: Number(m[1]), ppid: Number(m[2]), cmd: m[3] } : null;
    }).filter(Boolean);
  }
}
const norm = (s) => (WIN ? s.toLowerCase().replace(/\//g, '\\') : s);
/** The processes whose command line starts with the program `prog` (a path of the scratch folder) followed by `word`. */
function procsOf(prog, word) {
  const p = norm(prog);
  return psAll().filter((x) => {
    const c = norm(x.cmd);
    return c.startsWith(p) && (!word || new RegExp(`^\\s+(--?\\S+\\s+)*${word}(\\s|$)`).test(c.slice(p.length)));
  });
}
/** Ends a process outright (SIGKILL / TerminateProcess); `alone` leaves its children be (the host's llama-server must end by itself). */
function killPid(pid, alone = false) {
  try {
    if (WIN) spawnSync('taskkill', ['/PID', String(pid), '/F', ...(alone ? [] : ['/T'])], { stdio: 'ignore' });
    else process.kill(pid, 'SIGKILL');
  } catch {
    /* gone already */
  }
}
async function until(fn, ms, what, step = 50) {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out (${ms} ms) waiting for ${what}`);
    await sleep(step);
  }
}
/** `fn` is true for the whole of `ms` (sampled every 50 ms). */
async function holds(fn, ms, what) {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (!(await fn())) throw new Error(`${what} did not hold`);
    await sleep(50);
  }
}

// ---- the scratch computer ----------------------------------------------------------------------------------------------------------

const programSrc = path.resolve(opt('program', ''));
if (!opt('program') || !fs.existsSync(programSrc)) {
  console.error('usage: node tools/e2e/once.mjs --program <grayling> [--desktop …] [--python …] [--package …]  (see the top of the file)');
  process.exit(2);
}
const desktopSrc = opt('desktop') && fs.existsSync(opt('desktop')) ? path.resolve(opt('desktop')) : null;
const pythonBin = opt('python', '');
const pkgDir = opt('package') ? path.resolve(opt('package')) : path.resolve(path.dirname(self), '../../packages/grayling');
const rounds = Number(opt('rounds', '20'));
const checksWanted = new Set((opt('checks', '1,2,3,4,5,6,7') || '').split(',').map((s) => s.trim()));
const cleanups = [];

const roots = [];
/** A scratch computer: its own home, data, XDG folders and copies of the programs. `versions` makes copies for GRAYLING_TEST_VERSION. */
const TIMINGS = 'idle_exit=4000,replace_min_age=300,replace_deadline=3000,llama_poll=150,llama_gap=300,coalesce=50';
function computer(tag, extra = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), `gc-${tag}-`));
  roots.push(root);
  const bin = path.join(root, 'bin');
  fs.mkdirSync(bin, { recursive: true });
  const prog = path.join(bin, exe('grayling'));
  fs.copyFileSync(programSrc, prog);
  const llama = path.join(bin, exe('llama-server'));
  fs.copyFileSync(programSrc, llama);
  const gguf = path.join(root, 'fake.gguf');
  fs.writeFileSync(gguf, 'gguf');
  if (!WIN) {
    fs.chmodSync(prog, 0o755);
    fs.chmodSync(llama, 0o755);
  }
  let desktop = null;
  if (desktopSrc) {
    desktop = path.join(bin, exe('grayling-desktop'));
    fs.copyFileSync(desktopSrc, desktop);
    if (!WIN) fs.chmodSync(desktop, 0o755);
  }
  const h = path.join(root, 'h');
  const env = {};
  for (const [k, v] of Object.entries(process.env)) if (!/^(GRAYLING|XDG_|CUDA_)/.test(k) && !/^(APPIMAGE)$/.test(k)) env[k] = v;
  Object.assign(env, {
    GRAYLING_FAKE: '1',
    GRAYLING_HOME: path.join(root, 'home'),
    GRAYLING_BIN: prog,
    GRAYLING_PROGRAM: prog,
    GRAYLING_LLAMA_SERVER: llama,
    GRAYLING_GGUF: gguf,
    GRAYLING_TEST_TIMINGS: TIMINGS,
    CUDA_VISIBLE_DEVICES: '',
    NO_AT_BRIDGE: '1',
    ONCE_PACKAGE: pkgDir,
    ...extra,
  });
  if (WIN) Object.assign(env, { USERPROFILE: h, LOCALAPPDATA: path.join(h, 'Local'), APPDATA: path.join(h, 'Roaming') });
  else Object.assign(env, { HOME: h, XDG_DATA_HOME: path.join(h, 'data'), XDG_CONFIG_HOME: path.join(h, 'config'), XDG_CACHE_HOME: path.join(h, 'cache') });
  for (const d of [h, path.join(h, 'data'), path.join(h, 'config'), path.join(h, 'cache'), path.join(h, 'Local'), path.join(h, 'Roaming')]) fs.mkdirSync(d, { recursive: true });
  // The language model is on (the stand-in program is started as llama-server is), whatever this computer's memory says.
  fs.mkdirSync(env.GRAYLING_HOME, { recursive: true, mode: 0o700 });
  fs.writeFileSync(path.join(env.GRAYLING_HOME, 'settings.json'), JSON.stringify({ llm: 'on' }));
  const c = { root, bin, prog, llama, gguf, desktop, env, tag };
  c.hosts = () => procsOf(prog, 'serve');
  c.llamas = () => procsOf(llama, '');
  /** Runs the program with arguments; text out. */
  c.run = (args, o = {}) => spawnSync(prog, args, { env: { ...env, ...o.env }, encoding: 'utf8', timeout: o.timeout ?? 30_000, input: o.input });
  /** `grayling info` (the host's pid and clients), or null when no host answers. */
  c.info = () => {
    const r = c.run(['info'], { timeout: 8000 });
    if (r.status !== 0) return null;
    try {
      return JSON.parse(r.stdout);
    } catch {
      return null;
    }
  };
  c.clients = () => (c.info()?.clients ?? []).map((x) => x.client);
  /** Ends everything of this computer: its clients by pid, its host and its llama-servers, by command line. */
  c.wipe = () => {
    for (const x of [...c.hosts(), ...c.llamas()]) killPid(x.pid);
  };
  cleanups.push(() => {
    c.wipe();
    for (const x of psAll()) if (norm(x.cmd).includes(norm(root))) killPid(x.pid);
  });
  return c;
}

// ---- the clients --------------------------------------------------------------------------------------------------------------------

/** A started program with its lines of output. */
class Child {
  constructor(cmd, args, env, o = {}) {
    this.lines = [];
    this.waiters = [];
    this.p = spawn(cmd, args, { env, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true, ...o });
    this.exited = null;
    this.p.on('exit', (code, sig) => (this.exited = { code, sig }));
    this.p.on('error', () => (this.exited ??= { code: -1 }));
    this.err = '';
    this.p.stderr.on('data', (d) => (this.err = (this.err + d).slice(-2000)));
    readline.createInterface({ input: this.p.stdout }).on('line', (l) => {
      this.lines.push(l);
      for (const w of this.waiters.splice(0)) w();
    });
    this.p.stdin.on('error', () => {});
    this.pid = this.p.pid;
  }
  send(line) {
    this.p.stdin.write(`${line}\n`);
  }
  get alive() {
    return this.exited === null;
  }
  async line(re, ms = 15_000, from = 0) {
    const end = Date.now() + ms;
    for (;;) {
      const i = this.lines.findIndex((l, k) => k >= from && re.test(l));
      if (i >= 0) return { text: this.lines[i], i };
      if (this.exited && !this.lines.some((l, k) => k >= from && re.test(l))) throw new Error(`${this.what ?? 'the program'} ended (${JSON.stringify(this.exited)}) before ${re}: ${this.err.slice(-300)}`);
      if (Date.now() > end) throw new Error(`timed out waiting for ${re} (${this.what ?? ''}): ${this.lines.slice(-3).join(' | ')} ${this.err.slice(-200)}`);
      await new Promise((r) => (this.waiters.push(r), setTimeout(r, 100)));
    }
  }
  kill() {
    // (Only the client: the host it started is not its child to end — a tree kill on Windows takes detached children too.)
    if (this.alive) killPid(this.pid, true);
  }
  async stop(ms = 8000) {
    if (!this.alive) return;
    if (WIN) this.kill();
    else this.p.kill('SIGTERM');
    try {
      await until(() => !this.alive, ms, 'it to end');
    } catch {
      this.kill();
    }
  }
}

const json = (l) => JSON.parse(l);
const ask = async (child, cmd, k) => {
  const from = child.lines.length;
  child.send(cmd);
  return json((await child.line(new RegExp(`"k":\\s*"${k}"`), 15_000, from)).text).v;
};
/** A suggestion is nothing while the host loads (`starting`): asked again for a few seconds. */
const askSuggest = async (child) => {
  for (let i = 0; i < 40; i++) {
    if ((await ask(child, 'suggest', 'suggest')) !== null) return true;
    await sleep(150);
  }
  return false;
};

/** The kinds of client. Each `start(c, env)` returns once it is connected; `suggest()` asks for a suggestion and says whether it came. */
const KINDS = {
  desktop: {
    name: 'the desktop app',
    available: () => !!desktopSrc && (process.platform !== 'linux' || !!process.env.DISPLAY),
    long: true,
    async start(c, env = {}) {
      const ch = new Child(c.desktop, ['--hidden'], { ...c.env, ...env }, { cwd: c.root });
      ch.what = 'the desktop app';
      try {
        await until(() => ch.exited || c.clients().includes('desktop'), WIN ? 90_000 : 30_000, 'the app to connect', 400);
        if (ch.exited) throw new Error(`the desktop app ended: ${JSON.stringify(ch.exited)} ${ch.err.slice(-300)}`);
      } catch (e) {
        ch.kill(); // (one that is left holds the app's single instance: the next ones would end at once)
        throw e;
      }
      return Object.assign(ch, { kind: 'desktop', suggest: async () => c.clients().includes('desktop') });
    },
  },
  node: {
    name: 'grayling/node as Hydor calls it',
    available: () => fs.existsSync(path.join(pkgDir, 'dist/node/index.js')),
    long: true,
    async start(c, env = {}) {
      const ch = new Child(process.execPath, [self, '--child-node'], { ...c.env, ...env });
      ch.what = 'the node client';
      const first = json((await ch.line(/"k":\s*"ready"/, 30_000)).text);
      return Object.assign(ch, {
        kind: 'node',
        hello: first.v,
        suggest: () => askSuggest(ch),
        helloPid: () => ask(ch, 'hello', 'hello'),
      });
    },
  },
  cli: {
    name: 'grayling suggest',
    available: () => true,
    long: false,
    async start(c, env = {}) {
      const r = c.run(['suggest', 'Please thank', '--json'], { env, timeout: 40_000 });
      const word = (() => {
        try {
          return JSON.parse(r.stdout.trim().split('\n')[0]).word;
        } catch {
          return null;
        }
      })();
      if (word === null) throw new Error(`grayling suggest gave no word: ${r.status} ${r.stdout.slice(0, 120)} ${r.stderr.slice(0, 200)}`);
      return { kind: 'cli', alive: false, kill() {}, stop: async () => {}, suggest: async () => true };
    },
  },
  try: {
    name: 'grayling try',
    available: () => !WIN && (MAC ? spawnSync(pythonBin || 'python3', ['-c', 'import pty'], { encoding: 'utf8' }).status === 0 : spawnSync('which', ['script']).status === 0),
    long: true,
    async start(c, env = {}) {
      // `try` needs a terminal on stdin and stdout. Linux: `script` gives it one. macOS: `script` wants a pipe or a file on its stdin (a
      // socket, which is what a child process gets from node, is refused), so Python's pty module does it.
      const full = { ...c.env, ...env, TERM: 'xterm' };
      const [cmd, a] = MAC ? [pythonBin || 'python3', ['-c', 'import pty, sys; pty.spawn(sys.argv[1:])', c.prog, 'try']] : ['script', ['-qfc', `${c.prog} try`, '/dev/null']];
      const ch = new Child(cmd, a, full, { cwd: c.root });
      ch.what = 'grayling try';
      await until(() => ch.exited || c.info()?.clients.some((x) => x.client === 'cli'), 30_000, 'try to connect', 300);
      if (ch.exited) throw new Error(`grayling try ended: ${JSON.stringify(ch.exited)} ${ch.err.slice(-200)} ${ch.lines.slice(-2).join('|')}`);
      return Object.assign(ch, { kind: 'try', suggest: async () => c.clients().includes('cli') });
    },
  },
  python: {
    name: 'the Python Client',
    available: () => !!pythonBin && spawnSync(pythonBin, ['-c', 'import grayling'], { encoding: 'utf8' }).status === 0,
    long: true,
    async start(c, env = {}) {
      const code = [
        'import json, sys',
        'from grayling import Client',
        'c = Client.connect()',
        'def say(k, v=None): print(json.dumps({"k": k, "v": v}), flush=True)',
        'say("ready", c.info()["pid"])',
        'for line in sys.stdin:',
        '    line = line.strip()',
        '    if line == "suggest":',
        '        a = c.suggest(text="Please thank", precision=0.3)',
        '        say("suggest", a["word"] if a else None)',
        '    elif line == "hello":',
        '        say("hello", c.info()["pid"])',
      ].join('\n');
      const ch = new Child(pythonBin, ['-u', '-c', code], { ...c.env, ...env });
      ch.what = 'the Python client';
      const first = json((await ch.line(/"k":\s*"ready"/, 40_000)).text);
      return Object.assign(ch, {
        kind: 'python',
        hello: first.v,
        suggest: () => askSuggest(ch),
        helloPid: () => ask(ch, 'hello', 'hello'),
      });
    },
  },
  http: {
    name: 'grayling http',
    available: () => true,
    long: true,
    async start(c, env = {}) {
      const ch = new Child(c.prog, ['http', '--port', '0', '--no-token'], { ...c.env, ...env }, { cwd: c.root });
      ch.what = 'grayling http';
      const port = /127\.0\.0\.1:(\d+)/.exec((await ch.line(/listening on http:\/\/127\.0\.0\.1:\d+/, 20_000)).text)[1];
      const suggest = async () => {
        for (let i = 0; i < 80; i++) {
          try {
            const r = await fetch(`http://127.0.0.1:${port}/v1/suggest`, { method: 'POST', body: JSON.stringify({ text: 'Please thank' }), headers: { 'content-type': 'application/json' } });
            if (r.status === 200) return typeof (await r.json()).word === 'string';
          } catch {
            /* the host is not there yet */
          }
          await sleep(150);
        }
        return false;
      };
      if (!(await suggest())) throw new Error('grayling http got no suggestion');
      return Object.assign(ch, { kind: 'http', suggest });
    },
  },
};
const kindsHere = () => Object.keys(KINDS).filter((k) => KINDS[k].available());

// ---- a scenario ---------------------------------------------------------------------------------------------------------------------

const shuffled = (a, rnd) => {
  const b = [...a];
  for (let i = b.length - 1; i > 0; i--) {
    const j = Math.floor(rnd() * (i + 1));
    [b[i], b[j]] = [b[j], b[i]];
  }
  return b;
};
let seed = 20261129;
const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 2 ** 32);

/** Starts the kinds in the order given, each a few milliseconds after the one before (`gap` of 0 at the same moment). */
async function startAll(c, kinds, gap, env = {}) {
  const jobs = kinds.map(async (k, i) => {
    if (gap > 0) await sleep(i * Math.floor(rnd() * gap));
    return KINDS[k].start(c, env[k] ?? {});
  });
  const done = await Promise.allSettled(jobs);
  const bad = done.map((d, i) => (d.status === 'rejected' ? `${kinds[i]}: ${d.reason.message}` : null)).filter(Boolean);
  if (bad.length) {
    for (const d of done) if (d.status === 'fulfilled') d.value.kill?.();
    throw new Error(bad.join('; '));
  }
  return done.map((d) => d.value);
}

const WANT_CLIENT = { desktop: 'desktop', node: 'hydor', cli: 'cli', try: 'cli', python: 'python', http: 'http' };

/** What must be true with these clients connected: one host, one llama-server at most, all on the same host, every suggestion answered. */
async function oneEngine(c, clients, what) {
  const kinds = clients.map((x) => x.kind);
  // (A host that lost the race ends at once: give it a moment, then it must hold.)
  await until(() => c.hosts().length === 1, 8000, 'exactly one host');
  await sleep(400);
  const hosts = c.hosts();
  if (hosts.length !== 1) throw new Error(`${what}: ${hosts.length} hosts: ${hosts.map((h) => `${h.pid} ${h.cmd}`).join(' | ')}`);
  const info = await until(() => c.info(), 8000, 'the host to answer');
  if (info.pid !== hosts[0].pid) throw new Error(`${what}: info says pid ${info.pid}, the process is ${hosts[0].pid}`);
  for (const k of new Set(kinds.filter((k) => k !== 'cli'))) {
    const name = WANT_CLIENT[k];
    if (!info.clients.some((x) => x.client === name)) throw new Error(`${what}: ${k} (${name}) is not among the host's clients: ${info.clients.map((x) => x.client)}`);
  }
  for (const x of clients) {
    if (x.helloPid) {
      const p = await x.helloPid();
      if (p !== info.pid) throw new Error(`${what}: ${x.kind} says its host is ${p}, the host is ${info.pid}`);
    }
    if (!(await x.suggest())) throw new Error(`${what}: ${x.kind} got no suggestion`);
  }
  // The language model (a stand-in program, started by the host as it starts llama-server): once it is up there is one, never two.
  await until(() => c.llamas().length >= 1, 10_000, 'the llama-server to come up', 100).catch(() => {
    throw new Error(`${what}: no llama-server came up`);
  });
  await sleep(300);
  const llamas = c.llamas();
  if (llamas.length !== 1) throw new Error(`${what}: ${llamas.length} llama-servers`);
  return { info, llamas: llamas.length };
}

/** What there is of this computer when a check failed (for the log of a run on a machine nobody can look at). */
function diag(c) {
  try {
    return diagOf(c);
  } catch (e) {
    return ` (no diagnosis: ${e.message})`;
  }
}
function diagOf(c) {
  const mine = psAll().filter((x) => norm(x.cmd).includes(norm(c.root))).map((x) => `${x.pid}<${x.ppid} ${x.cmd.slice(0, 160)}`);
  return `\n        hosts ${JSON.stringify(c.hosts().map((x) => x.pid))}, llamas ${JSON.stringify(c.llamas().map((x) => x.pid))}, info ${JSON.stringify(c.info())}\n        processes: ${mine.join(' | ')}\n        host.log: ${hostLog(c).replace(/\n/g, ' | ')}`;
}

/** The tail of the host's log (for finding out why a check failed). */
function hostLog(c) {
  try {
    return fs.readFileSync(path.join(c.env.GRAYLING_HOME, 'host.log'), 'utf8').split('\n').filter((l) => !/ cli( |$)/.test(l)).slice(-25).join('\n');
  } catch {
    return '(no host.log)';
  }
}

async function tidy(c, clients) {
  for (const x of clients) x.kill?.();
  c.run(['stop'], { timeout: 8000 });
  c.wipe();
  await until(() => c.hosts().length === 0 && c.llamas().length === 0, 8000, 'the processes to be gone').catch(() => c.wipe());
  await sleep(150);
}

const combos = (a, n) => (n === 0 ? [[]] : a.flatMap((x, i) => combos(a.slice(i + 1), n - 1).map((r) => [x, ...r])));

async function check1() {
  const have = kindsHere();
  log(`1. the clients here: ${have.join(', ')}`);
  const c = computer('c1');
  const pairs = combos(have, 2);
  const triples = combos(have, 3);
  let n = 0;
  const failures = [];
  for (let r = 0; r < rounds; r++) {
    const sets = [
      ['pair', shuffled(pairs[r % pairs.length], rnd), 40],
      ['triple', shuffled(triples[r % triples.length], rnd), 25],
      ['all', shuffled(have, rnd), r % 2 ? 0 : 15],
    ];
    for (const [label, order, gap] of sets) {
      if (order.length < 2) continue;
      const clients = [];
      process.stdout.write(`   ${label} ${order.join('>')} round ${r + 1}\r`);
      try {
        clients.push(...(await startAll(c, order, gap)));
        await oneEngine(c, clients, `${label} ${order.join('>')} round ${r + 1}`);
        n++;
      } catch (e) {
        failures.push(`${label} ${order.join('>')} round ${r + 1}: ${e.message}`);
      } finally {
        await tidy(c, clients);
      }
    }
  }
  record('1', `each client alone and in pairs, triples and all at once, ${rounds} rounds: one host, one engine, every suggestion answered (${n} runs ok)`, failures.length === 0, failures.slice(0, 3).join(' || '));
}

async function check2() {
  const have = kindsHere().filter((k) => KINDS[k].long);
  const trio = ['node', 'http', 'python', 'desktop', 'try'].filter((k) => have.includes(k)).slice(0, 3);
  if (trio.length < 3) return skip('2', `fewer than three long-lived clients here (${have})`);
  const c = computer('c2');
  const orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
  const failures = [];
  let n = 0;
  for (const [oi, order] of orders.entries()) {
    const clients = await startAll(c, trio, 20);
    try {
      await oneEngine(c, clients, `ending ${order.join('')}`);
      const pid = c.hosts()[0].pid;
      for (const [i, idx] of order.entries()) {
        const x = clients[idx];
        // Half of the ends are a clean stop, half a kill; the last client alone is the one that matters.
        if ((i + oi) % 2) x.kill();
        else await x.stop();
        await until(() => !x.alive, 8000, `${x.kind} to be gone`);
        if (i < 2) {
          await holds(() => c.hosts().length === 1 && c.hosts()[0].pid === pid, 1800, `the host stays while ${2 - i} client(s) are left`);
          const rest = clients[order[2]];
          if (i === 1 && !(await rest.suggest())) throw new Error('the last client got no suggestion');
        }
      }
      await until(() => c.hosts().length === 0, 12_000, 'the host to go after its idle time', 100);
      await until(() => c.llamas().length === 0, 5000, 'the llama-server to go with it');
      n++;
    } catch (e) {
      failures.push(`order ${order.join('')} (${order.map((i) => trio[i]).join('>')}): ${e.message}${diag(c)}`);
    } finally {
      await tidy(c, clients);
    }
  }
  record('2', `three clients (${trio.join(', ')}) end in each of the 6 orders, clean and killed: the host stays while one is left and goes after its idle time, and its llama-server with it (${n}/6)`, failures.length === 0, failures.slice(0, 2).join(' || '));
}

async function check3() {
  const have = kindsHere().filter((k) => KINDS[k].long);
  const kinds = ['desktop', 'node', 'python', 'http', 'try'].filter((k) => have.includes(k));
  if (kinds.length < 2) return skip('3', 'fewer than two long-lived clients here');
  const c = computer('c3');
  const { Grayling, connect } = await import(pathToFileURL(path.join(pkgDir, 'dist/node/index.js')).href).catch(() => ({}));
  const failures = [];
  let n = 0;
  for (let round = 0; round < Math.max(3, Math.floor(rounds / 4)); round++) {
    const clients = await startAll(c, kinds, 20);
    let probe = null;
    try {
      const was = (await oneEngine(c, clients, `before the kill, round ${round + 1}`)).info;
      await until(() => c.llamas().length === 1, 8000, 'the llama-server to be up');
      const oldLlama = c.llamas()[0].pid;
      killPid(was.pid, true);
      // Within 10 s: exactly one new host, everyone connected again, claims and watches back.
      const t0 = Date.now();
      await until(() => c.hosts().length === 1 && c.hosts()[0].pid !== was.pid, 10_000, 'one new host');
      const fresh = await until(() => c.info(), 10_000, 'the new host to answer');
      for (const k of new Set(kinds)) {
        // (`grayling http` holds a connection only while it is asked: a request is what connects it again.)
        if (k === 'http') {
          const h = clients.find((x) => x.kind === 'http');
          if (!(await h.suggest())) throw new Error('grayling http got no suggestion after the restart');
          continue;
        }
        const name = WANT_CLIENT[k];
        await until(() => c.info()?.clients.some((x) => x.client === name), Math.max(1000, 10_000 - (Date.now() - t0)), `${k} to be connected again`);
      }
      const took = Date.now() - t0;
      if (took > 10_000) throw new Error(`took ${took} ms`);
      await sleep(600);
      if (c.hosts().length !== 1) throw new Error(`${c.hosts().length} hosts after the restart`);
      if (kinds.includes('node') && connect) {
        probe = await connect({ client: 'probe', start: false, env: c.env, home: c.env.GRAYLING_HOME });
        const claims = await new Promise((res) => {
          const off = probe.on('claims', (a) => (off(), res(a)));
          setTimeout(() => res(null), 3000);
        });
        if (!claims?.some((a) => a.bundle === 'com.hydor.app')) throw new Error(`the claim of Hydor did not come back: ${JSON.stringify(claims)}`);
        const node = clients.find((x) => x.kind === 'node');
        const from = node.lines.length;
        const threads = 3 + (round % 4);
        await probe.set({ threads });
        await node.line(new RegExp(`"threads":${threads}`), 5000, from).catch(() => {
          throw new Error('the node client\'s watch of the state did not come back');
        });
        await probe.close();
        probe = null;
      }
      await until(() => c.llamas().length <= 1, 10_000, 'at most one llama-server');
      await until(() => !c.llamas().some((l) => l.pid === oldLlama), 10_000, 'the old llama-server to be gone');
      for (const x of clients) if (!(await x.suggest())) throw new Error(`${x.kind} got no suggestion after the restart`);
      if (fresh.pid === was.pid) throw new Error('the host has the same pid');
      n++;
    } catch (e) {
      failures.push(`round ${round + 1}: ${e.message}`);
    } finally {
      await probe?.close().catch(() => {});
      await tidy(c, clients);
    }
  }
  record('3', `the host killed while ${kinds.join(', ')} are connected: within 10 s one new host and one llama-server, everyone connected again, the claim and the watch back (${n} rounds)`, failures.length === 0, failures.slice(0, 2).join(' || '));
}

/** The host killed with nobody to start it again: its llama-server must not stay (no second engine is left behind). */
async function check5() {
  const failures = [];
  const rounds5 = Math.min(rounds, 5);
  for (let r = 0; r < rounds5; r++) {
    const c = computer(`c5-${r}`, { GRAYLING_TEST_TIMINGS: TIMINGS.replace('idle_exit=4000', 'idle_exit=60000') });
    try {
      c.run(['suggest', 'Please thank', '--json'], { timeout: 40_000 });
      await until(() => c.llamas().length === 1 && c.hosts().length === 1, 10_000, 'the host and its llama-server', 100);
      const host = c.hosts()[0].pid;
      killPid(host, true);
      await until(() => c.llamas().length === 0, 6000, 'the llama-server to go with the killed host', 100);
      if (c.hosts().length) throw new Error('a host came back by itself');
    } catch (e) {
      failures.push(`round ${r + 1}: ${e.message}${diag(c)}`);
    } finally {
      await tidy(c, []);
    }
  }
  record('5', `the host killed (nothing to start it again): its llama-server goes with it (${rounds5} rounds)`, failures.length === 0, failures.slice(0, 2).join(' || '));
}

async function check4() {
  const have = kindsHere();
  const OLD = '0.0.9';
  const NEW = '0.9.0';
  const env = (v) => ({ GRAYLING_TEST_VERSION: v });
  const failures = [];
  let n = 0;
  const kindsNew = have.filter((k) => k !== 'try' || true);
  // (a) an old host, then each kind of newer client
  for (const k of kindsNew) {
    const c = computer(`c4a-${k}`);
    const clients = [];
    try {
      const oldNode = have.includes('node') ? 'node' : have.includes('python') ? 'python' : 'http';
      clients.push(await KINDS[oldNode].start(c, env(OLD)));
      const was = c.info();
      if (!was || was.engine !== OLD) throw new Error(`the old host says ${was?.engine}`);
      await sleep(900); // (a host younger than replace_min_age is not handed over: it says busy)
      clients.push(await KINDS[k].start(c, env(NEW)));
      await until(() => { const i = c.info(); return i && i.engine === NEW; }, 15_000, 'the newer program to take over');
      await until(() => c.hosts().length === 1, 8000, 'exactly one host');
      await sleep(500);
      if (c.hosts().length !== 1) throw new Error(`${c.hosts().length} hosts`);
      for (const x of clients) if (x.helloPid) await until(async () => (await x.helloPid()) === c.info().pid, 15_000, `${x.kind} to be on the new host`);
      for (const x of clients) if (!(await x.suggest())) throw new Error(`${x.kind} got no suggestion`);
      if (c.llamas().length > 1) throw new Error(`${c.llamas().length} llama-servers`);
      n++;
    } catch (e) {
      failures.push(`a newer ${k} over an older host: ${e.message}`);
      if (process.env.ONCE_DEBUG) console.error(hostLog(c));
    } finally {
      await tidy(c, clients);
    }
  }
  // (b) an older client uses the newer host
  {
    const c = computer('c4b');
    const clients = [];
    try {
      const a = have.includes('node') ? 'node' : 'http';
      clients.push(await KINDS[a].start(c, env(NEW)));
      const pid = c.info().pid;
      for (const k of have.filter((k) => k !== a)) clients.push(await KINDS[k].start(c, env(OLD)));
      await sleep(1200);
      if (c.hosts().length !== 1 || c.info().pid !== pid || c.info().engine !== NEW) throw new Error(`the newer host was replaced or doubled: ${c.hosts().length} hosts, engine ${c.info()?.engine}`);
      for (const x of clients) if (!(await x.suggest())) throw new Error(`${x.kind} got no suggestion`);
      n++;
    } catch (e) {
      failures.push(`older clients on a newer host: ${e.message}`);
    } finally {
      await tidy(c, clients);
    }
  }
  // (c) two newer clients at the same moment over an old host: still one
  for (let r = 0; r < Math.min(rounds, 6); r++) {
    const c = computer(`c4c${r}`);
    const clients = [];
    try {
      clients.push(await KINDS[have.includes('node') ? 'node' : 'http'].start(c, env(OLD)));
      await sleep(900);
      const pair = shuffled(have, rnd).slice(0, 2);
      clients.push(...(await startAll(c, pair, 0, Object.fromEntries(pair.map((k) => [k, env(NEW)])))));
      await until(() => c.info()?.engine === NEW, 15_000, 'the newer program to take over');
      await sleep(1500);
      if (c.hosts().length !== 1) throw new Error(`${c.hosts().length} hosts: ${c.hosts().map((h) => h.pid)}`);
      for (const x of clients) if (!(await x.suggest())) throw new Error(`${x.kind} got no suggestion`);
      n++;
    } catch (e) {
      failures.push(`two newer clients (${r + 1}): ${e.message}`);
    } finally {
      await tidy(c, clients);
    }
  }
  record('4', `versions: a newer client of each kind takes an older host over, older clients use a newer host, two newer clients at once leave one host (${n} runs ok)`, failures.length === 0, failures.slice(0, 2).join(' || '));
}

async function check6() {
  if (!KINDS.desktop.available()) return skip('6', 'no desktop app here');
  const c = computer('c6');
  let first = null;
  try {
    first = await KINDS.desktop.start(c);
    const before = c.hosts().length;
    // A second start (no `--hidden`: as the Settings entry or a double click) tells the first and ends.
    const second = new Child(c.desktop, [], c.env, { cwd: c.root });
    await until(() => second.exited, 20_000, 'the second copy to end');
    if (!first.alive) throw new Error('the first copy ended too');
    const shown = process.platform === 'linux' ? await windowShown() : null;
    if (c.hosts().length !== before || c.hosts().length !== 1) throw new Error(`${c.hosts().length} hosts`);
    const desktops = psAll().filter((x) => norm(x.cmd).startsWith(norm(c.desktop)) && !/defunct/.test(x.cmd)).length;
    if (desktops !== 1) throw new Error(`${desktops} copies of the app run`);
    record('6', `the second copy of the desktop app ends (exit ${second.exited.code}) and the first one stays${shown === null ? '' : shown ? ' and shows its window' : ' (no window was found)'}`, shown !== false, shown === false ? 'no window of the app on the display' : '');
  } catch (e) {
    record('6', 'the second copy of the desktop app ends and shows the first one\'s window', false, e.message + diag(c));
  } finally {
    first?.kill();
    await tidy(c, []);
  }
}

/** On Linux: a window of the app (the Settings window) is on the display (xwininfo -root -tree). */
async function windowShown() {
  const t = () => spawnSync('xwininfo', ['-root', '-tree'], { encoding: 'utf8' });
  if (t().status === null || t().error) return null;
  try {
    await until(() => /Grayling/i.test(t().stdout), 10_000, 'the window', 300);
    return true;
  } catch {
    return false;
  }
}

/**
 * Linux: clients whose environments differ from the starter's. The host's socket is in $XDG_RUNTIME_DIR/grayling when that is set and in
 * <data>/run when it is not, so a host that a service started (no XDG_RUNTIME_DIR) and a client of a terminal (one) compute different
 * sockets; the host says where it listens in engine.json and the client goes there. The other checks keep everything in GRAYLING_HOME,
 * which fixes the socket too: here the data folder comes from XDG_DATA_HOME.
 */
async function check7() {
  if (process.platform !== 'linux') return skip('7', 'the socket depends on XDG_RUNTIME_DIR on Linux only');
  const c = computer('c7');
  const base = { ...c.env };
  delete base.GRAYLING_HOME;
  const runtime = path.join(c.root, 'run');
  fs.mkdirSync(runtime, { mode: 0o700 });
  const envs = { service: { ...base }, terminal: { ...base, XDG_RUNTIME_DIR: runtime } };
  const run = (env, args) => spawnSync(c.prog, args, { env, encoding: 'utf8', timeout: 40_000 });
  const failures = [];
  for (const [starter, other] of [['service', 'terminal'], ['terminal', 'service']]) {
    const host = new Child(c.prog, ['serve'], envs[starter], { cwd: c.root });
    let node = null;
    try {
      await until(() => run(envs[starter], ['info']).status === 0, 15_000, 'the host to answer');
      const hostPid = JSON.parse(run(envs[starter], ['info']).stdout).pid;
      const status = run(envs[other], ['status', '--json']);
      if (status.status !== 0) throw new Error(`grayling status from the ${other}: ${status.status} ${status.stderr.slice(0, 200)}`);
      const sug = run(envs[other], ['suggest', 'Please thank', '--json']);
      if (sug.status !== 0 || !JSON.parse(sug.stdout.trim().split('\n')[0]).word) throw new Error(`grayling suggest from the ${other}: ${sug.status} ${sug.stdout.slice(0, 120)} ${sug.stderr.slice(0, 200)}`);
      node = new Child(process.execPath, [self, '--child-node'], envs[other]);
      node.what = 'the node client';
      await node.line(/"k":\s*"ready"/, 30_000);
      const pid = await ask(node, 'hello', 'hello');
      if (pid !== hostPid) throw new Error(`the node client of the ${other} says its host is ${pid}, the host of the ${starter} is ${hostPid}`);
      if (!(await askSuggest(node))) throw new Error(`the node client of the ${other} got no suggestion`);
      await sleep(400);
      const hosts = c.hosts().map((x) => x.pid);
      if (hosts.length !== 1 || hosts[0] !== hostPid) throw new Error(`hosts ${JSON.stringify(hosts)}, the first is ${hostPid}`);
    } catch (e) {
      failures.push(`host of the ${starter}, clients of the ${other}: ${e.message}${diag(c)}`);
    } finally {
      node?.kill();
      run(envs[starter], ['stop']);
      host.kill();
      c.wipe();
      await until(() => c.hosts().length === 0, 8000, 'the host to end').catch(() => c.wipe());
    }
  }
  record('7', 'a client whose environment differs from the host starter\'s (XDG_RUNTIME_DIR set or not) finds the host that runs: status, suggest and grayling/node, one host', failures.length === 0, failures.join(' || '));
}

// ---- go -----------------------------------------------------------------------------------------------------------------------------

const t0 = Date.now();
log(`once: ${process.platform} ${process.arch}, node ${process.version}, program ${programSrc}`);
log(`      desktop ${desktopSrc ?? 'none'}, python ${pythonBin || 'none'}, package ${pkgDir}`);
for (const k of Object.keys(KINDS)) if (!KINDS[k].available()) skip(`client ${k}`, KINDS[k].name === 'grayling try' ? 'needs a terminal (`script`, or Python on macOS)' : 'not available here');
const runCheck = async (id, fn) => {
  if (!checksWanted.has(id)) return;
  try {
    await fn();
  } catch (e) {
    record(id, 'the check itself', false, e.stack ?? e.message);
  }
};
process.on('exit', () => {
  for (const f of cleanups) try { f(); } catch { /* best effort */ }
  for (const r of roots) try { fs.rmSync(r, { recursive: true, force: true }); } catch { /* best effort */ }
});
await runCheck('1', check1);
await runCheck('2', check2);
await runCheck('3', check3);
await runCheck('4', check4);
await runCheck('5', check5);
await runCheck('6', check6);
await runCheck('7', check7);
const failed = results.filter((r) => !r.ok).length;
log(`\nonce: ${results.length - failed} passed, ${failed} failed, ${skipped.length} skipped, ${Math.round((Date.now() - t0) / 1000)} s`);
if (out) {
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(path.join(out, 'once.log'), `${logLines.join('\n')}\n`);
}
process.exit(failed ? 1 : 0);
