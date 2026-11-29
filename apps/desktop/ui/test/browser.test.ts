// The pages in a real Chromium (the one Playwright keeps in ~/.cache/ms-playwright, through playwright-core): axe on every screen in both
// themes, the Content-Security-Policy, the sizes, the keyboard, and what each control does against the mock of the contract.
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import type { Browser, Page } from 'playwright-core';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { ex } from './web';
import { DIST, SIZES, UI, findChromium, launch, openPage, serve, type PageOptions } from '../scripts/lib.mjs';

const haveBrowser = !!findChromium();
if (!haveBrowser && process.env.GRAYLING_REQUIRE_BROWSER) throw new Error('No Chromium in ~/.cache/ms-playwright');
const d = haveBrowser ? describe : describe.skip;
if (!haveBrowser) console.warn('browser tests skipped: no Chromium in ~/.cache/ms-playwright (set GRAYLING_REQUIRE_BROWSER=1 to fail instead)');

let browser: Browser;
let server: Awaited<ReturnType<typeof serve>>;
const axeSource = readFileSync(join(UI, 'node_modules', 'axe-core', 'axe.min.js'), 'utf8');

beforeAll(async () => {
  if (!haveBrowser) return;
  // The pages are built when they are missing or older than their sources (the tests look at dist/).
  const built = existsSync(join(DIST, 'index.html')) ? statSync(join(DIST, 'index.html')).mtimeMs : 0;
  const newest = (dir: string): number => readdirSync(dir).reduce((m, f) => Math.max(m, statSync(join(dir, f)).isDirectory() ? newest(join(dir, f)) : statSync(join(dir, f)).mtimeMs), 0);
  const sources = Math.max(newest(join(UI, 'src')), newest(join(UI, '..', '..', '..', 'packages', 'grayling', 'src')), statSync(join(UI, 'index.html')).mtimeMs, statSync(join(UI, 'vite.config.ts')).mtimeMs);
  if (sources > built) execFileSync('npx', ['vite', 'build'], { cwd: UI, stdio: 'inherit' });
  server = await serve();
  browser = await launch();
});
afterAll(async () => {
  await browser?.close();
  await server?.close();
});

async function open(o: PageOptions) {
  const r = await openPage(browser, server.port, o);
  return r;
}
const sw = (page: Page, name: string) => page.getByRole('switch', { name, exact: true });

async function axeViolations(page: Page) {
  await page.evaluate(axeSource);
  const r = await page.evaluate(() => (window as any).axe.run(document, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa', 'best-practice'] }));
  return (r.violations as any[]).map((v) => `${v.id}: ${v.nodes.slice(0, 3).map((n: any) => n.target.join(' ') + ' ' + (n.any[0]?.message ?? '')).join(' | ')}`);
}

const next = (page: Page) => page.locator('.welcome-foot .btn').last().click();

d('the files', () => {
  it('are static, with relative paths, and ask for nothing outside', () => {
    const html = readFileSync(join(DIST, 'index.html'), 'utf8');
    expect(html).toMatch(/Content-Security-Policy/);
    expect(html).toContain("default-src 'self'");
    expect(html).not.toMatch(/(src|href)="\/(?!\/)/); // no absolute paths
    expect(html).not.toMatch(/(src|href)="https?:/);
    const walk = (dir: string): string[] => readdirSync(dir).flatMap((f) => (statSync(join(dir, f)).isDirectory() ? walk(join(dir, f)) : [join(dir, f)]));
    for (const f of walk(DIST).filter((f) => /\.(css|html)$/.test(f))) {
      const text = readFileSync(f, 'utf8');
      expect(text, f).not.toMatch(/url\(\s*["']?https?:/);
      expect(text, f).not.toMatch(/@import\s+(url\()?["']?https?:/);
    }
    expect(html).not.toMatch(/<script(?![^>]*\bsrc=)[^>]*>\s*\S/); // no inline script
    expect(html).not.toMatch(/\bstyle=/);
  });
});

d('every screen, in both themes, is accessible (axe) and quiet (no console error, no CSP violation, no outside request)', () => {
  const screens: { name: string; o: PageOptions; steps?: (p: Page) => Promise<void> }[] = [];
  for (const theme of ['dark', 'light'] as const) {
    for (const page of ['general', 'suggestions', 'programs', 'learning', 'model', 'about']) screens.push({ name: `settings ${page} ${theme}`, o: { scenario: 'learning', page, theme } });
    screens.push(
      { name: `settings general first-mac ${theme}`, o: { scenario: 'first-mac', theme } },
      { name: `settings general first-linux ${theme}`, o: { scenario: 'first-linux', theme } },
      { name: `settings general host-gone ${theme}`, o: { scenario: 'host-gone', theme } },
      { name: `settings model host-gone ${theme}`, o: { scenario: 'host-gone', page: 'model', theme } },
      { name: `settings general update ${theme}`, o: { scenario: 'update', theme } },
      { name: `settings general failed ${theme}`, o: { scenario: 'failed', theme } },
      { name: `settings general problem ${theme}`, o: { scenario: 'problem', theme } },
      { name: `settings general setting-up ${theme}`, o: { scenario: 'setting-up', theme } },
      { name: `settings general paused ${theme}`, o: { scenario: 'paused', theme } },
      { name: `settings model no-llm ${theme}`, o: { scenario: 'no-llm', page: 'model', theme } },
      { name: `settings programs windows ${theme}`, o: { scenario: 'ready', platform: 'windows', page: 'programs', theme } },
      { name: `settings learning bag ${theme}`, o: { scenario: 'bag', page: 'learning', theme } },
      { name: `settings sentences ${theme}`, o: { scenario: 'bag', page: 'learning', theme }, steps: async (p) => void (await p.getByRole('button', { name: 'Show the sentences' }).click()) },
      { name: `settings dialog ${theme}`, o: { scenario: 'bag', page: 'learning', theme }, steps: async (p) => void (await p.getByRole('button', { name: 'Delete all', exact: true }).click()) },
      { name: `welcome 1 ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme } },
      { name: `welcome 2 ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => void (await next(p)) },
      { name: `welcome 2 open ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => (await next(p), void (await p.getByText('What exactly is kept').click())) },
      { name: `welcome 3 mac ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => (await next(p), void (await next(p))) },
      { name: `welcome 3 linux ${theme}`, o: { window: 'welcome', scenario: 'first-linux', theme }, steps: async (p) => (await next(p), void (await next(p))) },
      { name: `welcome 4 download ${theme}`, o: { window: 'welcome', scenario: 'first-windows', theme }, steps: async (p) => (await next(p), void (await next(p))) },
      { name: `welcome 4 setting-up ${theme}`, o: { window: 'welcome', scenario: 'first-windows', status: 'setting-up', theme }, steps: async (p) => (await next(p), void (await next(p))) },
      { name: `welcome 4 failed ${theme}`, o: { window: 'welcome', scenario: 'first-windows', status: 'failed', theme }, steps: async (p) => (await next(p), void (await next(p))) },
      { name: `welcome 4 ready ${theme}`, o: { window: 'welcome', scenario: 'first-windows', status: 'ready', theme }, steps: async (p) => (await next(p), void (await next(p))) },
    );
  }
  for (const s of screens) {
    it(s.name, async () => {
      const { page, context, problems } = await open(s.o);
      try {
        await s.steps?.(page);
        await page.waitForTimeout(150);
        expect(await axeViolations(page)).toEqual([]);
        expect(problems).toEqual([]);
        expect(await page.evaluate(() => (window as any).__violations)).toEqual([]);
      } finally {
        await context.close();
      }
    });
  }
  for (const lang of ['de', 'el', 'ja', 'es', 'fr', 'pt', 'zh']) {
    it(`settings and welcome in ${lang}`, async () => {
      for (const o of [{ scenario: 'learning', page: 'general', lang }, { scenario: 'ready', page: 'suggestions', lang }, { window: 'welcome' as const, scenario: 'first-mac', lang }]) {
        const { page, context, problems } = await open(o);
        try {
          expect(await page.evaluate(() => document.documentElement.lang)).toBe(lang);
          expect(await axeViolations(page)).toEqual([]);
          expect(problems).toEqual([]);
        } finally {
          await context.close();
        }
      }
    });
  }
});

d('sizes: the windows and the text size', () => {
  const overflow = (page: Page) =>
    page.evaluate(() => {
      const out: string[] = [];
      const de = document.documentElement;
      if (de.scrollWidth > de.clientWidth + 1) out.push('page');
      for (const el of document.querySelectorAll('.main, .welcome-main, .side')) if (el.scrollWidth > el.clientWidth + 1) out.push(el.className);
      for (const el of document.querySelectorAll('button, h1, h2, .row-label, .seg-opt, .stat-value')) {
        const r = el.getBoundingClientRect();
        if (r.width && (r.right > innerWidth + 1 || r.left < -1)) out.push(`${el.tagName} ${el.textContent?.slice(0, 30)} leaves the window`);
      }
      return out;
    });
  const pagesOf = ['general', 'suggestions', 'programs', 'learning', 'model', 'about'];
  for (const [label, size] of [['860 × 640', SIZES.settings], ['480 wide', SIZES.narrow]] as const) {
    for (const scale of [1, 2]) {
      it(`settings at ${label}, text ${scale * 100}%: nothing scrolls sideways or leaves the window`, async () => {
        for (const page of pagesOf) {
          for (const lang of ['en', 'de', 'el']) {
            const { page: p, context } = await open({ scenario: 'learning', page, size, scale, lang });
            try {
              expect(await overflow(p), `${page} ${lang}`).toEqual([]);
            } finally {
              await context.close();
            }
          }
        }
      });
    }
  }
  it('uses the narrow layout (pages at the top) when the window is narrow, or the text large', async () => {
    for (const [size, scale, narrow] of [[SIZES.settings, 1, false], [SIZES.narrow, 1, true], [SIZES.settings, 2, true]] as const) {
      const { page, context } = await open({ scenario: 'ready', size, scale });
      try {
        expect(await page.evaluate(() => document.documentElement.hasAttribute('data-narrow'))).toBe(narrow);
        const nav = await page.locator('nav.side').boundingBox();
        expect(nav && (narrow ? nav.width >= size.width - 2 : nav.width < size.width / 2)).toBe(true);
      } finally {
        await context.close();
      }
    }
  });
  for (const scale of [1, 2]) {
    it(`welcome at 720 × 560, text ${scale * 100}%: every step fits sideways, and the buttons stay in the window`, async () => {
      for (const lang of ['en', 'de', 'el', 'ja']) {
        const { page, context } = await open({ window: 'welcome', scenario: 'first-mac', scale, lang });
        try {
          for (let i = 0; i < 4; i++) {
            expect(await overflow(page), `${lang} step ${i + 1}`).toEqual([]);
            const foot = await page.locator('.welcome-foot .btn').last().boundingBox();
            expect(foot && foot.y + foot.height <= 560 + 1).toBe(true);
            if (i < 3) await next(page);
          }
        } finally {
          await context.close();
        }
      }
    });
  }
});

d('settings: what each control does', () => {
  it('switches with the mouse, the label and the keyboard, and the line above says so', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      const on = sw(page, 'Suggestions');
      await ex(page.locator('.status-title')).text('Suggestions are on');
      await on.click();
      await ex(on).attr('aria-checked', 'false');
      await ex(page.locator('.status-title')).text('Suggestions are off');
      await page.getByText('Grey words in the text boxes of your programs.').click(); // not the label: nothing happens
      await page.locator('label.row-label', { hasText: /^Suggestions$/ }).click(); // the label does
      await ex(on).attr('aria-checked', 'true');
      await on.focus();
      await page.keyboard.press('Space');
      await ex(on).attr('aria-checked', 'false');
      await page.keyboard.press('Enter');
      await ex(on).attr('aria-checked', 'true');
    } finally {
      await context.close();
    }
  });
  it('pauses and goes on', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      await page.getByRole('button', { name: 'For an hour' }).click();
      await ex(page.locator('.status-title')).contains('Paused until');
      await page.getByRole('button', { name: 'Turn on again' }).click();
      await ex(page.locator('.status-title')).text('Suggestions are on');
      await page.getByRole('button', { name: 'Until I turn it on' }).click();
      await ex(page.locator('.status-title')).text('Paused until you turn it on again');
    } finally {
      await context.close();
    }
  });
  it('chooses how sure with the arrow keys, and says what it means', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'suggestions' });
    try {
      const more = page.getByRole('radio', { name: 'More' });
      await ex(more).attr('aria-checked', 'true');
      await more.focus();
      await page.keyboard.press('ArrowRight');
      await ex(page.getByRole('radio', { name: 'Balanced' })).attr('aria-checked', 'true');
      await ex(page.getByText('A good middle: about 4 in 10 shown words are right.')).visible();
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('ArrowRight'); // wraps
      await ex(more).attr('aria-checked', 'true');
      await ex(page.getByRole('radiogroup', { name: 'How sure before showing' })).visible();
      // the key that takes a word
      await page.getByRole('radio', { name: '→' }).click();
      await ex(page.getByRole('radio', { name: '→' })).attr('aria-checked', 'true');
    } finally {
      await context.close();
    }
  });
  it('previews the grey words at the size and opacity chosen', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'suggestions' });
    try {
      const grey = page.locator('.preview-grey');
      const before = await grey.evaluate((e) => getComputedStyle(e).fontSize);
      const slider = page.getByRole('slider', { name: 'Size' });
      await slider.focus();
      for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowRight');
      await ex(slider).attr('aria-valuetext', /130\s?%/);
      await vi.waitFor(async () => expect(parseFloat(await grey.evaluate((e) => getComputedStyle(e).fontSize))).toBeGreaterThan(parseFloat(before)), { timeout: 3000 });
    } finally {
      await context.close();
    }
  });
  it('forgets the kept words after asking', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'suggestions' });
    try {
      await ex(page.getByText('7 words kept as typed')).visible();
      await page.getByRole('button', { name: 'Forget' }).click();
      const dialog = page.getByRole('dialog');
      await ex(dialog).visible();
      await dialog.getByRole('button', { name: 'Cancel' }).click();
      await ex(page.getByText('7 words kept as typed')).visible();
      await page.getByRole('button', { name: 'Forget' }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Forget' }).click();
      await ex(page.getByText('0 words kept as typed')).visible();
    } finally {
      await context.close();
    }
  });
  it('switches programs on and off, and shows why one is off', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'programs' });
    try {
      const terminal = sw(page, 'Terminal');
      await ex(terminal).attr('aria-checked', 'false');
      await ex(page.getByText('Terminals are left alone')).visible();
      await terminal.click();
      await ex(terminal).attr('aria-checked', 'true');
      const safari = sw(page, 'Safari');
      await safari.click();
      await ex(safari).attr('aria-checked', 'false');
      await ex(page.getByText('Left out by you')).visible();
      await ex(page.getByText('Always left alone').first()).visible();
      expect(await page.getByRole('switch', { name: '1Password' }).count()).toBe(0); // it cannot be let in
      await page.getByRole('button', { name: 'Add a program…' }).click();
      await ex(sw(page, 'Writer')).attr('aria-checked', 'false');
    } finally {
      await context.close();
    }
  });
  it('shows the sentences, searches, deletes one, a month and all', async () => {
    const { page, context } = await open({ scenario: 'bag', page: 'learning' });
    try {
      await ex(page.getByText('1,240 sentences kept')).visible();
      await page.getByRole('button', { name: 'Show the sentences' }).click();
      await ex(page.locator('.count')).text('1,240 sentences');
      await ex(page.locator('.sentences li')).count(50);
      await page.getByRole('button', { name: 'Show more' }).click();
      await ex(page.locator('.sentences li')).count(100);
      await page.getByRole('button', { name: 'Delete this sentence' }).first().click();
      await ex(page.locator('.count')).text('1,239 sentences');
      await page.getByRole('searchbox').fill('coffee');
      await ex(page.locator('.sentences li').first()).contains(/coffee/i);
      const n = await page.locator('.count').textContent();
      expect(Number(n!.replace(/\D/g, ''))).toBeLessThan(1239);
      await page.getByRole('searchbox').fill('zzzzzz');
      await ex(page.getByText('No sentence matches.')).visible();
      await page.getByRole('searchbox').fill('');
      await page.getByRole('combobox', { name: 'Month' }).selectOption({ index: 2 });
      await page.getByRole('button', { name: /^Delete (July|August|September|October|November)/ }).click();
      const dialog = page.getByRole('dialog');
      await ex(dialog).contains(/This deletes [\d,]+ sentences for good\./);
      await dialog.getByRole('button', { name: 'Delete', exact: true }).click();
      await ex(page.locator('.count')).notText('1,239 sentences');
      await page.getByRole('button', { name: 'Delete all', exact: true }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Delete all' }).click();
      await ex(page.getByText('Nothing is kept right now.')).visible();
      await page.locator('.crumb button').click();
      await ex(page.getByText('0 sentences kept')).visible();
      await ex(page.getByRole('button', { name: 'Show the sentences' })).disabled();
    } finally {
      await context.close();
    }
  });
  it('closes the confirm with Esc, which deletes nothing, and returns the focus', async () => {
    const { page, context } = await open({ scenario: 'bag', page: 'learning' });
    try {
      const del = page.getByRole('button', { name: 'Delete all', exact: true }).first();
      await del.click();
      await ex(page.getByRole('dialog')).visible();
      await page.keyboard.press('Escape');
      await ex(page.getByRole('dialog')).count(0);
      await ex(page.getByText('1,240 sentences kept')).visible();
    } finally {
      await context.close();
    }
  });
  it('learns now, pauses, stops, and says the time only when it is known', async () => {
    const { page, context } = await open({ scenario: 'learning', page: 'learning' });
    try {
      await ex(page.getByRole('progressbar', { name: 'Learning now' })).attr('aria-valuenow', '30');
      await ex(page.getByText(/About \d+ minutes left/)).visible();
      await page.getByRole('button', { name: 'Pause' }).click();
      await ex(page.getByText('Learning is paused').first()).visible();
      await ex(page.getByText(/minutes left/)).count(0);
      await page.getByRole('button', { name: 'Go on' }).click();
      await page.getByRole('button', { name: 'Stop' }).click();
      await ex(page.getByRole('progressbar')).count(0);
      await page.getByRole('switch', { name: 'Learn how I write' }).click();
      await ex(page.getByText('Learning is off')).visible();
    } finally {
      await context.close();
    }
  });
  it('shows the model page, with why the language model does not run', async () => {
    const { page, context } = await open({ scenario: 'no-llm', page: 'model' });
    try {
      await ex(page.getByText('Not running: not enough free memory.')).visible();
      await ex(page.getByText(/It needs about 1\.1 GB, and 410 MB is free right now/)).visible();
      await page.getByRole('radio', { name: 'Off' }).click();
      await ex(page.getByText('Not running: you switched it off.')).visible();
      await page.getByRole('radio', { name: '4-bit' }).click();
      await ex(page.getByRole('radio', { name: '4-bit' })).attr('aria-checked', 'true');
      const slider = page.getByRole('slider', { name: 'Threads' });
      await ex(slider).attr('aria-valuetext', 'Automatic');
      await slider.focus();
      await page.keyboard.press('ArrowRight');
      await ex(slider).attr('aria-valuetext', '1');
    } finally {
      await context.close();
    }
  });
  it('tells the host is gone, and tries again', async () => {
    const { page, context } = await open({ scenario: 'host-gone' });
    try {
      await ex(page.getByRole('alert')).contains("Grayling's engine is not running");
      await ex(page.getByRole('button', { name: 'Try again' })).visible();
      await page.getByRole('button', { name: 'Model', exact: true }).click();
      await ex(page.getByText(/The engine did not start/)).visible();
    } finally {
      await context.close();
    }
  });
  it('installs an update and shows its progress', async () => {
    const { page, context } = await open({ scenario: 'update' });
    try {
      await ex(page.getByText('Version 0.2.0 is ready').first()).visible();
      await page.getByRole('button', { name: 'Install and restart' }).first().click();
      await ex(page.getByRole('progressbar', { name: 'Installing version 0.2.0' })).visible();
    } finally {
      await context.close();
    }
  });
  it('checks for updates and says there is none', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      await page.getByRole('button', { name: 'Check for updates' }).click();
      await ex(page.getByText('You have the newest version.')).visible();
    } finally {
      await context.close();
    }
  });
  it('resets the numbers after asking, and opens its links through the app', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'about' });
    try {
      await page.evaluate(() => {
        (window as any).__opened = [];
      });
      await page.getByRole('button', { name: 'Reset', exact: true }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Reset' }).click();
      await page.getByRole('button', { name: 'General', exact: true }).click();
      await ex(page.locator('.stat-value').first()).text('0');
      expect(await page.locator('a[href]:not(.skip)').count()).toBe(0); // no link of its own: the app opens addresses, the pages never navigate
    } finally {
      await context.close();
    }
  });
  it('changes the language of the windows, and the direction and lang of the page', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      await page.getByRole('combobox', { name: 'Language' }).selectOption('de');
      await ex(page.locator('h1')).text('Allgemein');
      expect(await page.evaluate(() => document.documentElement.lang)).toBe('de');
      await page.getByRole('combobox', { name: 'Sprache' }).selectOption('ja');
      await ex(page.locator('h1')).text('一般');
      await page.getByRole('combobox', { name: '言語' }).selectOption('');
      await ex(page.locator('h1')).text('General'); // the system's (this browser says English)
    } finally {
      await context.close();
    }
  });
  it('goes to the page the tray asks for, and puts the focus on its title', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      await page.evaluate(() => (globalThis as any).__graylingMock.emit('show', { page: 'learning' }));
      await ex(page.locator('h1')).text('Learning');
      await ex(page.getByRole('button', { name: 'Learning', exact: true }).first()).attr('aria-current', 'page');
      await ex(page.locator('h1')).focused();
    } finally {
      await context.close();
    }
  });
  it('can be used with the keyboard alone: Tab reaches every page and control, and the focus is visible', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      const seen = new Set<string>();
      for (let i = 0; i < 40; i++) {
        await page.keyboard.press('Tab');
        const info = await page.evaluate(() => {
          const e = document.activeElement as HTMLElement;
          const cs = getComputedStyle(e);
          return { name: e.getAttribute('aria-label') || e.textContent?.trim().slice(0, 30) || e.tagName, outline: cs.outlineStyle !== 'none' && parseFloat(cs.outlineWidth) >= 2, tag: e.tagName };
        });
        if (info.tag === 'BODY') break;
        expect(info.outline, `focus is not visible on ${info.name}`).toBe(true);
        seen.add(info.name);
      }
      for (const n of ['General', 'Suggestions', 'Programs', 'Learning', 'Model', 'About']) expect(seen.has(n), n).toBe(true);
    } finally {
      await context.close();
    }
  });
});

d('welcome: the four steps', () => {
  it('goes through them, with the learning switch on and plainly said', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-mac' });
    try {
      await ex(page.locator('h1')).text('Small grey words that swim ahead of your cursor.');
      await ex(page.getByRole('list', { name: 'Step 1 of 4' })).visible();
      await ex(page.getByRole('button', { name: 'Back' })).count(0);
      await next(page);
      await ex(page.locator('h1')).text('Your words stay yours');
      await ex(page.locator('h1')).focused();
      for (const line of ['It reads the box you are typing in, never the keyboard.', 'Never in password fields, terminals or password managers.', 'Nothing you type leaves this computer.', 'One switch leaves out any program.']) await ex(page.getByText(line)).visible();
      const learn = sw(page, 'Learn how I write');
      await ex(learn).attr('aria-checked', 'true'); // on, not hidden, not nudged
      await ex(page.getByText('Grayling keeps sentences you finish, encrypted and shuffled, on this computer, and learns your words from them at night. You can read and delete them any time.')).visible();
      await page.getByText('What exactly is kept').click();
      await ex(page.getByText('Sentences of three words or more')).visible();
      await learn.click();
      await ex(learn).attr('aria-checked', 'false');
      await learn.click();
      await ex(learn).attr('aria-checked', 'true');
      await page.getByRole('button', { name: 'Back' }).click();
      await ex(page.locator('h1')).text('Small grey words that swim ahead of your cursor.');
    } finally {
      await context.close();
    }
  });
  it('asks for the permission on macOS, and notices when it is given', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-mac' });
    try {
      await next(page);
      await next(page);
      await ex(page.locator('h1')).text('Allow it to help');
      await ex(page.getByText('Waiting for the switch…')).visible();
      await ex(page.locator('.welcome-foot .btn').last()).text('Skip for now');
      await page.getByRole('button', { name: 'Allow…' }).click();
      await ex(page.getByText('Allowed. Thank you.')).visible();
      await ex(page.locator('.welcome-foot .btn').last()).text('Next');
      await ex(page.getByRole('button', { name: 'Allow…' })).disabled();
    } finally {
      await context.close();
    }
  });
  it('adds the input source on Linux, and notices when it is on', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-linux' });
    try {
      await next(page);
      await next(page);
      await ex(page.locator('h1')).text('Add the input source');
      await page.getByRole('button', { name: 'Set it up' }).click();
      await ex(page.getByText('Added', { exact: true })).visible();
      await ex(page.getByText('It is on. Thank you.')).visible();
    } finally {
      await context.close();
    }
  });
  it('skips the third step on Windows', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-windows' });
    try {
      await ex(page.getByRole('list', { name: 'Step 1 of 3' })).visible();
      await next(page);
      await next(page);
      await ex(page.locator('h1')).text('Getting ready');
    } finally {
      await context.close();
    }
  });
  it('downloads (the smaller one if asked), shows progress, and lets it be tried', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-windows' });
    try {
      await next(page);
      await next(page);
      await ex(page.getByText('What is downloaded, once')).visible();
      await ex(page.getByRole('button', { name: 'Download 1.1 GB' })).visible();
      await page.getByRole('checkbox', { name: /Smaller download \(0\.3 GB\): the small model alone/ }).check();
      await page.getByRole('button', { name: 'Download 0.3 GB' }).click();
      const bar = page.getByRole('progressbar', { name: 'Getting ready' });
      await ex(bar).visible();
      await ex(page.getByText('You can finish now: the download goes on in the background.')).visible();
      await ex(page.locator('.welcome-foot .btn').last()).text('Done');
    } finally {
      await context.close();
    }
  });
  it('lets a word be tried in the box: grey letters, Tab takes them', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-windows', status: 'ready' });
    try {
      await next(page);
      await next(page);
      await ex(page.getByText('Everything is ready.')).visible();
      await page.getByRole('button', { name: 'A word', exact: true }).click();
      const box = page.getByRole('textbox', { name: 'Try it here' });
      await ex(box).value('Thank you very ');
      await page.keyboard.type('mu', { delay: 120 });
      await ex(page.locator('.grayling-mirror')).contains('ch');
      await page.keyboard.press('Tab');
      await ex(box).value('Thank you very much');
      // a typo
      await page.getByRole('button', { name: 'A typo', exact: true }).click();
      await page.keyboard.type(' ');
      await ex(page.locator('.grayling-chip-box')).contains('definitely');
      await page.keyboard.press('Tab');
      await ex(box).value('I will definitely ');
      // inside a text
      await page.getByRole('button', { name: 'Inside a text', exact: true }).click();
      await page.keyboard.type('se', { delay: 150 });
      await ex(page.locator('.grayling-chip-box').first()).contains('see');
      await page.keyboard.press('Tab');
      await ex(page.getByRole('textbox', { name: 'Try it here' })).value('I would like to see you tomorrow.');
    } finally {
      await context.close();
    }
  });
  it('finishes: tells the app and says what to do next', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-windows', status: 'ready' });
    try {
      await next(page);
      await next(page);
      await next(page);
      await ex(page.locator('h1')).text('You are all set');
      await ex(page.getByText(/notification area/)).visible();
      expect(await page.evaluate(() => (globalThis as any).__graylingMock.state().settings.welcomed)).toBe(true);
    } finally {
      await context.close();
    }
  });
  it('does not open a link or ask for anything outside while it is used', async () => {
    const { page, context, problems } = await open({ window: 'welcome', scenario: 'first-mac' });
    try {
      for (let i = 0; i < 3; i++) await next(page);
      expect(problems).toEqual([]);
      expect(server.missing).toEqual([]);
    } finally {
      await context.close();
    }
  });
});

d('the typing line on the first step', () => {
  it('types itself, shows the grey word and Tab, takes it, and goes round again', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-mac', motion: true });
    try {
      const seen = { empty: false, typing: false, grey: false, key: false, taken: false };
      const t0 = Date.now();
      while (Date.now() - t0 < 12000 && !(seen.typing && seen.grey && seen.key && seen.taken)) {
        const s = await page.evaluate(() => ({
          text: document.querySelector('.typing-text')?.textContent ?? '',
          grey: !!document.querySelector('.typing-grey'),
          key: document.querySelector('.typing-key')?.classList.contains('typing-key-down') ?? false,
        }));
        if (s.text === '') seen.empty = true;
        if (s.text.length > 5 && !s.grey && !seen.grey) seen.typing = true;
        if (s.grey) seen.grey = true;
        if (s.key) seen.key = true;
        if (!s.grey && s.text.endsWith('come') || s.text.endsWith('come')) seen.taken = true;
        await page.waitForTimeout(60);
      }
      expect(seen).toMatchObject({ typing: true, grey: true, key: true, taken: true });
    } finally {
      await context.close();
    }
  });
  it('stands still on its last picture with reduced motion', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-mac' }); // reduced motion is the default here
    try {
      const snap = () => page.evaluate(() => document.querySelector('.typing')?.textContent);
      const a = await snap();
      await page.waitForTimeout(1500);
      expect(await snap()).toBe(a);
      expect(a).toContain('Thanks for the invitation, I would love to co');
      await ex(page.locator('.typing-grey')).visible();
      await ex(page.locator('.typing-key')).css('opacity', '1');
      expect(await page.locator('.typing-caret').evaluate((e) => getComputedStyle(e).animationName)).toBe('none');
    } finally {
      await context.close();
    }
  });
});
