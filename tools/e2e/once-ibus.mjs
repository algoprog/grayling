#!/usr/bin/env node
// One suggestion in a box, in a real browser with the real input method (IBus) and the real engine host (the fake brain).
//
//   xvfb-run -a dbus-run-session -- node tools/e2e/once-ibus.mjs --program <grayling> --ibus <grayling-ibus> [--package packages/grayling]
//        [--browser firefox] [--out DIR] [--scenarios a,b,c]
//
// (tools/e2e/once.Dockerfile is an image that has all of it: IBus 1.5.29, Xvfb, xdotool, Firefox.)
//
// What it sets up, in a scratch folder (nothing of the person's is touched): ibus-daemon with only the Grayling engine and
// GTK_IM_MODULE=ibus for the browser; the engine host (GRAYLING_FAKE=1: no models, a small list of words) started by the input method
// itself; `grayling http` for the page; a small server that serves the page and the `grayling/web` files, passes `/api/suggest` to
// `grayling http`, and takes the page's reports. The page has a plain textarea (`#plain`) and a `grayling/web` box (`#gbox`, class
// `grayling-box` while suggestions are on in it). xdotool types into the browser's window, as a person does.
//
// What it looks at (every event carries the time, from the page): the input method's grey text is the browser's composition (the
// pre-edit: `compositionupdate`), the page's own is the text in `.grayling-grey`. Both showing at once, or a Tab that puts the word in twice,
// is a failure.
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const opt = (n, d) => {
  const i = argv.indexOf(`--${n}`);
  return i >= 0 ? argv[i + 1] : d;
};
const program = path.resolve(opt('program', ''));
const ibus = path.resolve(opt('ibus', ''));
const pkgDir = path.resolve(opt('package', path.join(here, '../../packages/grayling')));
const browserName = opt('browser', 'firefox');
// `electron`: an Electron program with the same page (Chromium inside, as Slack, Obsidian and Discord are): the binary of `npm i electron`.
const electronBin = opt('electron', process.env.GRAYLING_ELECTRON ?? '/tmp/gray-electron/node_modules/electron/dist/electron');
const browser = browserName === 'electron' ? electronBin : browserName;
// A program whose IBus context sends no text (Chromium and what is built on it): the input method puts the text together from the keys.
const blind = browserName !== 'firefox';
const out = opt('out', '');
const only = (opt('scenarios', '') || '').split(',').filter(Boolean);
const keep = argv.includes('--keep');
const trace = opt('trace', '');
if (!fs.existsSync(program) || !fs.existsSync(ibus)) {
  console.error('once-ibus: --program and --ibus must be files');
  process.exit(2);
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const log = (...a) => console.log(...a);

// ---- the scratch computer -------------------------------------------------------------------------------------------------------------

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'gonce-ibus-'));
const home = path.join(root, 'home');
const dirs = { data: path.join(root, 'data'), run: path.join(root, 'run'), comps: path.join(root, 'components'), profile: path.join(root, 'profile') };
for (const d of [home, ...Object.values(dirs)]) fs.mkdirSync(d, { recursive: true, mode: 0o700 });
const env = { ...process.env };
for (const k of Object.keys(env)) if (/^(GRAYLING|CUDA_)/.test(k)) delete env[k];
Object.assign(env, {
  HOME: home,
  XDG_RUNTIME_DIR: dirs.run,
  XDG_DATA_HOME: path.join(home, 'data'),
  XDG_CONFIG_HOME: path.join(home, 'config'),
  XDG_CACHE_HOME: path.join(home, 'cache'),
  GRAYLING_HOME: dirs.data,
  GRAYLING_FAKE: '1',
  GRAYLING_PROGRAM: program,
  GRAYLING_BIN: program,
  GRAYLING: 'on',
  CUDA_VISIBLE_DEVICES: '',
  GRAYLING_TEST_TIMINGS: 'idle_exit=3600000',
  IBUS_COMPONENT_PATH: dirs.comps,
  GSETTINGS_BACKEND: 'memory',
  ...(process.env.GRAYLING_TRACE ? { GRAYLING_TRACE: '1' } : {}),
  NO_AT_BRIDGE: '1',
  // What the input method sent and was told, as counts and places (never a text or a key): the file the person of this run reads.
  ...(trace ? { GRAYLING_IBUS_TRACE: path.resolve(trace) } : {}),
});
const procs = [];
const spawnBg = (cmd, args, o = {}) => {
  const p = spawn(cmd, args, { env: { ...env, ...o.env }, stdio: ['ignore', fs.openSync(path.join(root, `${o.name ?? path.basename(cmd)}.log`), 'a'), fs.openSync(path.join(root, `${o.name ?? path.basename(cmd)}.log`), 'a')], detached: false });
  procs.push(p);
  return p;
};
const sh = (cmd, args, o = {}) => spawnSync(cmd, args, { env: { ...env, ...o.env }, encoding: 'utf8', timeout: o.timeout ?? 15_000 });
const until = async (fn, ms, what, step = 50) => {
  const t = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - t > ms) throw new Error(`timed out waiting for ${what}`);
    await sleep(step);
  }
};
let ended = false;
const cleanup = () => {
  if (ended) return;
  ended = true;
  for (const p of procs) try { p.kill('SIGKILL'); } catch { /* gone */ }
  // The host and the llama stand-in start themselves (detached): by this scratch computer's folder.
  try {
    const ps = execFileSync('ps', ['-eo', 'pid,args'], { encoding: 'utf8' });
    for (const l of ps.split('\n')) {
      const m = l.trim().match(/^(\d+)\s+(.*)$/);
      if (m && m[2].includes(root) && +m[1] !== process.pid) try { process.kill(+m[1], 'SIGKILL'); } catch { /* gone */ }
    }
  } catch { /* best effort */ }
  if (!keep) try { fs.rmSync(root, { recursive: true, force: true }); } catch { /* best effort */ }
};
process.on('exit', cleanup);
for (const s of ['SIGINT', 'SIGTERM']) process.on(s, () => process.exit(130));

// ---- the web server: the page, the package, the proxy to `grayling http`, the reports ---------------------------------------------------

let events = [];
let httpPort = 0;
const mime = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.json': 'application/json' };
const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://x');
  const body = [];
  req.on('data', (c) => body.push(c));
  req.on('end', () => {
    const data = Buffer.concat(body);
    if (url.pathname === '/report') {
      try {
        events.push(...[].concat(JSON.parse(data.toString() || '[]')));
      } catch { /* a bad report */ }
      res.writeHead(204).end();
    } else if (url.pathname === '/api/suggest' || url.pathname === '/api/warm') {
      events.push({ t: Date.now(), k: 'srv', box: 'gbox', what: `${url.pathname} in`, data: (() => { try { return JSON.parse(data.toString()).text?.slice(-10); } catch { return ''; } })() });
      const r = http.request({ host: '127.0.0.1', port: httpPort, method: 'POST', path: url.pathname === '/api/warm' ? '/v1/warm' : '/v1/suggest', headers: { 'content-type': 'application/json', 'content-length': data.length } }, (pr) => {
        events.push({ t: Date.now(), k: 'srv', box: 'gbox', what: `${url.pathname} answered ${pr.statusCode}` });
        res.writeHead(pr.statusCode, pr.headers);
        pr.pipe(res);
      });
      r.on('error', () => res.writeHead(503).end());
      res.on('close', () => r.destroy());
      r.end(data);
    } else if (url.pathname === '/' || url.pathname === '/index.html') {
      res.writeHead(200, { 'content-type': 'text/html' }).end(fs.readFileSync(path.join(here, 'once-ibus.html')));
    } else if (url.pathname.startsWith('/pkg/')) {
      const f = path.join(pkgDir, 'dist', url.pathname.slice(5));
      if (!f.startsWith(path.join(pkgDir, 'dist')) || !fs.existsSync(f)) return res.writeHead(404).end();
      res.writeHead(200, { 'content-type': mime[path.extname(f)] ?? 'application/octet-stream' }).end(fs.readFileSync(f));
    } else res.writeHead(404).end();
  });
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const webPort = server.address().port;

// ---- IBus, the engine host, `grayling http`, the browser --------------------------------------------------------------------------------

const display = process.env.DISPLAY;
if (!display) {
  console.error('once-ibus: no DISPLAY (run it under xvfb-run and dbus-run-session)');
  process.exit(2);
}
fs.writeFileSync(path.join(dirs.comps, 'grayling.xml'), execFileSync(ibus, ['--xml'], { encoding: 'utf8', env }));
sh('setxkbmap', ['-display', display, '-layout', 'us']);
spawnBg('openbox', [], { name: 'openbox' });
await sleep(800);
spawnBg('ibus-daemon', ['--panel', 'disable', '--emoji-extension', 'disable', '--config', 'disable', '--cache', 'none'], { name: 'ibus-daemon' });
await until(() => sh('ibus', ['address']).status === 0, 20_000, 'ibus-daemon', 100);
sh('ibus', ['engine', 'grayling']);
await until(() => sh('ibus', ['engine']).stdout.trim() === 'grayling', 20_000, 'the engine to be the active one', 100);
log(`using ${sh('ibus', ['version']).stdout.trim()}, engine ${sh('ibus', ['engine']).stdout.trim()}`);

const httpProc = spawnBg(program, ['http', '--port', '0', '--no-token'], { name: 'grayling-http' });
httpPort = await until(() => {
  const m = fs.readFileSync(path.join(root, 'grayling-http.log'), 'utf8').match(/listening on http:\/\/127\.0\.0\.1:(\d+)/);
  return m ? +m[1] : 0;
}, 20_000, 'grayling http');
void httpProc;

// The engine host loads its (stand-in) engine when it is first asked: until then every answer is `starting`, and a box that was typed in meanwhile has
// no suggestion for a while. Warm it up and wait until it answers, so that the first scenario measures the input method and not the host's cold start.
await until(async () => {
  try {
    await fetch(`http://127.0.0.1:${httpPort}/v1/warm`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: '{}' });
    const r = await fetch(`http://127.0.0.1:${httpPort}/v1/suggest`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: 'Please send me your ques' }) });
    return /tion/.test(await r.text());
  } catch { return false; }
}, 60_000, 'the engine host to answer', 500);

const wins = () => sh('xdotool', ['search', '--onlyvisible', '--class', '.']).stdout.split('\n').filter(Boolean);
const xdo = (...a) => sh('xdotool', a);
// (Typing is waited for without blocking: the web server of this process must keep answering the page meanwhile.)
const shA = (cmd, args, ms = 60_000) =>
  new Promise((resolve) => {
    const p = spawn(cmd, args, { env, stdio: 'ignore' });
    const t = setTimeout(() => p.kill('SIGKILL'), ms);
    p.on('close', (code) => (clearTimeout(t), resolve(code)));
  });
const typeText = (text, delay) => shA('xdotool', ['type', '--delay', String(delay), '--', text]);
const key = (k) => shA('xdotool', ['key', k], 10_000);

/** A click as a hand does it: the pointer arrives, rests a moment, presses and lets go. */
async function click(x, y) {
  xdo('mousemove', String(x), String(y));
  await sleep(250);
  xdo('mousemove', String(x + 1), String(y + 1));
  await sleep(100);
  xdo('mousedown', '1');
  await sleep(80);
  return xdo('mouseup', '1');
}
let fx = null;
let profiles = 0;
async function openBrowser(extraArgs = [], query = '') {
  if (fx) {
    try { fx.kill('SIGKILL'); } catch { /* gone */ }
    await sleep(800);
  }
  events = [];
  // A new profile each time: one that was ended by a kill asks to restore its session.
  dirs.profile = path.join(root, `profile${++profiles}`);
  fs.mkdirSync(dirs.profile, { recursive: true });
  fs.writeFileSync(path.join(dirs.profile, 'user.js'), [
    'user_pref("browser.shell.checkDefaultBrowser", false);',
    'user_pref("browser.startup.homepage_override.mstone", "ignore");',
    'user_pref("datareporting.policy.dataSubmissionEnabled", false);',
    'user_pref("browser.tabs.warnOnClose", false);',
    'user_pref("app.update.enabled", false);',
    'user_pref("browser.aboutwelcome.enabled", false);',
    'user_pref("browser.startup.page", 0);',
    'user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);',
    'user_pref("security.sandbox.content.level", 0);',
    'user_pref("gfx.webrender.software", true);',
    'user_pref("layers.acceleration.disabled", true);',
    'user_pref("browser.preonboarding.enabled", false);',
    'user_pref("browser.termsofuse.prompted", true);',
  ].join('\n'));
  const args = browserName === 'electron' ? ['--no-sandbox', `--user-data-dir=${dirs.profile}`, path.join(here, 'electron-app'), `http://127.0.0.1:${webPort}/${query}`] : browser === 'firefox' ? ['--no-remote', '--kiosk', '--profile', dirs.profile, ...extraArgs, `http://127.0.0.1:${webPort}/${query}`] : ['--user-data-dir=' + dirs.profile, '--no-sandbox', '--no-first-run', ...extraArgs, `http://127.0.0.1:${webPort}/${query}`];
  fx = spawnBg(browser, args, { name: 'browser', env: { GTK_IM_MODULE: 'ibus', QT_IM_MODULE: 'ibus', XMODIFIERS: '@im=ibus', MOZ_DISABLE_CONTENT_SANDBOX: '1', MOZ_ENABLE_WAYLAND: '0', MOZ_DBUS_REMOTE: '0' } });
  await until(() => events.some((e) => e.k === 'ready'), 60_000, 'the page to load', 100);
  await sleep(1500);
}
const geometry = () => {
  const id = xdo('search', '--onlyvisible', '--class', browser === 'firefox' ? 'firefox|hydor' : browserName === 'electron' ? 'electron' : 'chrom').stdout.split('\n').filter(Boolean).pop();
  return id;
};
async function focusBox(box) {
  // The page tells where the boxes are (in the window's coordinates).
  const w = geometry();
  if (w) xdo('windowfocus', w);
  await sleep(200);
  const since = Date.now() - 1; // (the box may have the focus already: then there is no new focus event, and the click is made once more)
  const r = events.filter((e) => e.k === 'layout').pop();
  const b = r.boxes[box];
  const win = xdo('getwindowgeometry', '--shell', w).stdout;
  const wx = +(win.match(/X=(-?\d+)/)?.[1] ?? 0), wy = +(win.match(/Y=(-?\d+)/)?.[1] ?? 0);
  const mx = Math.round(wx + b.x + 20), my = Math.round(wy + r.top + b.y + b.h / 2);
  let mv = await click(mx, my);
  for (let i = 0; i < 3 && !events.some((e) => e.k === 'focus' && e.box === box && e.t >= since); i++) {
    await sleep(300);
    if (events.some((e) => e.k === 'focus' && e.box === box && e.t >= since)) break;
    mv = await click(mx, my);
  }
  if (process.env.ONCE_DEBUG) log(`      click ${box} at ${mx},${my} (window ${w} at ${wx},${wy}; top ${r.top}): ${mv.status} ${mv.stderr.trim()} ${xdo('getmouselocation').stdout.trim()} focus events: ${events.filter((e) => e.k === 'focus').length}`);
  await sleep(300);
}
const lastValue = (box) => events.filter((e) => e.box === box && e.value !== undefined).pop()?.value ?? '';
/** The text of a box without what is being composed (a browser's value holds the input method's grey text while it shows), at each event. */
function committedValues(box, lasting = 0) {
  let im = '';
  const out = [];
  const list = events.filter((x) => x.box === box).sort((a, b) => a.t - b.t);
  list.forEach((e, i) => {
    if (e.k === 'composition') im = e.data ?? '';
    if (e.value === undefined) return;
    // `lasting`: a state that the next event replaces within that many ms is not counted (Chromium applies an update of the grey text a moment before it
    // handles the key passed on: for about a millisecond the word shows without its letter; the text settles right at once).
    const next = list.slice(i + 1).find((x) => x.value !== undefined || x.k === 'composition');
    if (lasting && next && next.t - e.t < lasting) return;
    out.push(im && e.value.endsWith(im) ? e.value.slice(0, -im.length) : e.value);
  });
  return out;
}

/** What happened in a box from `since` on: when the input method's grey text showed, when the page's did, and for how long both at once. */
function analyse(box, since = 0) {
  const ev = events.filter((e) => e.box === box && e.t >= since && (e.k === 'composition' || e.k === 'ghost')).sort((a, b) => a.t - b.t);
  let im = '', page = '', both = 0, last = null, imEver = false, pageEver = false;
  let bothText = '';
  for (const e of ev) {
    if (last !== null && im && page) both += e.t - last;
    if (im && page && !bothText) bothText = `im [${im}] with page [${page}]`;
    last = e.t;
    if (e.k === 'composition') {
      im = e.data ?? '';
      if (im) imEver = true;
    } else {
      page = e.data ?? '';
      if (page) pageEver = true;
    }
    if (im && page && !bothText) bothText = `im [${im}] with page [${page}]`;
  }
  return { imEver, pageEver, bothMs: both, bothText, finalIm: im, finalPage: page };
}

// ---- the scenarios --------------------------------------------------------------------------------------------------------------------

/** What the host was asked and by whom (GRAYLING_TRACE=1 with a host that has it): the last lines of its log. */
function hostTrace(since) {
  if (!process.env.GRAYLING_TRACE) return;
  const lines = fs.readFileSync(path.join(dirs.data, 'host.log'), 'utf8').split('\n').filter((l) => l.includes('TRACE'));
  const base = since % 100000;
  for (const l of lines.slice(-60)) {
    const m = l.match(/TRACE (\S+) (\d+) \[(.*)\]/);
    if (m) log(`      host +${String(+m[2] - base).padStart(5)} ms  ${m[1].padEnd(8)} ${JSON.stringify(m[3])}`);
  }
}
/** The events of a box from `since`, one line each (ONCE_TIMELINE=1), as the page saw them. */
function timeline(box, since) {
  hostTrace(since);
  if (!process.env.ONCE_TIMELINE) return;
  const ev = events.filter((e) => e.box === box && e.t >= since && (process.env.ONCE_ALL ? true : ['composition', 'ghost', 'input', 'tab', 'srv', 'fetch'].includes(e.k))).sort((a, b) => a.t - b.t);
  const t0 = since;
  for (const e of ev) log(`      +${String(e.t - t0).padStart(5)} ms  ${e.k.padEnd(11)} ${e.what ?? e.type ?? ''} ${JSON.stringify(e.data ?? '')} value=${JSON.stringify(e.value ?? '')}`);
}
const results = [];
const record = (name, ok, detail) => {
  results.push({ name, ok });
  log(`${ok ? 'PASS' : 'FAIL'}  ${name}${detail ? `  (${detail})` : ''}`);
};

/** Type `text` into `box` at `delay` ms between keys; wait; return what the box holds and what showed. */
// `want`: what is to show after the burst, `im` (the input method's grey text) or `page` (the page's): it is waited for in the page's own report (up to 15 s: on a slow computer the host's answer
// comes late), never a fixed time. Nothing is waited for where nothing is to show.
async function typeInto(box, text, delay, settle = 1500, want = '') {
  const since = Date.now();
  await typeText(text, delay);
  await sleep(settle);
  if (want) {
    const t0 = Date.now();
    const shown = () => (want === 'im' ? analyse(box, since).finalIm : analyse(box, since).finalPage);
    while (!shown() && Date.now() - t0 < 15_000) await sleep(100);
  }
  return { ...analyse(box, since), since };
}

// Where the input method shows the suggestion in its popup, not as a pre-edit (Chromium and Electron: the pre-edit is not used there, docs/notes-linux.md), the page sees no composition: what it can
// check is the text (and Tab, which takes the word of the popup).
const popupMode = browserName !== 'firefox';
const WORD = 'Please send me your ques';
const GREY = 'tion';
// Tab puts a space after the word, as a phone's keyboard does: in a plain box the input method does it (not in a blind box: nothing can be deleted
// there, so a space could not be taken back), in a grayling/web box the page's own code does, whatever the input method is.
const SP = blind ? '' : ' ';
const TAKEN = 'Please send me your question' + SP;
const TAKEN_PAGE = 'Please send me your question ';

async function scenario(name, fn) {
  if (only.length && !only.includes(name)) return;
  try {
    await fn();
  } catch (e) {
    record(name, false, e.message);
  }
}

await openBrowser();

await scenario('plain', async () => {
  // A plain box: the input method's grey text shows, and Tab puts the word in once.
  await focusBox('plain');
  const a = await typeInto('plain', WORD, 130, 1500, 'im');
  if (process.env.ONCE_DEBUG) log(`      focus window ${xdo('getwindowfocus').stdout.trim()}; events ${JSON.stringify(events.reduce((m, e) => ((m[e.k] = (m[e.k] ?? 0) + 1), m), {}))}`);
  if (process.env.ONCE_SHOT) sh('sh', ['-c', `xwd -root -display ${display} > ${process.env.ONCE_SHOT}`]);
  const ok1 = (popupMode || (a.imEver && a.finalIm.startsWith(GREY)));
  record('plain: the input method shows its grey text', ok1, `pre-edit [${a.finalIm}]`);
  await key('Tab');
  await sleep(700);
  record('plain: Tab inserts the word once', lastValue('plain') === TAKEN, `[${lastValue('plain')}]`);
  // The space Tab added is taken back when punctuation is typed next ('question ,' becomes 'question,').
  await key('comma');
  await sleep(1200);
  record('plain: a comma typed after the space Tab added takes it back', lastValue('plain') === 'Please send me your question,', `[${lastValue('plain')}]`);
});

// In a burst of keys (a hundred a second and more) the input method's text is behind the box's. What it shows is cut or hidden at once, an answer made for text
// from before a key is dropped, and Tab takes a word only when it fits the text as it is: after the burst the word shows, Tab puts it in once, and in no
// moment is anything doubled (`questionquestion`, `quesstion`): the box holds the typed text, the typed text plus the word, and nothing else.
for (const [name, delay] of [['plain-160', 160], ['plain-70', 70], ['plain-quick', 25], ['plain-8', 8], ['plain-4', 4], ['plain-0', 0]]) {
  await scenario(name, async () => {
    await openBrowser();
    await focusBox('plain');
    const a = await typeInto('plain', WORD, delay, 2000, 'im');
    const all = committedValues('plain', 10);
    const odd = all.filter((v) => v !== '' && !WORD.startsWith(v) && v !== TAKEN);
    if (process.env.ONCE_DEBUG && odd.length) {
      const t0 = events.find((x) => x.box === 'plain')?.t ?? 0;
      for (const e of events.filter((x) => x.box === 'plain').sort((a, b) => a.t - b.t).slice(-60)) log(`      +${e.t - t0} ${e.k} ${JSON.stringify(e.data ?? '')} ${e.value !== undefined ? JSON.stringify(e.value.slice(-14)) : ''}`);
    }
    record(`plain box, typed at ${delay} ms: the text is only ever what was typed (nothing doubled)`, odd.length === 0 && all.at(-1) === WORD, `[${all.at(-1)}]${odd.length ? ` odd [${odd.slice(0, 3)}]` : ''}`);
    record(`plain box, typed at ${delay} ms: the input method shows its grey text after the burst`, (popupMode || (a.imEver && a.finalIm.startsWith(GREY))), `pre-edit [${a.finalIm}]`);
    await key('Tab');
    await sleep(900);
    const v = lastValue('plain');
    record(`plain box, typed at ${delay} ms: Tab inserts the word once`, v === TAKEN, `[${v}]`);
  });
}

// A box whose program tells the input method no text (Chromium, Electron: `blind`): it puts the text together from the keys it passes on. After a click, Return,
// a paste or an arrow what stood before is unknown: nothing is suggested until a word is typed from its first letter (after a space), and what shows then is right.
const state = (box) => {
  let im = '';
  let value = '';
  for (const e of events.filter((x) => x.box === box).sort((a, b) => a.t - b.t)) {
    if (e.k === 'composition') im = e.data ?? '';
    if (e.value !== undefined) value = im && e.value.endsWith(im) ? e.value.slice(0, -im.length) : e.value;
  }
  return { value, im };
};
await scenario('blind-edit', async () => {
  await openBrowser();
  await focusBox('plain');
  // xclip forks and its child takes the selection a moment later: wait until the clipboard says what was put there (its own report), never a fixed time.
  const clipboard = async (t) => {
    spawnSync('sh', ['-c', `printf %s '${t}' | xclip -selection clipboard`], { env, stdio: 'ignore' });
    const t0 = Date.now();
    while (Date.now() - t0 < 5000) {
      const r = spawnSync('xclip', ['-selection', 'clipboard', '-o'], { env, encoding: 'utf8' });
      if (r.stdout === t) return;
      await sleep(100);
    }
    throw new Error('the clipboard did not take the text (is xclip installed?)');
  };
  const none = () => sleep(1500);
  // Where the grey text is to show (the pre-edit: not in the popup mode, where the page sees nothing), wait for it in the page's own report, up to 15 s, never a fixed time.
  const greyWait = async () => {
    await sleep(300);
    if (popupMode) return;
    const t0 = Date.now();
    while (!state('plain').im && Date.now() - t0 < 15_000) await sleep(100);
  };
  await typeText('Hello there, please send me your ques', 70);
  await greyWait();
  let st = state('plain');
  record(`${browserName}: the grey text shows after words typed`, (popupMode || st.im.startsWith(GREY)), `pre-edit [${st.im}]`);
  // Backspaces, then the letters again.
  for (let i = 0; i < 3; i++) await key('BackSpace');
  await sleep(300);
  await typeText('ues', 70);
  await greyWait();
  st = state('plain');
  record(`${browserName}: after Backspaces the grey text shows again, right`, st.value.endsWith('your ques') && (popupMode || st.im.startsWith(GREY)), `[${st.value}] pre-edit [${st.im}]`);
  await key('Tab');
  await sleep(900);
  st = state('plain');
  record(`${browserName}: Tab takes it once`, st.value === 'Hello there, please send me your question' + SP, `[${st.value}]`);
  const before = st.value.length;
  // Return: what stood before is unknown; letters typed at once after it stand inside a word as far as the input method can know.
  await key('Return');
  await typeText('ques', 70);
  await none();
  st = state('plain');
  record(`${browserName}: after Return the first letters get no grey text${blind ? '' : ' (not required here: this program tells its text)'}`, !blind || st.im === '', `pre-edit [${st.im}]`);
  await typeText(' ques', 70);
  await greyWait();
  st = state('plain');
  record(`${browserName}: after Return and a space the grey text shows, right`, (popupMode || st.im.startsWith(GREY)), `pre-edit [${st.im}]`);
  await key('Tab');
  await sleep(900);
  st = state('plain');
  record(`${browserName}: and Tab takes it once, after Return`, st.value.endsWith('\nques question' + SP) && st.value.length === before + 1 + 'ques question'.length + SP.length, `[${st.value}]`);
  // A paste.
  await clipboard('zz qq ');
  const beforePaste = state('plain').value;
  await key('ctrl+v');
  // The paste is in when the page's own value has it.
  for (let i = 0; i < 50 && state('plain').value === beforePaste; i++) await sleep(100);
  await typeText('ques', 70);
  await none();
  st = state('plain');
  record(`${browserName}: after a paste the first letters get no grey text${blind ? '' : ' (not required here)'}`, !blind || st.im === '', `pre-edit [${st.im}]`);
  await typeText(' ques', 70);
  await greyWait();
  st = state('plain');
  record(`${browserName}: after a paste and a space the grey text shows, right`, (popupMode || st.im.startsWith(GREY)) && st.value.includes('zz qq ques ques'), `[${st.value.slice(-30)}] pre-edit [${st.im}]`);
  await key('Escape');
  await sleep(500);
  // A click elsewhere in the text: the caret is somewhere else; what shows must be right.
  const r = events.filter((e) => e.k === 'layout').pop();
  const b = r.boxes.plain;
  const win = xdo('getwindowgeometry', '--shell', geometry()).stdout;
  const wx = +(win.match(/X=(-?\d+)/)?.[1] ?? 0), wy = +(win.match(/Y=(-?\d+)/)?.[1] ?? 0);
  // (At the end of the first line: the caret is then followed by a line break. A word typed right before more letters of the text is not a word whose rest can be known: where the program tells its text the
  // engine rightly suggests nothing for it, and where it does not, the click is just as much a click.)
  await click(Math.round(wx + b.x + b.w - 8), Math.round(wy + r.top + b.y + 14));
  await sleep(400);
  const len = state('plain').value.length;
  await typeText('ques', 70);
  await none();
  st = state('plain');
  record(`${browserName}: after a click in the text the first letters get no grey text${blind ? '' : ' (not required here)'}`, !blind || st.im === '', `pre-edit [${st.im}]`);
  await typeText(' ques', 70);
  await greyWait();
  st = state('plain');
  record(`${browserName}: after a click and a space the grey text shows`, (popupMode || st.im.startsWith(GREY)), `pre-edit [${st.im}]`);
  await key('Tab');
  await sleep(900);
  st = state('plain');
  record(`${browserName}: Tab takes it once where the click was, and nothing else of the text changed`, st.value.length === len + 'ques ques'.length + GREY.length + SP.length && st.value.includes('ques ques' + GREY), `[${st.value.slice(0, 40)}] ${st.value.length} vs ${len}`);
  // A dead key, composed by the input method.
  const n = st.value.length;
  await key('dead_acute');
  await key('e');
  await sleep(500);
  st = state('plain');
  record(`${browserName}: a dead key then e is é, once`, st.value.length === n + 1 && st.value.includes('é'), `length ${st.value.length} vs ${n}`);
});

// The suggestion must never become text by itself: with the word showing after "Hello ques", whatever moves the focus or the caret leaves the text as it was typed (read from the page after a
// second). Where the word shows as pre-edit (Firefox) or in the popup (Chromium and Electron: the pre-edit is not used there) the text is the same.
await scenario('leave', async () => {
  await openBrowser();
  const WIN = geometry();
  const arm = async () => {
    await focusBox('plain');
    await key('ctrl+a');
    await key('BackSpace');
    await sleep(500);
    await typeText('Hello ques', 70);
    await sleep(1200);
  };
  const cases = [
    ['a new window (the focus leaves)', async () => { await key('ctrl+n'); await sleep(1500); await key('ctrl+w'); await sleep(800); xdo('windowfocus', WIN); }],
    ['b another box clicked', () => focusBox('gbox')],
    ['c a click in the text', async () => { const r = events.filter((e) => e.k === 'layout').pop(); const b = r.boxes.plain; const win = xdo('getwindowgeometry', '--shell', geometry()).stdout; const wx = +(win.match(/X=(-?\d+)/)?.[1] ?? 0), wy = +(win.match(/Y=(-?\d+)/)?.[1] ?? 0); await click(Math.round(wx + b.x + 8), Math.round(wy + r.top + b.y + 10)); }],
    ['d Left', () => key('Left')],
    ['d Home', () => key('Home')],
    ['d Escape', () => key('Escape')],
    ['e tab switched and back', async () => { await key('ctrl+t'); await sleep(1500); await key('ctrl+w'); await sleep(800); }],
    ['h Ctrl+A', () => key('ctrl+a')],
    ['h Ctrl+Return', () => key('ctrl+Return')],
  ];
  for (const [name, act] of cases) {
    if (browserName === 'electron' && name.startsWith('e ')) continue; // no tabs
    await arm();
    const st0 = state('plain');
    if (!st0.im && !st0.value.endsWith('ques')) { record(`${browserName}: ${name}: the text stays as typed`, false, 'the word did not show to leave'); continue; }
    await act();
    await sleep(1200);
    const st = state('plain');
    record(`${browserName}: ${name}: the text stays as typed`, st.value === 'Hello ques', `[${st.value}]${st.im ? ` (pre-edit [${st.im}] still drawn)` : ''}`);
  }
});

for (const [name, delay] of [['slow', 160], ['normal', 70], ['quick', 25], ['fast', 8]]) {
  await scenario(`gbox-${name}`, async () => {
    await openBrowser();
    await focusBox('gbox');
    const a = await typeInto('gbox', WORD, delay, 1500, 'page');
    record(`grayling/web box, typed at ${delay} ms: only the page's grey text shows`, a.pageEver && !a.imEver && a.bothMs === 0, `page ${a.pageEver ? `[${a.finalPage}]` : 'never'}, input method ${a.imEver ? `showed (${a.bothText || `[${a.finalIm}]`}, both ${a.bothMs} ms)` : 'never'}`);
    // Tab is for a word that shows: the page asks the host after the burst and the answer may take a moment (a loaded machine, the host's first answers): wait for it (up to 3 s) and say how long.
    const t0 = Date.now();
    while (!analyse('gbox', a.since).finalPage && Date.now() - t0 < 3000) await sleep(100);
    const waited = Date.now() - t0;
    const shown = !!analyse('gbox', a.since).finalPage;
    await key('Tab');
    await sleep(700);
    timeline('gbox', a.since);
    record(`grayling/web box, typed at ${delay} ms: Tab inserts the word once`, lastValue('gbox') === TAKEN_PAGE, `[${lastValue('gbox')}]${shown ? (waited > 100 ? ` (the page's word showed after ${waited} ms more)` : '') : ' (the page showed no word to take, even after 3 s: not Tab)'}`);
  });
}

await scenario('first', async () => {
  // The very first letters, at once, before the page has had any answer (a fresh page and a fresh host: no request has been made).
  await openBrowser();
  await focusBox('gbox');
  const a = await typeInto('gbox', WORD, 20, 2000, 'page');
  record('grayling/web box, the first letters typed at once: only the page shows', a.pageEver && !a.imEver && a.bothMs === 0, `page ${a.pageEver ? `[${a.finalPage}]` : 'never'}, input method ${a.imEver ? `showed (${a.bothText}, both ${a.bothMs} ms)` : 'never'}`);
  await key('Tab');
  await sleep(700);
  record('grayling/web box, the first letters: Tab inserts once', lastValue('gbox') === TAKEN_PAGE, `[${lastValue('gbox')}]`);
  // The space Tab added is taken back when punctuation is typed next.
  await key('comma');
  await sleep(700);
  record('grayling/web box: a comma typed after the space Tab added takes it back', lastValue('gbox') === 'Please send me your question,', `[${lastValue('gbox')}]`);
});

await scenario('focus', async () => {
  // Focus lost (to the plain box and to nothing) and back.
  await openBrowser();
  await focusBox('gbox');
  await typeText('Dear Anna, thank you for your ques', 40);
  await sleep(1200);
  await focusBox('plain');
  await sleep(300);
  await focusBox('gbox');
  const since = Date.now();
  await sleep(1200);
  const a = analyse('gbox', since);
  record('grayling/web box, the focus lost and back: only the page shows', !a.imEver && a.bothMs === 0, `input method ${a.imEver ? `showed (${a.bothText})` : 'never'}`);
  await key('Tab');
  await sleep(700);
  const v = lastValue('gbox');
  record('grayling/web box, the focus lost and back: Tab inserts once', /question ?$/.test(v) && !/questionquestion|tiontion/.test(v), `[${v}]`);
});

await scenario('elsewhere', async () => {
  // A browser has one input context for all the boxes of a page: after a `grayling/web` box (where the page's own grey text shows and the input
  // method is told to leave the box) a plain textarea of the same page must get the input method's grey text, without the window losing the focus.
  await openBrowser();
  await focusBox('gbox');
  const g = await typeInto('gbox', WORD, 70);
  record('elsewhere: in the grayling/web box only the page shows', g.pageEver && !g.imEver, `page ${g.pageEver ? `[${g.finalPage}]` : 'never'}, input method ${g.imEver ? 'showed' : 'never'}`);
  await key('Tab');
  await sleep(700);
  await focusBox('plain');
  const a = await typeInto('plain', 'Dear Anna, thank you for your ques', 70, 2000, 'im');
  record('elsewhere: the plain box of the same page, next: the input method shows its grey text', (popupMode || (a.imEver && a.finalIm.startsWith(GREY))), `pre-edit [${a.finalIm}]`);
  await key('Tab');
  await sleep(700);
  record('elsewhere: and Tab puts the word in once', /question ?$/.test(lastValue('plain')) && !/questionquestion|tiontion/.test(lastValue('plain')), `[${lastValue('plain')}]`);
});

await scenario('claim', async () => {
  // A window of a program that has claimed its boxes (Hydor: WM_CLASS hydor): the input method says nothing there.
  const { connect } = await import(new URL(`file://${path.join(pkgDir, 'dist/node/index.js')}`).href);
  const g = await connect({ client: 'hydor', instance: '', clientVersion: '0.125.0', env, install: { progress() {} } });
  await g.claim([{ bundle: 'com.hydor.app', exe: 'Hydor', wmClass: 'hydor' }]);
  await openBrowser(browser === 'firefox' ? ['--class', 'hydor', '--name', 'hydor'] : ['--class=hydor'], '?bare=1');
  await focusBox('plain');
  const a = await typeInto('plain', WORD, 130, 1500, 'im');
  record("a window of a program that claimed its boxes (WM_CLASS hydor): nothing from the input method", !a.imEver, a.imEver ? `showed [${a.finalIm}]` : 'never');
  await g.close();
});

// ---- the end --------------------------------------------------------------------------------------------------------------------------

const failed = results.filter((r) => !r.ok).length;
log(`\nonce-ibus: ${results.length - failed} passed, ${failed} failed`);
if (out) {
  fs.mkdirSync(out, { recursive: true });
  for (const f of ['ibus-daemon.log', 'grayling-http.log', 'browser.log']) try { fs.copyFileSync(path.join(root, f), path.join(out, f)); } catch { /* none */ }
  fs.writeFileSync(path.join(out, 'events.json'), JSON.stringify(events));
}
cleanup();
process.exit(failed ? 1 : 0);
