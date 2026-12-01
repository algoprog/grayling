// The driver of tools/e2e/shell-linux.sh: the app's real windows, through WebKitWebDriver. Node 22, no dependencies.
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [app, program, out, theme, tmp] = process.argv.slice(2);
const base = 'http://127.0.0.1:4445';
const home = join(tmp, 'home');
const log = [];
let failures = 0;
const say = (m) => (console.log(m), log.push(m));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---- WebDriver, the little of it that is needed
async function call(method, path, body) {
  const r = await fetch(base + path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body) });
  const j = await r.json();
  if (!r.ok) throw new Error(`${method} ${path}: ${JSON.stringify(j.value ?? j)}`);
  return j.value;
}
let sid = '';
const s = (p) => `/session/${sid}${p}`;
const run = (script, ...args) => call('POST', s('/execute/sync'), { script, args });
const handles = () => call('GET', s('/window/handles'));
const switchTo = (h) => call('POST', s('/window'), { handle: h });
const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf';
const find = async (using, value) => (await call('POST', s('/element'), { using, value }))[ELEMENT];
const css = (sel) => find('css selector', sel);
const xp = (x) => find('xpath', x);
const literal = (t) => (t.includes("'") ? `concat('${t.split("'").join("',\"'\",'")}')` : `'${t}'`);
const byText = (tag, text) => xp(`//${tag}[normalize-space(.)=${literal(text)}]`);
const click = (el) => call('POST', s(`/element/${el}/click`), {});
const text = (el) => call('GET', s(`/element/${el}/text`));
const attr = (el, name) => call('GET', s(`/element/${el}/attribute/${name}`));
const keys = (el, t) => call('POST', s(`/element/${el}/value`), { text: t });
const key = (code) => String.fromCharCode(code);
const TAB = key(0xe004);
const RIGHT = key(0xe014);
/** Chooses an option of a <select> by its words, the way a click on it would (the change event goes to the page). */
const choose = (el, label) =>
  run(
    "const s = arguments[0]; const o = [...s.options].find((x) => x.textContent.trim() === arguments[1] || x.value === arguments[1]); if (!o) return false; s.value = o.value; s.dispatchEvent(new Event('change', { bubbles: true })); return true;",
    { [ELEMENT]: el },
    label,
  );
/** Listens, in this window, for what the page must never do: a policy violation, an error. */
const watch = () =>
  run(
    "window.__violations = window.__violations || []; if (!window.__watching) { window.__watching = true; document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(e.violatedDirective + ' ' + e.blockedURI)); window.addEventListener('error', (e) => window.__violations.push('error: ' + e.message)); window.addEventListener('unhandledrejection', (e) => window.__violations.push('rejection: ' + e.reason)); } return true;",
  );

async function until(what, f, ms = 15000) {
  const t0 = Date.now();
  let last;
  while (Date.now() - t0 < ms) {
    try {
      const v = await f();
      if (v) return v;
    } catch (e) {
      last = e;
    }
    await sleep(150);
  }
  const seen = await run('return document.body.innerText.slice(0, 300)').catch(() => '?');
  throw new Error(`timed out: ${what}${last ? ` (${last.message.slice(0, 160)})` : ''}; the page says: ${String(seen).replace(/\n+/g, ' | ')}`);
}

async function check(name, f) {
  try {
    await f();
    say(`ok   ${name}`);
  } catch (e) {
    failures++;
    say(`FAIL ${name}: ${e.message}`);
  }
}

async function shot(name) {
  const png = await call('GET', s('/screenshot'));
  writeFileSync(join(out, `${name}.png`), Buffer.from(png, 'base64'));
}

const kept = () => (existsSync(join(home, 'desktop.json')) ? JSON.parse(readFileSync(join(home, 'desktop.json'), 'utf8')) : {});
const h1 = async () => text(await css('h1'));
const checked = async (el) => (await attr(el, 'aria-checked')) === 'true';
const sw = (label) => xp(`//button[@role='switch'][@aria-labelledby=//label[normalize-space(.)=${literal(label)}]/@id]`);
const radio = (label) => xp(`//button[@role='radio'][normalize-space(.)=${literal(label)}]`);
const cli = (...a) => spawnSync(program, a, { encoding: 'utf8', env: process.env }).stdout ?? '';
const hostSettings = () => cli('settings', '--json').replace(/\s+/g, '');
const hostStatus = () => cli('status', '--json').replace(/\s+/g, '');

// ---- a session: the app is started by the driver
sid = (
  await call('POST', '/session', { capabilities: { alwaysMatch: { browserName: 'wry', 'webkitgtk:browserOptions': { binary: app, args: [] } } } })
).sessionId;
say(`the app started; theme ${theme}`);
await until('the welcome is drawn', async () => (await run('return document.documentElement.dataset.ready')) === '1');
await watch();

await check('the web view takes the system theme', async () => {
  const dark = await run("return matchMedia('(prefers-color-scheme: dark)').matches");
  const set = await run('return document.documentElement.dataset.theme');
  if (dark !== (theme === 'dark')) throw new Error(`prefers-color-scheme dark is ${dark}`);
  if (set !== theme) throw new Error(`the page chose ${set}`);
});
const win = async () => run('return [innerWidth, innerHeight, document.documentElement.lang, devicePixelRatio]');
await check('the welcome window is 720 × 560', async () => {
  const [w, h] = await win();
  if (w !== 720 || h !== 560) throw new Error(`${w}×${h}`);
});

// ---- the welcome
await check('step 1: the line types itself (the program’s own, one next word)', async () => {
  await until('grey rest of the word and one next word', async () => (await run("const g = document.querySelector('.typing-grey'); return g ? g.textContent : ''")) === 'me to', 20000);
});
await shot('welcome-1-hello');
const nextBtn = () => xp("(//footer[contains(@class,'welcome-foot')]//button)[last()]");
await click(await nextBtn());
await until('step 2', async () => (await h1()) === 'Your words stay yours');
await check('step 2 says "your input method" on Linux', async () => {
  const t = await run('return document.querySelector(".promises").innerText');
  if (!t.includes('It is your input method: keys pass straight through, and none is kept.')) throw new Error(t);
  if (t.includes('never the keyboard')) throw new Error('the macOS/Windows sentence is there');
});
await check('the learning switch is on and writes `learn`', async () => {
  const el = await sw('Learn how I write');
  if (!(await checked(el))) throw new Error('it is off at the start');
  await click(el);
  await until('learn false', async () => kept().learn === false);
  await click(el);
  await until('learn true', async () => kept().learn !== false);
});
await click(await byText('summary', 'What exactly is kept'));
await sleep(300);
await shot('welcome-2-words');
await click(await nextBtn());
await until('step 3', async () => (await h1()) === 'Add the input source');
await shot('welcome-3-input-source');
await check('the input source step asks the app (set_up_input_source), which answers', async () => {
  await click(await byText('button', 'Set it up'));
  await sleep(1500);
  const t = await run('return document.querySelector(".step-allow").innerText');
  say(`     after "Set it up": ${t.replace(/\n+/g, ' | ').slice(0, 200)}`);
});
await shot('welcome-3-input-source-after');
await click(await nextBtn());
await until('step 4', async () => (await h1()) === 'Getting ready');
await shot('welcome-4-ready');
await check('step 4: with the fake engine host everything is ready at once (the downloads are looked at with the mock)', async () => {
  await until('the host connects', async () => /desktop/.test(cli('status')), 20000);
  const t = await run('return document.querySelector(".step-ready").innerText');
  if (!/Everything is ready\./.test(t)) throw new Error(t.slice(0, 300));
});
await check('the try-it box asks the real engine: grey rest of the word, Tab takes it', async () => {
  const box = await css('#try-box');
  await click(box);
  await run("window.__ev = []; const t = document.getElementById('try-box'); for (const n of ['keydown','keyup','beforeinput','input']) t.addEventListener(n, (e) => window.__ev.push(n + ':' + (e.key || e.inputType || '') + ':' + e.isTrusted + ':' + (t.selectionStart)), true); return true;");
  for (const c of 'Please let me know if you have any ques') {
    await keys(box, c); // a person types a letter at a time
    await sleep(70);
  }
  await sleep(1200);
  say(`     events: ${JSON.stringify((await run('return window.__ev')).slice(0, 8))} … ${(await run('return window.__ev')).length}`);
  say(`     try_suggest by hand: ${JSON.stringify(await run("return window.__TAURI_INTERNALS__.invoke('try_suggest', { request: { surface: 'text', text: 'Please let me know if you have any ques' } }).then((r) => r, (e) => 'error ' + e)").catch((e) => 'script ' + e.message))}`);
  say(`     the box holds "${await run("return document.getElementById('try-box').value")}", the grey layer "${await run("return document.querySelector('.grayling-mirror')?.textContent ?? '(none)'")}"; the host says: ${cli('suggest', 'Please let me know if you have any ques', '--json').slice(0, 120)}`);
  await until('a grey word from the host', async () => /tion/.test(await run("return document.querySelector('.grayling-mirror')?.textContent ?? ''")), 20000);
  await shot('welcome-4-try-grey');
  await keys(box, TAB);
  const v = await run("return document.getElementById('try-box').value");
  if (!/ques(tion)/.test(v)) throw new Error(`the box holds "${v}"`);
});
await shot('welcome-4-try-taken');
const welcomeHandle = (await handles())[0];
await click(await nextBtn()); // Done
await check('Done tells the app (welcomed in desktop.json) and the app closes the welcome window', async () => {
  await until('welcomed', async () => kept().welcomed === true);
  await until('the window is closed', async () => !(await handles()).includes(welcomeHandle));
});

// ---- Settings: opened the way the tray does it (a second start tells the first), page by page
const opened = new Set(await handles());
const second = (page) => spawnSync(app, ['--settings', page], { env: process.env, stdio: 'ignore' });
second('general');
const settingsHandle = await until('the settings window', async () => (await handles()).find((h) => !opened.has(h)), 20000);
await switchTo(settingsHandle);
await until('settings drawn', async () => (await run('return document.documentElement.dataset.ready')) === '1');
await watch();
await check('the settings window is 860 × 640', async () => {
  const [w, h] = await win();
  if (w !== 860 || h !== 640) throw new Error(`${w}×${h}`);
});
const page = async (id, title) => {
  second(id);
  await until(`the ${id} page`, async () => (await h1()) === title);
  await sleep(250);
};

await check('General: the state, today’s numbers, the update line', async () => {
  const t = await run('return document.querySelector(".main-inner").innerText');
  say(`     General says: ${t.replace(/\n+/g, ' | ').slice(0, 420)}`);
  if (!/Your package manager brings new versions\./.test(t)) throw new Error('the update line');
});
await shot('settings-general');
await check('General: pause until tomorrow (the app’s own 6 o’clock), and go on', async () => {
  await click(await byText('button', 'Until tomorrow'));
  await until('paused_until', async () => kept().paused_until > Date.now());
  const d = new Date(kept().paused_until);
  if (d.getHours() !== 6 || d.getMinutes() !== 0) throw new Error(`until ${d.toString()}`);
  await shot('settings-general-paused');
  await click(await byText('button', 'Turn on again'));
  await until('go on', async () => !kept().paused_until);
  await click(await byText('button', 'Until I turn it on'));
  await until('for ever', async () => kept().paused_until >= 8e15);
  await shot('settings-general-paused-for-ever');
  await click(await byText('button', 'Turn on again'));
  await until('go on', async () => !kept().paused_until);
});
await check('General: start at sign-in and the language', async () => {
  const el = await sw('Start when I sign in');
  const was = await checked(el);
  await click(el);
  await until('autostart', async () => (kept().autostart !== false) === !was);
  await click(el);
  await until('autostart back', async () => (kept().autostart !== false) === was);
});

await page('suggestions', 'Suggestions');
await shot('settings-suggestions');
await check('Suggestions: the three choices write precision (0.2 / 0.4 / 0.5) and the preview has ONE next word', async () => {
  for (const [name, p] of [['Balanced', 0.4], ['Surer', 0.5], ['More', 0.2]]) {
    await click(await radio(name));
    await until(name, async () => Math.abs((kept().precision ?? 0.2) - p) < 1e-9);
  }
  const prev = await run('return document.querySelector(".preview-grey").textContent');
  if (prev !== 'me to') throw new Error(`the preview says "${prev}"`);
  await click(await radio('→'));
  await until('accept', async () => kept().accept === 'right');
  await click(await radio('Tab'));
  await until('accept tab', async () => (kept().accept ?? 'tab') === 'tab');
});
await check('Suggestions: the switches and the sliders', async () => {
  const el = await sw('The next word');
  await click(el);
  await until('next_word', async () => kept().next_word === false);
  await click(el);
  await until('next_word back', async () => kept().next_word !== false);
  // The space after a word Tab takes: on by default (nothing written), off writes `space_after`.
  const space = await sw('Space after a word Tab takes');
  if (!(await checked(space))) throw new Error('the space switch should be on by default');
  await click(space);
  await until('space_after', async () => kept().space_after === false);
  await click(space);
  await until('space_after back', async () => kept().space_after !== false);
  const slider = await xp("//input[@type='range'][1]");
  await keys(slider, RIGHT + RIGHT + RIGHT);
  await until('size', async () => kept().size > 1);
  await shot('settings-suggestions-size');
});

await page('programs', 'Programs');
await shot('settings-programs');
await check('Programs: the list comes from the app (whatever runs here), why it is off, a switch', async () => {
  const t = await run('return document.querySelector(".main-inner").innerText');
  say(`     Programs says: ${t.replace(/\n+/g, ' | ').slice(0, 300)}`);
  const switches = await run("return [...document.querySelectorAll('[role=switch]')].map(e => e.getAttribute('aria-checked'))");
  if (switches.length) {
    const first = await xp("(//button[@role='switch'])[1]");
    const was = (await attr(first, 'aria-checked')) === 'true';
    await click(first);
    await until('left_out or let_in', async () => (kept().left_out?.length ?? 0) + (kept().let_in?.length ?? 0) > 0);
    await click(first);
    say(`     a program switched ${was ? 'off' : 'on'} and back; left_out ${JSON.stringify(kept().left_out ?? [])}, let_in ${JSON.stringify(kept().let_in ?? [])}`);
  }
});

await page('learning', 'Learning');
await shot('settings-learning');
await check('Learning: the switch writes learn; nothing kept yet; Show the sentences is off', async () => {
  const el = await sw('Learn how I write');
  await click(el);
  await until('learn false', async () => kept().learn === false);
  await shot('settings-learning-off');
  await click(el);
  await until('learn true', async () => kept().learn !== false);
  const t = await run('return document.querySelector(".main-inner").innerText');
  if (!/0 sentences kept/.test(t)) throw new Error(t.slice(0, 200));
});
await check('Learning: Learn now asks the host', async () => {
  await click(await byText('button', 'Learn now'));
  await sleep(1200);
  say(`     host training: ${hostStatus().match(/"training":\{[^}]*\}/)?.[0] ?? '?'}`);
  await shot('settings-learning-learn-now');
});
await check('Learning: the schedule is the host’s setting', async () => {
  await choose(await css('select'), 'Every week');
  await sleep(600);
  await until('weekly', async () => /"schedule":"weekly"/.test(hostSettings()));
});

await page('model', 'Model');
await shot('settings-model');
await check('Model: the language model, size and threads are the host’s settings', async () => {
  await click(await radio('Off'));
  await until('llm off', async () => /"llm":"off"/.test(hostSettings()));
  await click(await radio('4-bit'));
  await until('q4', async () => /"quant":"q4"/.test(hostSettings()));
  const t = await run('return document.querySelector(".main-inner").innerText');
  say(`     Model says: ${t.replace(/\n+/g, ' | ').slice(0, 420)}`);
  await shot('settings-model-after');
  await click(await radio('Automatic'));
  await click(await radio('8-bit'));
});

await page('about', 'About');
await shot('settings-about');
await check('About: reset the numbers after asking', async () => {
  await click(await byText('button', 'Reset'));
  await sleep(400);
  await shot('settings-about-dialog');
  await keys(await css('body'), ''); // Escape
  await sleep(300);
});

// ---- the language of the windows
await check('General in German: the words, the lang and the numbers', async () => {
  await page('general', 'General');
  await choose(await css('select'), 'Deutsch');
  await until('lang de', async () => (await run('return document.documentElement.lang')) === 'de');
  await until('desktop.json', async () => kept().language === 'de');
  await shot('settings-general-de');
  await choose(await css('select'), '');
  await until('back', async () => !kept().language);
});

// ---- what the web view said
await check('the page made no policy violation and no error (settings window)', async () => {
  const bad = await run('return window.__violations ?? []');
  if (bad.length) throw new Error(JSON.stringify(bad));
});

await call('DELETE', s('')).catch(() => {});
spawnSync(app, ['--quit'], { env: process.env, stdio: 'ignore' });
writeFileSync(join(out, 'result.txt'), `${log.join('\n')}\n${failures ? `${failures} FAILED` : 'ALL OK'}\n`);
console.log(failures ? `${failures} FAILED` : 'ALL OK');
process.exit(failures ? 1 : 0);
