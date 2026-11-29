#!/usr/bin/env node
// One engine with the real models, and what it costs: the engine alone, then the engine with Hydor (a real server of its own), the desktop
// app (in a container: its web view needs libraries this computer may not have) and the command line, all against the same GRAYLING_HOME.
// There must still be one `grayling serve` and one `llama-server`; the memory (PSS, MB) of each process is read from /proc.
//
//   nice -n 10 node tools/e2e/once-real.mjs --program <grayling> --llama <folder with llama-server> --models <folder with the model folders>
//        [--hydor /tmp/hydor-grayling] [--desktop <grayling-desktop built in the container>] [--image gray-shell] [--port 8811] [--out DIR]
//
// Nothing of the person's own is touched: the models are hard-linked into a scratch cache (never a symlink into live data) and the engine
// brings them over from there; the llama-server folder is copied; `personal` is never read. No GPU (CUDA_VISIBLE_DEVICES is empty); the
// language model runs on the CPU.
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const argv = process.argv.slice(2);
const opt = (n, d) => (argv.includes(`--${n}`) ? argv[argv.indexOf(`--${n}`) + 1] : d);
const program = path.resolve(opt('program', ''));
const llamaDir = opt('llama', path.join(os.homedir(), '.web-agent/suggest/llama/b12498'));
const modelsDir = opt('models', path.join(os.homedir(), '.cache/hydor/suggest'));
const hydorRoot = opt('hydor', '');
const desktop = opt('desktop', '');
const image = opt('image', 'gray-shell');
const port = Number(opt('port', '8811'));
const out = opt('out', '');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log(...a);
const root = fs.mkdtempSync('/tmp/gc-real-');
const pids = [];
let container = '';
const stopAll = () => {
  for (const p of pids) try { process.kill(p, 'SIGKILL'); } catch { /* gone */ }
  if (container) spawnSync('docker', ['rm', '-f', container], { stdio: 'ignore' });
  for (const p of enginePids()) try { process.kill(p, 'SIGKILL'); } catch { /* gone */ }
};
process.on('exit', stopAll);

const gh = path.join(root, 'gh');
const cache = path.join(root, 'xdg-cache');
const home = path.join(root, 'home');
for (const d of [gh, cache, home]) fs.mkdirSync(d, { recursive: true, mode: 0o700 });
// The models, linked (the engine moves what it brings over from a cache of an earlier app: a link, never what it points at), and a copy of llama.
fs.mkdirSync(path.join(cache, 'hydor/suggest'), { recursive: true });
const newest = fs.readdirSync(modelsDir).filter((d) => d.startsWith('hydor-suggest-')).map((d) => [fs.statSync(path.join(modelsDir, d)).mtimeMs, d]).sort((a, b) => b[0] - a[0])[0]?.[1];
for (const d of [newest, ...fs.readdirSync(modelsDir).filter((d) => d.startsWith('qwen'))]) execFileSync('cp', ['-al', path.join(modelsDir, d), path.join(cache, 'hydor/suggest', d)]);
fs.cpSync(llamaDir, path.join(root, 'llama'), { recursive: true });
const llamaServer = path.join(root, 'llama', 'llama-server');
fs.writeFileSync(path.join(gh, 'settings.json'), JSON.stringify({ llm: 'on', personalise: false, schedule: 'manual', train_gpu: false }));
const env = {
  PATH: process.env.PATH, LANG: 'en_US.UTF-8', HOME: home, XDG_CACHE_HOME: cache, XDG_DATA_HOME: path.join(home, 'data'), XDG_CONFIG_HOME: path.join(home, 'config'),
  GRAYLING_HOME: gh, GRAYLING_BIN: program, GRAYLING_PROGRAM: program, GRAYLING_LLAMA_SERVER: llamaServer, CUDA_VISIBLE_DEVICES: '', LLAMA_ARG_CACHE_RAM: '0',
};

const ps = () => execFileSync('ps', ['-eo', 'pid,ppid,args'], { encoding: 'utf8' }).split('\n').slice(1).map((l) => l.trim().match(/^(\d+)\s+(\d+)\s+(.*)$/)).filter(Boolean).map((m) => ({ pid: +m[1], ppid: +m[2], cmd: m[3] }));
const hosts = () => ps().filter((p) => p.cmd.startsWith(`${program} serve`));
const llamas = () => ps().filter((p) => p.cmd.startsWith(llamaServer));
const enginePids = () => [...hosts(), ...llamas()].map((p) => p.pid);
const pss = (pid) => {
  try {
    const m = fs.readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8').match(/^Pss:\s+(\d+) kB/m);
    return m ? Math.round(+m[1] / 1024) : 0;
  } catch {
    return 0;
  }
};
const run = (args, o = {}) => spawnSync(program, args, { env: { ...env, ...o.env }, encoding: 'utf8', timeout: o.timeout ?? 60_000 });
const kids = (pid) => { const all = ps(); const out = [pid]; for (let i = 0; i < out.length; i++) for (const p of all) if (p.ppid === out[i] && !out.includes(p.pid)) out.push(p.pid); return out; };

async function waitUntil(fn, ms, what) {
  const t = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - t > ms) throw new Error(`timed out waiting for ${what}`);
    await sleep(1000);
  }
}
const cliSuggest = () => {
  const r = run(['suggest', 'Please send me your ques', '--json']);
  try { return JSON.parse(r.stdout.trim().split('\n')[0]).word || null; } catch { return null; }
};

const result = { phases: {} };
const report = (name, procs) => {
  const rows = procs.map(([label, pidList]) => ({ label, pids: pidList, mb: pidList.reduce((s, p) => s + pss(p), 0) }));
  const total = rows.reduce((s, r) => s + r.mb, 0);
  result.phases[name] = { rows, total, hosts: hosts().length, llamas: llamas().length };
  log(`\n${name}: ${hosts().length} grayling serve, ${llamas().length} llama-server`);
  for (const r of rows) log(`  ${r.label.padEnd(34)} ${String(r.mb).padStart(6)} MB  (pid ${r.pids.join(',')})`);
  log(`  ${'total'.padEnd(34)} ${String(total).padStart(6)} MB`);
};

// ---- A: the engine alone, started by the command line --------------------------------------------------------------------------------------
log(`scratch ${root}; program ${program}; llama ${llamaServer}`);
let t0 = Date.now();
await waitUntil(() => cliSuggest(), 600_000, 'the first suggestion (the engine loads the models and the language model)');
log(`first suggestion after ${Math.round((Date.now() - t0) / 1000)} s`);
await waitUntil(() => llamas().length === 1, 120_000, 'the llama-server');
await sleep(3000);
for (let i = 0; i < 5; i++) cliSuggest();
const engineA = [hosts()[0].pid, llamas()[0].pid];
report('A  the engine alone (+ the command line)', [['grayling serve (the host)', [engineA[0]]], ['llama-server', [engineA[1]]]]);
const hostPidA = engineA[0];
const llamaPidA = engineA[1];

// ---- B: Hydor, the desktop app and the command line against the same engine -------------------------------------------------------------------
let hydorPid = 0;
let base = '';
let cookie = '';
if (hydorRoot) {
  const hhome = path.join(root, 'hydor-home');
  fs.mkdirSync(hhome, { recursive: true });
  const bin = path.join(root, 'bin');
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'claude'), '#!/bin/sh\ncase "$1" in\n  --version|-v) echo "2.1.30 (Claude Code)" ;;\n  auth) echo \'{"loggedIn":true,"authMethod":"claude.ai","email":"a@example.com","subscriptionType":"max"}\' ;;\n  *) exit 1 ;;\nesac\n', { mode: 0o755 });
  const henv = {
    ...env, PATH: `${bin}:${process.env.PATH}`, HOME: hhome, TZ: 'UTC', DATA_DIR: path.join(hhome, '.hydor'), CLAUDE_CONFIG_DIR: path.join(hhome, '.claude'), CODEX_HOME: path.join(hhome, '.codex'),
    CLAUDE_BIN: path.join(bin, 'claude'), PORT: String(port), HOST: '127.0.0.1', HYDOR_ROOT: hydorRoot, PREVIEW_PORT: '0', APPS_PORT: '0', HYDOR_EMBED: 'off', XDG_CACHE_HOME: path.join(hhome, 'cache'),
  };
  const lf = fs.openSync(path.join(root, 'hydor.log'), 'a');
  const server = spawn(process.execPath, [path.join(hydorRoot, 'dist/server/index.js')], { cwd: hhome, env: henv, stdio: ['ignore', lf, lf] });
  hydorPid = server.pid;
  pids.push(hydorPid);
  base = `http://127.0.0.1:${port}`;
  await waitUntil(async () => { try { return (await fetch(`${base}/api/health`)).ok; } catch { return false; } }, 60_000, 'Hydor');
  const token = fs.readFileSync(path.join(henv.DATA_DIR, 'setup-token'), 'utf8').trim();
  const r0 = await fetch(`${base}/api/auth/setup`, { method: 'POST', headers: { 'content-type': 'application/json', origin: base }, body: JSON.stringify({ token, password: 'a scratch password' }) });
  cookie = /wa_session=([^;]+)/.exec(r0.headers.get('set-cookie') ?? '')?.[1] ?? '';
  const api = async (method, url, body) => {
    const r = await fetch(base + url, { method, headers: { cookie: `wa_session=${cookie}`, origin: base, ...(body ? { 'content-type': 'application/json' } : {}) }, body: body ? JSON.stringify(body) : undefined });
    const t = await r.text();
    try { return JSON.parse(t); } catch { return t; }
  };
  await api('PUT', '/api/suggest', { personalise: false, trainGpu: false, schedule: 'manual' });
  await api('POST', '/api/suggest/warm');
  const ans = await waitUntil(async () => { const a = await api('POST', '/api/suggest', { surface: 'chat', text: 'Please send me your ques', client: 'once' }); return a?.word ? a : null; }, 120_000, "Hydor's suggestion");
  log(`Hydor answered: ${JSON.stringify(ans.word)}`);
}
let deskPids = [];
if (desktop) {
  container = `gc-real-desk-${process.pid}`;
  const d = spawnSync('docker', ['run', '-d', '--name', container, '--init', '-u', `${process.getuid()}:${process.getgid()}`, '-v', '/tmp:/tmp', '-v', `${os.homedir()}:${os.homedir()}`,
    '-e', `HOME=${home}`, '-e', `GRAYLING_HOME=${gh}`, '-e', `GRAYLING_BIN=${program}`, '-e', `GRAYLING_PROGRAM=${program}`, '-e', `GRAYLING_LLAMA_SERVER=${llamaServer}`, '-e', 'CUDA_VISIBLE_DEVICES=',
    '-e', `XDG_DATA_HOME=${home}/data`, '-e', `XDG_CONFIG_HOME=${home}/config`, '-e', `XDG_CACHE_HOME=${cache}`, '-e', 'NO_AT_BRIDGE=1', image,
    'sh', '-c', `xvfb-run -a dbus-run-session -- ${path.resolve(desktop)} --hidden`], { encoding: 'utf8' });
  if (d.status !== 0) throw new Error(`docker: ${d.stderr}`);
  await waitUntil(() => { const i = run(['info']); return i.status === 0 && JSON.parse(i.stdout).clients.some((c) => c.client === 'desktop'); }, 90_000, 'the desktop app to connect');
  await sleep(4000);
  const top = spawnSync('docker', ['top', container, '-eo', 'pid'], { encoding: 'utf8' }).stdout.split('\n').slice(1).map((s) => +s.trim()).filter(Boolean);
  deskPids = top;
}
for (let i = 0; i < 3; i++) cliSuggest();
await sleep(3000);
const info = JSON.parse(run(['info']).stdout);
log(`clients: ${info.clients.map((c) => `${c.client}${c.instance ? `/${c.instance}` : ''}`).join(', ')}`);
const rowsB = [['grayling serve (the host)', [hosts()[0]?.pid]], ['llama-server', [llamas()[0]?.pid]]];
if (hydorPid) rowsB.push(['Hydor (node server)', kids(hydorPid)]);
if (deskPids.length) rowsB.push(['the desktop app (container)', deskPids]);
report('B  the engine with Hydor, the desktop app and the command line', rowsB);
result.sameEngine = hosts()[0]?.pid === hostPidA && llamas()[0]?.pid === llamaPidA;
log(`\nthe same host (${hostPidA}) and llama-server (${llamaPidA}) as when it was alone: ${result.sameEngine}`);
const A = result.phases['A  the engine alone (+ the command line)'];
const B = result.phases['B  the engine with Hydor, the desktop app and the command line'];
const engineOnly = (ph) => ph.rows.filter((r) => /^(grayling serve|llama-server)/.test(r.label)).reduce((s, r) => s + r.mb, 0);
log(`the engine's own memory: alone ${engineOnly(A)} MB, with the clients ${engineOnly(B)} MB; the clients add ${B.total - engineOnly(B)} MB (a second engine would add about ${engineOnly(A)} MB)`);
if (out) {
  fs.mkdirSync(out, { recursive: true });
  fs.writeFileSync(path.join(out, 'once-real.json'), JSON.stringify(result, null, 2));
}
stopAll();
await sleep(1000);
if (hosts().length || llamas().length) log('WARNING: engine processes left');
fs.rmSync(root, { recursive: true, force: true });
