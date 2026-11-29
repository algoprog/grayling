// The film: node film.mjs <dark|light> <outDir> [--dry]
//
// Types the lines of film.json into the demo page (the real grayling/web text box, answered by the real engine through
// `grayling http`), and takes a picture whenever something on the screen changes. Time is virtual: each picture is given the
// length it would have had at a human's pace, so the film does not depend on how fast the engine or this computer is. Each key
// goes to the real box; the engine's answer is held back while the picture "before" is taken, then let in for the picture "after".
// Writes <outDir>/f00001.png … and <outDir>/timeline.json ([{ file, ms }], identical pictures merged) and takes.json (what was taken).
import { mkdirSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { join } from 'node:path';
import { sleep, withPage } from './lib.mjs';

const theme = process.argv[2] === 'light' ? 'light' : 'dark';
const outDir = process.argv[3] ?? `film-${theme}`;
const dry = process.argv.includes('--dry');
const script = JSON.parse(readFileSync(process.env.FILM ?? new URL('film.json', import.meta.url), 'utf8'));
const W = 800, H = 450, STEP = 40; // CSS pixels; the longest a moving picture is held (25 pictures a second)

// A small seeded random generator, so that the same film is typed twice (dark and light) and again tomorrow.
let seed = script.seed ?? 1;
const rand = () => ((seed = (seed + 0x6d2b79f5) | 0), ((t) => ((t = Math.imul(t ^ (t >>> 15), t | 1)), (t ^= t + Math.imul(t ^ (t >>> 7), t | 61)), ((t ^ (t >>> 14)) >>> 0) / 4294967296))(seed));
const between = (a, b) => a + rand() * (b - a);
const ease = (p) => p * p * (3 - 2 * p);
const easeOut = (p) => 1 - (1 - p) ** 2;
const clamp01 = (p) => Math.max(0, Math.min(1, p));

if (!dry) (rmSync(outDir, { recursive: true, force: true }), mkdirSync(outDir, { recursive: true }));

await withPage({ width: W, height: H, theme }, async (page) => {
  // ---- the pictures ----
  let vt = 0; // virtual time, ms
  const frames = [];
  let lastHash = '';
  let n = 0;
  const shot = async (ms) => {
    if (dry) return void (vt += 0);
    const buf = await page.screenshot({ type: 'png', animations: 'disabled', caret: 'hide' });
    const h = createHash('md5').update(buf).digest('hex');
    if (h === lastHash && frames.length) frames[frames.length - 1].ms += ms;
    else {
      const file = `f${String(++n).padStart(5, '0')}.png`;
      writeFileSync(join(outDir, file), buf);
      frames.push({ file, ms });
      lastHash = h;
    }
  };

  // ---- what is happening on the screen, as functions of virtual time ----
  const fx = {
    opac: {}, // card id -> opacity at rest
    fade: null, // { from, to, at, ms }
    caretId: null,
    lastKeyAt: -1e9,
    caretHideUntil: 0,
    capAt: null,
    ghost: null, // { id, from, to, at }
    counter: { from: 0, to: 0, at: -1e9 },
    chipAt: null,
  };
  const GHOST_MS = 120, CAP_MS = 540, COUNT_MS = 200, CHIP_MS = 120;

  const stateAt = (t) => {
    const s = { animating: false, nextToggle: Infinity };
    s.opac = { ...fx.opac };
    if (fx.fade) {
      const p = clamp01((t - fx.fade.at) / fx.fade.ms);
      // the old card goes first and the new one comes in as it leaves, so that their lines hardly show over each other
      s.opac[fx.fade.from] = 1 - ease(clamp01(p / 0.6));
      s.opac[fx.fade.to] = ease(clamp01((p - 0.4) / 0.6));
      s.animating = true;
    }
    // the caret: solid for half a second after a key, then it blinks; not while one card fades into another
    s.caretOn = false;
    if (fx.caretId && !fx.fade && t >= fx.caretHideUntil) {
      const since = t - fx.lastKeyAt;
      if (since < 500) (s.caretOn = true), (s.nextToggle = fx.lastKeyAt + 500);
      else {
        const k = Math.floor((since - 500) / 530);
        s.caretOn = k % 2 === 0;
        s.nextToggle = fx.lastKeyAt + 500 + (k + 1) * 530;
      }
    }
    if (t < fx.caretHideUntil) s.nextToggle = Math.min(s.nextToggle, fx.caretHideUntil);
    s.cap = fx.capAt != null && t - fx.capAt < CAP_MS ? t - fx.capAt : null;
    if (s.cap != null) s.animating = true;
    s.ghost = null;
    if (fx.ghost && t - fx.ghost.at < GHOST_MS) (s.ghost = { ...fx.ghost, p: easeOut(clamp01((t - fx.ghost.at) / GHOST_MS)) }), (s.animating = true);
    const cp = clamp01((t - fx.counter.at) / COUNT_MS);
    s.counter = cp < 1 ? [fx.counter.from, 1 - ease(cp), fx.counter.to, ease(cp)] : [fx.counter.to, 1, '', 0];
    if (cp < 1) s.animating = true;
    s.chipP = fx.chipAt != null && t - fx.chipAt < CHIP_MS ? clamp01((t - fx.chipAt) / CHIP_MS) : null;
    if (s.chipP != null) s.animating = true;
    s.veil = !!s.ghost;
    return s;
  };

  const draw = (s) =>
    page.evaluate((s) => {
      const d = window.demo;
      for (const [id, o] of Object.entries(s.opac)) d.show(id, o);
      d.veil(s.veil);
      d.cap(s.cap);
      d.counter(...s.counter);
      if (s.ghost) d.ghost(s.ghost.id, s.ghost.from, s.ghost.to, s.ghost.p);
      else d.ghost('', 0, 0, null);
      if (s.chipP != null) d.chipIn(s.chipP);
      d.caret(s.caretId ?? '', false);
      if (s.caretOn) d.caret(s.caretId, true);
    }, { ...s, caretId: fx.caretId });

  const advanceTo = async (t) => {
    while (vt < t - 0.5) {
      const s = stateAt(vt);
      const step = Math.max(1, Math.min(t - vt, s.animating ? STEP : Infinity, s.nextToggle - vt));
      if (!dry) {
        await draw(s);
        await shot(step);
      }
      vt += step;
    }
  };

  // ---- the box and the engine ----
  const raf = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const waitReady = async () => {
    const t0 = Date.now();
    for (;;) {
      const s = await page.evaluate(() => window.demo.status());
      if (s.held > 0) return { held: true, lat: s.heldMs };
      if (s.busy === 0 && s.sinceLast > 150 && s.sinceInput > 150) return { held: false };
      if (Date.now() - t0 > 8000) throw new Error('the engine did not answer');
      await sleep(15);
    }
  };
  const release = async () => {
    await page.evaluate(() => window.demo.hold(false));
    await raf();
    await page.evaluate(() => window.demo.hold(true));
  };
  const seen = () => page.evaluate(() => window.demo.seen());
  const boxValue = (id) => page.evaluate((id) => window.demo.value(id), id);
  const chipVisible = async () => !!(await seen()).chip;

  const human = script.typing ?? { min: 60, max: 110, after_space: 25 };
  const gapAfter = (ch) => between(human.min, human.max) + (/[\s,.;:!?、。]/.test(ch) ? human.after_space : 0);

  const takes = [];
  let saved = 0;
  let sceneName = '';

  /** One real key press, and the time until the next one. */
  const typeChar = async (ch, gap) => {
    const chipBefore = await chipVisible();
    await page.keyboard.type(ch);
    fx.lastKeyAt = vt;
    await raf();
    const end = vt + gap;
    await stagesWithChip(end, chipBefore);
  };
  // A chip that was not there is drawn fading in from the moment it appears (the box's own animation is off in this page).
  const stagesWithChip = async (end, chipBefore) => {
    let had = chipBefore;
    for (;;) {
      const r = await waitReady();
      const span = r.held ? Math.min(Math.max(r.lat, 30), 100, Math.max(0, end - vt)) : Math.max(0, end - vt);
      await advanceTo(vt + span);
      if (!r.held) break;
      await release();
      await raf();
      const now = await chipVisible();
      if (now && !had) fx.chipAt = vt;
      if (!now) fx.chipAt = null;
      had = now;
    }
    await advanceTo(end);
  };

  /** Wait (the grey words, or a chip, show), then press Tab: the word goes grey → text colour, the key cap presses, the count rises. */
  const take = async (id, kind, note) => {
    const before = await seen();
    if (kind === 'word' ? !before.grey : !before.chip) throw new Error(`${sceneName}: nothing to take (${kind}) after "${(await boxValue(id)).slice(-30)}": ${JSON.stringify(before)}`);
    const logs = (await page.evaluate(() => window.demo.log())).filter((l) => l.res && (l.res.word || l.res.fix));
    const pause = between(script.pause?.min ?? 350, script.pause?.max ?? 500);
    await advanceTo(vt + pause);
    fx.chipAt = null;
    const tPressed = vt;
    const text0 = await boxValue(id);
    const caret0 = await page.evaluate((id) => document.querySelector(`#${id} textarea`).selectionStart, id);
    fx.capAt = vt;
    fx.lastKeyAt = vt;
    await page.keyboard.press('Tab');
    await raf();
    const text1 = await boxValue(id);
    const inserted = kind === 'fix' ? 0 : text1.length - text0.length;
    if (kind !== 'fix') {
      if (inserted <= 0) throw new Error(`${sceneName}: Tab put nothing in`);
      fx.ghost = { id, from: caret0, to: caret0 + inserted, at: vt };
      saved += Math.max(0, inserted - 1);
      fx.counter = { from: fx.counter.to, to: saved, at: vt };
    }
    const gap = script.after_tab ? between(script.after_tab.min, script.after_tab.max) : 300;
    await stagesWithChip(vt + gap, false);
    const took = kind === 'fix' ? '' : text1.slice(caret0, caret0 + inserted);
    // The answer that made the grey word: its text + its word is what stands before the caret now (a word typed into is a shorter request's).
    const ctx = text0.slice(0, caret0).slice(-80);
    const now = (text0.slice(0, caret0) + took).slice(-80);
    const lastLog = logs.filter((l) => (kind === 'fix' ? !!l.res.fix && l.text === ctx : !!l.res.word && (l.text + l.res.word).slice(-80) === now)).at(-1);
    takes.push({ scene: sceneName, kind, at: Math.round(tPressed), typed: text0.slice(-40), took: kind === 'fix' ? before.chip : took, grey: before.grey, next: before.next, conf: kind === 'fix' ? lastLog?.res?.fix?.conf : lastLog?.res?.conf, plan: lastLog?.res?.plan, note });
  };

  const crossfade = async (from, to, ms, counterTo) => {
    fx.fade = { from, to, at: vt, ms };
    if (counterTo != null) fx.counter = { from: fx.counter.to, to: counterTo, at: vt };
    await advanceTo(vt + ms);
    fx.opac[from] = 0;
    fx.opac[to] = 1;
    fx.fade = null;
  };

  // ---- set up ----
  await page.evaluate(() => window.demo.hold(true));
  for (const sc of script.scenes) await page.evaluate((c) => window.demo.mount(c), sc.card);
  await page.evaluate((c) => window.demo.mount(c), { ...script.scenes[0].card, id: '_end' });
  for (const sc of script.scenes) fx.opac[sc.card.id] = 0;
  fx.opac._end = 0;
  const first = script.scenes[0].card.id;
  fx.opac[first] = 1;
  fx.caretHideUntil = script.hold_start ?? 900;
  fx.caretId = first;
  await page.evaluate((id) => window.demo.focus(id), first);

  // ---- play ----
  for (let i = 0; i < script.scenes.length; i++) {
    const sc = script.scenes[i];
    const id = sc.card.id;
    sceneName = id;
    if (i === 0) await advanceTo(vt + (script.hold_start ?? 900));
    else {
      const prev = script.scenes[i - 1].card.id;
      fx.caretId = id;
      if (sc.set) await page.evaluate(([id, t, at]) => window.demo.set(id, t, at), [id, sc.set.text, sc.set.at]);
      await page.evaluate((id) => window.demo.focus(id), id);
      await waitReady();
      await release();
      await raf();
      await crossfade(prev, id, script.fade_ms ?? 480);
      fx.lastKeyAt = vt;
      await advanceTo(vt + (sc.hold_in ?? 500));
    }
    if (i === 0) fx.lastKeyAt = vt;
    for (const op of sc.ops) {
      if (typeof op === 'string' && op === 'TAB') await take(id, 'word');
      else if (typeof op === 'string' && op === 'FIX') await take(id, 'fix');
      else if (typeof op === 'string' && op === 'MID') await take(id, 'mid');
      else if (typeof op === 'string') {
        const chars = [...op];
        for (let k = 0; k < chars.length; k++) await typeChar(chars[k], gapAfter(chars[k]));
      } else if (op.wait != null) await advanceTo(vt + op.wait);
      else if (op.mark) {
        if (!dry) {
          const s = stateAt(vt);
          await draw(s);
          const buf = await page.screenshot({ type: 'png', animations: 'disabled', caret: 'hide' });
          writeFileSync(join(outDir, `mark-${op.mark}.png`), buf);
        }
      } else if (op.left != null) {
        for (let k = 0; k < op.left; k++) {
          await page.keyboard.press('ArrowLeft');
          fx.lastKeyAt = vt;
          await stagesWithChip(vt + (op.ms ?? 45), false);
        }
      }
    }
    await advanceTo(vt + (sc.hold_out ?? 400));
    console.log(`scene ${id}: "${await boxValue(id)}" at ${(vt / 1000).toFixed(2)} s`);
  }
  // back to the first picture: the last scene fades into a new card like the first, and the count into 0
  const lastId = script.scenes.at(-1).card.id;
  fx.caretId = null;
  await crossfade(lastId, '_end', script.fade_ms ?? 480, 0);
  await advanceTo(vt + STEP); // the picture it ends in: the same as the first, so that the film starts over without a jump
  const total = vt;
  console.log(`film: ${(total / 1000).toFixed(2)} s, ${frames.length} pictures, ${saved} keys saved, ${takes.length} words taken`);
  if (!dry) {
    writeFileSync(join(outDir, 'timeline.json'), JSON.stringify({ width: W * 2, height: H * 2, frames }, null, 1));
    writeFileSync(join(outDir, 'takes.json'), JSON.stringify(takes, null, 1));
  }
  console.log(JSON.stringify(takes.map((t) => [t.scene, t.kind, t.typed.slice(-14), t.took, +(t.conf ?? 0).toFixed(2)])));
});
