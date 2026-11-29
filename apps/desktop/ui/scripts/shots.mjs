// `npm run shots`: every screen, in the dark and the light theme, in the main scenarios; the long words of German and Greek, and Japanese;
// the narrow window and a text size of 200%. Pictures go to apps/desktop/ui/shots (git-ignored); a chosen dozen is copied to docs/shots
// with `npm run shots -- --docs`.
import { copyFileSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { DIST, SIZES, UI, launch, openPage, serve } from './lib.mjs';
import { existsSync } from 'node:fs';

if (!existsSync(join(DIST, 'index.html'))) {
  console.error('Build first: npm run build');
  process.exit(1);
}
const OUT = join(UI, 'shots');
const DOCS = join(UI, '..', '..', '..', 'docs', 'shots');
rmSync(OUT, { recursive: true, force: true });
mkdirSync(OUT, { recursive: true });

const only = process.argv.find((a) => a.startsWith('--only='))?.slice(7);

/** The pictures: name, how to open, what to do before the picture is taken. */
const shots = [];
const add = (name, o, steps = []) => shots.push({ name, o, steps });

const press = (label) => async (page) => page.getByRole('button', { name: label, exact: true }).first().click();
const clickText = (text) => async (page) => page.getByText(text, { exact: true }).first().click();
const next = async (page) => page.locator('.welcome-foot .btn').last().click();
const times = (n, f) => async (page) => {
  for (let i = 0; i < n; i++) await f(page);
};
const settle = async (page) => page.waitForTimeout(250);

const themes = ['dark', 'light'];
for (const theme of themes) {
  // Settings: every page, ready.
  for (const p of ['general', 'suggestions', 'programs', 'learning', 'model', 'about']) add(`settings-${p}-${theme}`, { window: 'settings', scenario: 'ready', page: p, theme });
  // The scenarios on the page that shows them.
  add(`settings-general-setting-up-${theme}`, { window: 'settings', scenario: 'setting-up', theme });
  add(`settings-general-paused-${theme}`, { window: 'settings', scenario: 'paused', theme });
  add(`settings-general-screen-reader-${theme}`, { window: 'settings', scenario: 'screen-reader', theme });
  add(`settings-suggestions-screen-reader-${theme}`, { window: 'settings', scenario: 'screen-reader', page: 'suggestions', theme }, [async (page) => page.locator('[data-target="screen-reader"]').scrollIntoViewIfNeeded()]);
  add(`settings-general-learning-${theme}`, { window: 'settings', scenario: 'learning', theme });
  add(`settings-learning-learning-${theme}`, { window: 'settings', scenario: 'learning', page: 'learning', theme });
  add(`settings-general-failed-${theme}`, { window: 'settings', scenario: 'failed', theme });
  add(`settings-general-host-gone-${theme}`, { window: 'settings', scenario: 'host-gone', theme });
  add(`settings-model-host-gone-${theme}`, { window: 'settings', scenario: 'host-gone', page: 'model', theme });
  add(`settings-model-no-llm-${theme}`, { window: 'settings', scenario: 'no-llm', page: 'model', theme });
  add(`settings-general-update-${theme}`, { window: 'settings', scenario: 'update', theme });
  add(`settings-general-problem-${theme}`, { window: 'settings', scenario: 'problem', theme });
  add(`settings-general-first-mac-${theme}`, { window: 'settings', scenario: 'first-mac', theme });
  add(`settings-general-first-linux-${theme}`, { window: 'settings', scenario: 'first-linux', theme });
  add(`settings-programs-windows-${theme}`, { window: 'settings', scenario: 'ready', platform: 'windows', page: 'programs', theme });
  add(`settings-learning-bag-${theme}`, { window: 'settings', scenario: 'bag', page: 'learning', theme });
  add(`settings-sentences-bag-${theme}`, { window: 'settings', scenario: 'bag', page: 'learning', theme }, [press('Show the sentences'), settle]);

  // The welcome.
  add(`welcome-1-hello-${theme}`, { window: 'welcome', scenario: 'first-mac', theme });
  add(`welcome-2-words-${theme}`, { window: 'welcome', scenario: 'first-mac', theme }, [next]);
  add(`welcome-3-allow-mac-${theme}`, { window: 'welcome', scenario: 'first-mac', theme }, [times(2, next)]);
  add(`welcome-3-allow-mac-given-${theme}`, { window: 'welcome', scenario: 'first-mac', theme }, [times(2, next), press('Allow…'), (p) => p.waitForSelector('.allow-state .ok'), settle]);
  add(`welcome-3-allow-mac-predictions-off-${theme}`, { window: 'welcome', scenario: 'first-mac', theme }, [times(2, next), press('Allow…'), press('Turn macOS’s off'), settle]);
  add(`settings-general-mac-predictions-${theme}`, { window: 'settings', scenario: 'ready', platform: 'macos', theme });
  add(`settings-programs-own-suggestions-${theme}`, { window: 'settings', scenario: 'ready', platform: 'macos', page: 'programs', theme });
  add(`welcome-3-allow-linux-${theme}`, { window: 'welcome', scenario: 'first-linux', theme }, [times(2, next)]);
  add(`welcome-4-ready-windows-${theme}`, { window: 'welcome', scenario: 'first-windows', theme }, [times(2, next)]);
  add(`welcome-4-setting-up-${theme}`, { window: 'welcome', scenario: 'first-windows', status: 'setting-up', theme }, [times(2, next)]);
  add(`welcome-4-ready-done-${theme}`, { window: 'welcome', scenario: 'first-windows', status: 'ready', theme }, [times(2, next), (p) => p.getByRole('button', { name: 'A word', exact: true }).click(), (p) => p.keyboard.type('mu'), (p) => p.waitForTimeout(500)]);
  add(`welcome-4-typo-${theme}`, { window: 'welcome', scenario: 'first-windows', status: 'ready', theme }, [times(2, next), (p) => p.getByRole('button', { name: 'A typo', exact: true }).click(), (p) => p.keyboard.type(' '), (p) => p.waitForTimeout(500)]);
  add(`welcome-4-failed-${theme}`, { window: 'welcome', scenario: 'first-windows', status: 'failed', theme }, [times(2, next)]);
}

// The narrow window and a text size of 200%.
for (const theme of themes) {
  for (const p of ['general', 'suggestions', 'programs', 'learning']) add(`narrow-settings-${p}-${theme}`, { window: 'settings', scenario: 'ready', page: p, theme, size: SIZES.narrow });
  add(`scale2-settings-general-${theme}`, { window: 'settings', scenario: 'learning', theme, scale: 2 });
  add(`scale2-settings-suggestions-${theme}`, { window: 'settings', scenario: 'ready', page: 'suggestions', theme, scale: 2 });
  add(`scale2-narrow-general-${theme}`, { window: 'settings', scenario: 'ready', theme, scale: 2, size: SIZES.narrow });
  add(`scale2-welcome-hello-${theme}`, { window: 'welcome', scenario: 'first-mac', theme, scale: 2 });
  add(`scale2-welcome-words-${theme}`, { window: 'welcome', scenario: 'first-mac', theme, scale: 2 }, [next]);
  add(`scale2-welcome-ready-${theme}`, { window: 'welcome', scenario: 'first-windows', theme, scale: 2 }, [times(2, next)]);
}
// Long words, and no spaces: German, Greek, Japanese (and the others, in the dark theme, for the welcome's first step).
for (const lang of ['de', 'el', 'ja']) {
  add(`lang-${lang}-welcome-hello`, { window: 'welcome', scenario: 'first-mac', lang });
  add(`lang-${lang}-welcome-words`, { window: 'welcome', scenario: 'first-mac', lang }, [next]);
  add(`lang-${lang}-welcome-allow`, { window: 'welcome', scenario: 'first-mac', lang }, [times(2, next)]);
  add(`lang-${lang}-welcome-ready`, { window: 'welcome', scenario: 'first-windows', lang }, [times(2, next)]);
  add(`lang-${lang}-settings-general`, { window: 'settings', scenario: 'learning', lang });
  add(`lang-${lang}-settings-suggestions`, { window: 'settings', scenario: 'ready', page: 'suggestions', lang });
  add(`lang-${lang}-settings-learning`, { window: 'settings', scenario: 'bag', page: 'learning', lang });
  add(`lang-${lang}-settings-model`, { window: 'settings', scenario: 'no-llm', page: 'model', lang });
  add(`lang-${lang}-narrow-programs`, { window: 'settings', scenario: 'ready', page: 'programs', lang, size: SIZES.narrow });
}
for (const lang of ['es', 'fr', 'pt', 'zh']) {
  add(`lang-${lang}-welcome-words`, { window: 'welcome', scenario: 'first-mac', lang }, [next]);
  add(`lang-${lang}-settings-general`, { window: 'settings', scenario: 'learning', lang });
}

const server = await serve();
const browser = await launch();
let bad = 0;
const todo = only ? shots.filter((s) => s.name.includes(only)) : shots;
for (const s of todo) {
  const { page, context, problems } = await openPage(browser, server.port, s.o);
  try {
    for (const step of s.steps) await step(page);
    await page.waitForTimeout(350);
    // Whatever scrolls sideways, or is cut off, is a fault.
    const faults = await page.evaluate(() => {
      const out = [];
      const de = document.documentElement;
      if (de.scrollWidth > de.clientWidth + 1) out.push(`the page scrolls sideways (${de.scrollWidth} > ${de.clientWidth})`);
      for (const el of document.querySelectorAll('.main, .welcome-main, .side')) if (el.scrollWidth > el.clientWidth + 1) out.push(`${el.className} scrolls sideways (${el.scrollWidth} > ${el.clientWidth})`);
      for (const el of document.querySelectorAll('button, .row-label, h1, h2, .stat-value, .seg-opt, .side-item, .kbd, .row-hint')) {
        const r = el.getBoundingClientRect();
        if (r.width && el.scrollWidth > el.clientWidth + 2 && getComputedStyle(el).overflow !== 'visible') out.push(`${el.tagName}.${el.className} is clipped: “${(el.textContent || '').slice(0, 40)}”`);
        if (r.width && (r.right > innerWidth + 1 || r.left < -1) && !el.closest('.skip')) out.push(`${el.tagName}.${el.className} leaves the window: “${(el.textContent || '').slice(0, 40)}”`);
      }
      out.push(...window.__violations.map((v) => `CSP: ${v}`));
      return out;
    });
    for (const f of [...faults, ...problems]) {
      console.log(`  ! ${s.name}: ${f}`);
      bad++;
    }
    await page.screenshot({ path: join(OUT, `${s.name}.png`) });
    // A page that scrolls: the rest of it too.
    const more = await page.evaluate(() => {
      const el = document.querySelector('.main, .welcome-main');
      if (!el || el.scrollHeight <= el.clientHeight + 4) return false;
      el.scrollTop = el.scrollHeight;
      return true;
    });
    if (more) {
      await page.waitForTimeout(100);
      await page.screenshot({ path: join(OUT, `${s.name}~more.png`) });
    }
  } catch (e) {
    console.log(`  ! ${s.name}: ${e.message.split('\n')[0]}`);
    bad++;
  } finally {
    await context.close();
  }
}
await browser.close();
await server.close();
console.log(`${todo.length} pictures in ${OUT}${bad ? `, ${bad} faults` : ''}`);

if (process.argv.includes('--docs')) {
  const chosen = JSON.parse(readFileSync(join(UI, 'scripts', 'docs-shots.json'), 'utf8'));
  mkdirSync(DOCS, { recursive: true });
  for (const n of chosen) copyFileSync(join(OUT, `${n}.png`), join(DOCS, `${n}.png`));
  console.log(`${chosen.length} copied to ${DOCS}`);
}
process.exit(bad ? 1 : 0);
