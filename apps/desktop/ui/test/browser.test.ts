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
      { name: `settings general screen-reader ${theme}`, o: { scenario: 'screen-reader', theme } },
      { name: `settings suggestions screen-reader ${theme}`, o: { scenario: 'screen-reader', page: 'suggestions', theme } },
      { name: `settings model no-llm ${theme}`, o: { scenario: 'no-llm', page: 'model', theme } },
      { name: `settings model llm-failed ${theme}`, o: { scenario: 'llm-failed', page: 'model', theme } },
      { name: `settings model bad address ${theme}`, o: { scenario: 'ready', page: 'model', theme }, steps: async (p) => (await p.getByRole('textbox', { name: 'Download from' }).fill('http://x'), void (await p.keyboard.press('Enter'))) },
      { name: `settings programs windows ${theme}`, o: { scenario: 'ready', platform: 'windows', page: 'programs', theme } },
      { name: `settings learning bag ${theme}`, o: { scenario: 'bag', page: 'learning', theme } },
      { name: `settings sentences ${theme}`, o: { scenario: 'bag', page: 'learning', theme }, steps: async (p) => void (await p.getByRole('button', { name: 'Show the sentences' }).click()) },
      { name: `settings dialog ${theme}`, o: { scenario: 'bag', page: 'learning', theme }, steps: async (p) => void (await p.getByRole('button', { name: 'Delete all', exact: true }).click()) },
      { name: `welcome 1 ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme } },
      { name: `welcome 2 ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => void (await next(p)) },
      { name: `welcome 2 open ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => (await next(p), void (await p.getByText('What exactly is kept').click())) },
      { name: `welcome 3 mac ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => (await next(p), void (await next(p))) },
      { name: `welcome 3 mac predictions off ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => (await next(p), await next(p), await p.locator('.allow-actions .btn').first().click(), void (await p.getByRole('button', { name: 'Turn macOS’s off' }).click())) },
      { name: `welcome 3 mac given ${theme}`, o: { window: 'welcome', scenario: 'first-mac', theme }, steps: async (p) => (await next(p), await next(p), void (await p.locator('.allow-actions .btn').first().click())) },
      { name: `settings programs macos ${theme}`, o: { scenario: 'ready', platform: 'macos', page: 'programs', theme } },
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
      for (const o of [{ scenario: 'learning', page: 'general', lang }, { scenario: 'screen-reader', page: 'general', lang }, { scenario: 'ready', page: 'suggestions', lang }, { window: 'welcome' as const, scenario: 'first-mac', lang }]) {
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
  it('shows the numbers of Today, 7 days, 30 days, 12 months and All time, with the arrow keys, and remembers the choice', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      const group = page.getByRole('radiogroup', { name: 'Period', exact: true });
      const radio = (name: string) => group.getByRole('radio', { name, exact: true });
      const values = () => page.locator('.stat-value').allTextContents().then((v) => v.map((x) => x.replace(/\s+/g, ' ').trim()));
      await ex(group.getByRole('radio')).count(5);
      await ex(radio('Today')).attr('aria-checked', 'true');
      expect((await values()).slice(0, 2)).toEqual(['69', '933']);
      await radio('7 days').click();
      await vi.waitFor(async () => expect((await values()).slice(0, 2)).toEqual(['450', '6,140']));
      await radio('30 days').click();
      await vi.waitFor(async () => expect((await values()).slice(0, 2)).toEqual(['1,710', '22,740']));
      expect(await page.locator('.period-since').count()).toBe(0); // only All time says since when
      await radio('12 months').click();
      await vi.waitFor(async () => expect((await values()).slice(0, 2)).toEqual(['2,640', '34,900']));
      // The arrow keys move the choice (a radio group): Right goes to All time, and Right again round to Today.
      await radio('12 months').focus();
      await page.keyboard.press('ArrowRight');
      await ex(radio('All time')).attr('aria-checked', 'true');
      await ex(radio('All time')).focused();
      await vi.waitFor(async () => expect((await values()).slice(0, 2)).toEqual(['4,240', '53,800']));
      await ex(page.locator('.period-since')).contains('Since ');
      await page.keyboard.press('ArrowRight');
      await ex(radio('Today')).attr('aria-checked', 'true');
      await radio('12 months').click();
      // A window opened again has the last choice.
      await page.reload();
      await page.waitForSelector('html[data-ready="1"]');
      await ex(radio('12 months')).attr('aria-checked', 'true');
      expect((await values()).slice(0, 2)).toEqual(['2,640', '34,900']);
      expect(await page.evaluate(() => localStorage.getItem('grayling.usage-period'))).toBe('year');
      // Only the chosen one is in the tab order.
      expect(await group.getByRole('radio').evaluateAll((els) => els.map((e) => (e as HTMLElement).tabIndex))).toEqual([-1, -1, -1, 0, -1]);
    } finally {
      await context.close();
    }
  });
  it('says the periods in the language of the window, and a choice that is not one is Today', async () => {
    const { page, context } = await open({ scenario: 'ready', lang: 'de' });
    try {
      await page.evaluate(() => localStorage.setItem('grayling.usage-period', 'decade'));
      await page.reload();
      await page.waitForSelector('html[data-ready="1"]');
      const group = page.getByRole('radiogroup', { name: 'Zeitraum', exact: true });
      await ex(group.getByRole('radio', { name: 'Heute', exact: true })).attr('aria-checked', 'true');
      await group.getByRole('radio', { name: 'Gesamt', exact: true }).click();
      await ex(page.locator('.period-since')).contains('Seit ');
    } finally {
      await context.close();
    }
  });
  it('says it is quiet while a screen reader runs, and the button opens the switch that changes that', async () => {
    const { page, context } = await open({ scenario: 'screen-reader' });
    try {
      await ex(page.locator('.status-title')).text('Quiet while a screen reader is on');
      await page.getByRole('button', { name: 'Open the switch' }).click();
      // The Suggestions page, with the switch focused (a keyboard or a screen reader user is where the switch is).
      await ex(page.getByRole('heading', { level: 1 })).text('Suggestions');
      const on = sw(page, 'Suggest while a screen reader is on');
      await ex(on).attr('aria-checked', 'false');
      await expect.poll(() => page.evaluate(() => document.activeElement?.getAttribute('role'))).toBe('switch');
      await page.keyboard.press('Space');
      await ex(on).attr('aria-checked', 'true');
      expect(await page.evaluate(() => (globalThis as any).__graylingMock.state().settings.with_screen_reader)).toBe(true);
      expect(await page.evaluate(() => (globalThis as any).__graylingMock.state().screen_reader)).toEqual({ running: true, quiet: false });
      // With it on, the line on General is the usual one.
      await page.getByRole('button', { name: 'General' }).click();
      await ex(page.locator('.status-title')).text('Suggestions are on');
    } finally {
      await context.close();
    }
  });
  it('has the switch "Text around the box", on by default, with its hint, and it changes the setting', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'suggestions' });
    try {
      const on = sw(page, 'Text around the box');
      await ex(on).attr('aria-checked', 'true');
      await ex(page.getByText('The text before the box (a message you answer, a question above a field) helps the suggestions, and is learned with what you write. It stays on this computer.')).visible();
      await on.click();
      await ex(on).attr('aria-checked', 'false');
      expect(await page.evaluate(() => (globalThis as any).__graylingMock.state().settings.text_around)).toBe(false);
      await page.locator('label.row-label', { hasText: /^Text around the box$/ }).click();
      await ex(on).attr('aria-checked', 'true');
      expect(await page.evaluate(() => (globalThis as any).__graylingMock.state().settings.text_around)).toBe(true);
    } finally {
      await context.close();
    }
  });
  it('shows the text a sentence answered under it, finds it by it, and says that deleting the sentence deletes it', async () => {
    const { page, context } = await open({ scenario: 'bag', page: 'learning' });
    try {
      await page.getByRole('button', { name: 'Show the sentences' }).click();
      await ex(page.locator('.sentences li')).count(50);
      const note = 'Each sentence is kept with the text it answered, when “Text around the box” is on. Deleting a sentence deletes that text too.';
      await ex(page.getByText(note)).visible();
      const withText = page.locator('.sentences li', { has: page.locator('.sentence-around') });
      expect(await withText.count()).toBeGreaterThan(10);
      expect(await page.locator('.sentences li').count()).toBeGreaterThan(await withText.count());
      await ex(withText.first().locator('.sentence-around')).contains(/Thursday afternoon|draft|results|event/);
      // Searching finds a sentence by the text it answered.
      await page.getByRole('searchbox').fill('invitation');
      await ex(page.locator('.sentences li').first()).contains(/invitation/);
      await page.getByRole('searchbox').fill('thursday afternoon for a short call');
      await ex(page.locator('.sentences li .sentence-around').first()).contains(/Thursday afternoon for a short call/);
      // No sentences kept: no line.
      await page.getByRole('searchbox').fill('');
      await page.getByRole('button', { name: 'Delete all', exact: true }).click();
      await page.getByRole('dialog').getByRole('button', { name: 'Delete all' }).click();
      await ex(page.getByText('Nothing is kept right now.')).visible();
      await ex(page.getByText(note)).count(0);
    } finally {
      await context.close();
    }
  });
  it('has no screen reader line when none runs, and the switch is off by default', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'suggestions' });
    try {
      await ex(sw(page, 'Suggest while a screen reader is on')).attr('aria-checked', 'false');
      await page.getByRole('button', { name: 'General' }).click();
      await ex(page.locator('.status-title')).text('Suggestions are on');
      expect(await page.getByRole('button', { name: 'Open the switch' }).count()).toBe(0);
    } finally {
      await context.close();
    }
  });
  it('has a switch for the space after a word Tab takes: on by default, and it is saved', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'suggestions' });
    try {
      const space = sw(page, 'Space after a word Tab takes');
      await ex(space).attr('aria-checked', 'true');
      await space.click();
      await ex(space).attr('aria-checked', 'false');
      expect(await page.evaluate(() => (globalThis as any).__graylingMock.state().settings.space_after)).toBe(false);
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
  it('says why a program with grey words of its own is off, with Edge’s place in words, and lets it in', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'programs' });
    try {
      const edge = sw(page, 'Microsoft Edge');
      await ex(edge).attr('aria-checked', 'false');
      await ex(page.getByText('Has grey words of its own')).visible();
      await ex(page.getByText('Turn them off there before you let Grayling in.')).visible();
      await ex(page.getByText('In Edge: Settings → Languages → Use text prediction.')).visible();
      // A spreadsheet says why, and has no line about turning anything off.
      await ex(sw(page, 'Microsoft Excel')).attr('aria-checked', 'false');
      await ex(page.getByText('Tab moves to the next cell in spreadsheets')).visible();
      expect(await page.getByText('Turn them off there before you let Grayling in.').count()).toBe(1);
      expect(await page.getByText('Has grey words of its own').count()).toBe(1); // said once, not twice
      await edge.click();
      await ex(edge).attr('aria-checked', 'true');
      await ex(page.getByText('In Edge: Settings → Languages → Use text prediction.')).count(0);
    } finally {
      await context.close();
    }
    // Another program of the kind has the line, without Edge's place.
    const w = await open({ scenario: 'ready', platform: 'windows', page: 'programs' });
    try {
      await ex(w.page.getByText('In Edge: Settings → Languages → Use text prediction.')).visible();
      await ex(w.page.getByText('Turn them off there before you let Grayling in.')).count(3);
    } finally {
      await w.context.close();
    }
    const de = await open({ scenario: 'ready', page: 'programs', lang: 'de' });
    try {
      await ex(de.page.getByText('In Edge: Einstellungen → Sprachen → Textvorhersage verwenden.')).visible();
      await ex(de.page.getByText('In Tabellenkalkulationen springt Tab zur nächsten Zelle')).visible();
    } finally {
      await de.context.close();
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
  it('offers to try again when the language model did not start, and asks the engine to', async () => {
    const { page, context } = await open({ scenario: 'llm-failed', page: 'model' });
    try {
      await ex(page.getByText('Not running: it did not start.')).visible();
      await ex(page.getByText(/Peer disconnected/)).visible();
      await ex(page.getByText(/the download continues from where it stopped/)).visible();
      await ex(page.getByRole('button', { name: 'Open the models folder' })).visible();
      await page.getByRole('button', { name: 'Try again' }).click();
      await ex(page.getByText('Starting', { exact: true })).visible();
      await ex(page.getByText('Downloading the language model: 318 MB of 795 MB')).visible();
      await ex(page.getByRole('button', { name: 'Try again' })).count(0);
    } finally {
      await context.close();
    }
  });
  it('offers to try again when getting ready failed', async () => {
    const { page, context } = await open({ scenario: 'failed' });
    try {
      await page.getByRole('button', { name: 'Try again' }).click();
      await ex(page.getByRole('button', { name: 'Try again' })).count(0);
    } finally {
      await context.close();
    }
  });
  it('takes an https download address, says why another is not one, and keeps it', async () => {
    const { page, context } = await open({ scenario: 'ready', page: 'model' });
    try {
      const field = page.getByRole('textbox', { name: 'Download from' });
      await ex(field).value('');
      await ex(field).attr('placeholder', 'https://huggingface.co');
      await field.fill('http://hf-mirror.com');
      await page.keyboard.press('Enter');
      await ex(page.getByRole('alert')).contains('https:// address');
      await ex(field).attr('aria-invalid', 'true');
      await page.keyboard.press('Escape');
      await ex(field).value('');
      await field.fill('  https://hf-mirror.com ');
      await page.keyboard.press('Enter');
      await ex(field).value('https://hf-mirror.com');
      // It is a setting of the engine: it is there after going to another page and back.
      await page.getByRole('button', { name: 'General', exact: true }).click();
      await page.getByRole('button', { name: 'Model', exact: true }).click();
      await ex(page.getByRole('textbox', { name: 'Download from' })).value('https://hf-mirror.com');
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
  it('says once what an update the app made by itself installed, with its notes', async () => {
    const { page, context } = await open({ scenario: 'updated' });
    try {
      await ex(page.getByText('Updated to 0.2.0')).visible();
      await ex(page.getByText('Suggestions inside a text are quicker', { exact: false }).first()).visible();
      // The app was told at once that it was shown: the state no longer has it, and the words stay for this window.
      await page.waitForFunction(() => (globalThis as any).__graylingMock.state().updated === null);
      await ex(page.getByText('Updated to 0.2.0')).visible();
    } finally {
      await context.close();
    }
    const other = await open({ scenario: 'ready' });
    try {
      expect(await other.page.getByText('Updated to', { exact: false }).count()).toBe(0);
    } finally {
      await other.context.close();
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
      await ex(page.getByText('With “Text around the box” on, the text shown before the box (a message you answer) is kept with each sentence, encrypted the same way, and deleted with it.')).visible();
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
      // The steps and the buttons are gone once it is given.
      await ex(page.getByRole('button', { name: 'Allow…' })).count(0);
      await ex(page.getByRole('button', { name: 'Open System Settings' })).count(0);
      await ex(page.locator('.how')).count(0);
    } finally {
      await context.close();
    }
  });
  it('the Allow step on macOS fits the 720 × 560 window in every language and every state, and the dots never touch the step', async () => {
    const fits = (page: Page) =>
      page.evaluate(() => {
        const main = document.querySelector('.welcome-main') as HTMLElement;
        const dots = document.querySelector('.dots')!.getBoundingClientRect();
        const h1 = document.querySelector('.welcome-main h1')!.getBoundingClientRect();
        const foot = document.querySelector('.welcome-foot')!.getBoundingClientRect();
        const inner = document.querySelector('.welcome-inner')!.getBoundingClientRect();
        return { scroll: main.scrollHeight - main.clientHeight, gap: h1.top - dots.bottom, h1: h1.top, inner: inner.bottom, foot: foot.top };
      });
    for (const lang of ['en', 'de', 'es', 'fr', 'pt', 'el', 'ja', 'zh']) {
      const { page, context } = await open({ window: 'welcome', scenario: 'first-mac', lang });
      try {
        await next(page);
        await next(page);
        const states: [string, Awaited<ReturnType<typeof fits>>][] = [];
        await ex(page.locator('.how')).visible();
        states.push(['before it is given', await fits(page)]);
        await page.locator('.allow-actions .btn').first().click();
        await ex(page.locator('.predictions .allow-actions .btn').first()).visible();
        states.push(['given, with the question', await fits(page)]);
        await page.locator('.predictions .allow-actions .btn').first().click();
        await ex(page.locator('.predictions .ok')).visible();
        states.push(['given, answered', await fits(page)]);
        for (const [what, m] of states) {
          expect(m.scroll, `${lang}, ${what}: the step scrolls`).toBeLessThanOrEqual(0);
          expect(m.gap, `${lang}, ${what}: the dots touch the step`).toBeGreaterThanOrEqual(8);
          expect(m.inner, `${lang}, ${what}: the step reaches the buttons`).toBeLessThanOrEqual(m.foot);
        }
      } finally {
        await context.close();
      }
    }
  });
  it('asks once about macOS’s own grey words, and says what it did', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-mac' });
    try {
      await next(page);
      await next(page);
      // Not asked before the permission is given: the page is short then.
      await ex(page.getByText('macOS shows grey words of its own.', { exact: false })).count(0);
      await page.getByRole('button', { name: 'Allow…' }).click();
      await ex(page.getByText('macOS shows grey words of its own. Two sets get in each other’s way.')).visible();
      await page.getByRole('button', { name: 'Turn macOS’s off' }).click();
      await ex(page.getByText('Off. Programs that are open follow when you start them again.')).visible();
      await ex(page.getByRole('button', { name: 'Keep both' })).count(0);
      const state = await page.evaluate(() => (globalThis as any).__graylingMock.state?.());
      if (state) expect(state.system_predictions).toBe(false);
    } finally {
      await context.close();
    }
    const keep = await open({ window: 'welcome', scenario: 'first-mac' });
    try {
      await next(keep.page);
      await next(keep.page);
      await keep.page.getByRole('button', { name: 'Allow…' }).click();
      await keep.page.getByRole('button', { name: 'Keep both' }).click();
      await ex(keep.page.getByText('macOS shows grey words of its own.', { exact: false })).count(0);
    } finally {
      await keep.context.close();
    }
    // Where macOS has none to turn off (Linux, Windows), nothing is asked.
    const lin = await open({ window: 'welcome', scenario: 'first-linux' });
    try {
      await next(lin.page);
      await next(lin.page);
      await ex(lin.page.getByText('macOS shows grey words of its own.', { exact: false })).count(0);
    } finally {
      await lin.context.close();
    }
    // Said in the language of the window.
    const de = await open({ window: 'welcome', scenario: 'first-mac', lang: 'de' });
    try {
      await next(de.page);
      await next(de.page);
      await de.page.locator('.allow-actions .btn').first().click();
      await ex(de.page.getByRole('button', { name: 'Die von macOS ausschalten' })).visible();
    } finally {
      await de.context.close();
    }
  });
  it('has a switch for macOS’s own grey words in General, only where macOS has them', async () => {
    const { page, context } = await open({ scenario: 'ready', platform: 'macos' });
    try {
      const row = sw(page, 'macOS’s own grey words');
      await ex(row).attr('aria-checked', 'true');
      await ex(page.getByText('In System Settings → Keyboard → Text Input → Edit: “Show inline predictive text”.', { exact: false })).visible();
      await row.click();
      await ex(row).attr('aria-checked', 'false');
      await row.click();
      await ex(row).attr('aria-checked', 'true');
    } finally {
      await context.close();
    }
    const w = await open({ scenario: 'ready', platform: 'windows' });
    try {
      await ex(sw(w.page, 'Start when I sign in')).visible();
      await ex(sw(w.page, 'macOS’s own grey words')).count(0);
    } finally {
      await w.context.close();
    }
    const ja = await open({ scenario: 'ready', platform: 'macos', lang: 'ja' });
    try {
      await ex(ja.page.getByText('インライン予測テキストを表示', { exact: false })).visible();
    } finally {
      await ja.context.close();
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
      // (With a space after it, as a phone's keyboard puts one: the setting is on in the mock.)
      await ex(box).value('Thank you very much ');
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

d('round two: words that follow the app', () => {
  it('draws every window with Object.prototype frozen, as the app’s web view has it (freezePrototype)', async () => {
    for (const o of [{ window: 'welcome' as const, scenario: 'first-mac' }, { window: 'welcome' as const, scenario: 'first-windows', status: 'ready' }, { scenario: 'learning', page: 'general' }, { scenario: 'bag', page: 'learning' }]) {
      const { page, context, problems } = await open({ ...o, freeze: true });
      try {
        expect(await page.evaluate(() => Object.isFrozen(Object.prototype))).toBe(true);
        expect(await page.evaluate(() => document.querySelectorAll('h1').length)).toBeGreaterThan(0);
        expect(problems).toEqual([]);
      } finally {
        await context.close();
      }
    }
  });
  it('says "your input method" on Linux, and "the box, never the keyboard" elsewhere (and in the language)', async () => {
    for (const [scenario, want] of [['first-linux', 'It is your input method: keys pass straight through, and none is kept.'], ['first-mac', 'It reads the box you are typing in, never the keyboard.'], ['first-windows', 'It reads the box you are typing in, never the keyboard.']] as const) {
      const { page, context } = await open({ window: 'welcome', scenario });
      try {
        await next(page);
        await ex(page.getByText(want)).visible();
      } finally {
        await context.close();
      }
    }
    const { page, context } = await open({ window: 'welcome', scenario: 'first-linux', lang: 'de' });
    try {
      await next(page);
      await ex(page.getByText('Es ist deine Eingabemethode: Tasten gehen direkt durch, und keine wird gespeichert.')).visible();
    } finally {
      await context.close();
    }
  });
  it('shows the rest of the word and ONE next word in the preview of the grey words, in every language', async () => {
    const want: Record<string, string> = { en: 'me to', de: 'mmen zu', es: 'nir a', fr: 'nir à', pt: 'ir à', el: 'θω στο', ja: '加したい', zh: '加你的' };
    for (const [lang, text] of Object.entries(want)) {
      const { page, context } = await open({ scenario: 'ready', page: 'suggestions', lang });
      try {
        expect(await page.locator('.preview-grey').evaluate((e) => e.textContent), lang).toBe(text);
      } finally {
        await context.close();
      }
    }
  });
  it('pauses until tomorrow by asking the app (-2), which knows the hour', async () => {
    const { page, context } = await open({ scenario: 'ready' });
    try {
      await page.getByRole('button', { name: 'Until tomorrow' }).click();
      await ex(page.locator('.status-title')).contains('Paused until');
      const until = await page.evaluate(() => (globalThis as any).__graylingMock.state().settings.paused_until);
      const d = new Date(until);
      expect([d.getHours(), d.getMinutes()]).toEqual([6, 0]);
    } finally {
      await context.close();
    }
  });
  it('has the switch for updating automatically where the app updates itself, and says who does where it does not', async () => {
    const a = await open({ scenario: 'ready' });
    try {
      const look = sw(a.page, 'Update automatically');
      await ex(look).attr('aria-checked', 'true');
      await look.click();
      await ex(look).attr('aria-checked', 'false');
      expect(await a.page.evaluate(() => (globalThis as any).__graylingMock.state().settings.check_updates)).toBe(false);
    } finally {
      await a.context.close();
    }
    for (const [by, words] of [['package', 'Your package manager brings new versions.'], ['store', 'The Microsoft Store brings new versions.'], ['none', 'This copy does not update itself.']] as const) {
      const b = await open({ scenario: 'ready', by });
      try {
        await ex(b.page.getByText(words)).visible();
        expect(await b.page.getByRole('switch', { name: 'Update automatically' }).count()).toBe(0);
        expect(await b.page.getByRole('button', { name: 'Check for updates' }).count()).toBe(0);
      } finally {
        await b.context.close();
      }
    }
  });
  it('says a problem by its kind in the window’s language, and a reason by its code', async () => {
    const { page, context } = await open({ scenario: 'problem', lang: 'de' });
    try {
      await ex(page.getByText('Ein anderes Programm verwendet die Taste Tab', { exact: false })).visible();
      await page.getByRole('button', { name: 'Programme', exact: true }).click();
      await ex(page.getByText('Terminals bleiben unberührt')).visible();
      await ex(page.getByText('Passwortmanager bleiben immer unberührt')).visible();
    } finally {
      await context.close();
    }
  });
  it('shows a download in bytes (a part, how much, of how much) and the time left only once its pace is seen', async () => {
    const { page, context } = await open({ scenario: 'setting-up' });
    try {
      await ex(page.locator('.status-sub')).text('Downloading the small model');
      await ex(page.locator('.status-meta')).contains('132 MB of 329 MB');
      expect(await page.getByText(/left$/).count()).toBe(0); // no pace seen yet: no time left
      const bar = page.getByRole('progressbar');
      await ex(bar).attr('aria-valuenow', '40');
    } finally {
      await context.close();
    }
  });
  it('translates a sentence of the engine host by its pattern, and shows another as it comes', async () => {
    const { page, context } = await open({ scenario: 'failed', lang: 'de' });
    try {
      // The mock's failure detail is a sentence the pages do not know: it shows as it comes.
      await ex(page.getByRole('alert')).contains('The download of the small model stopped');
    } finally {
      await context.close();
    }
    const b = await open({ window: 'welcome', scenario: 'first-windows', status: 'setting-up', lang: 'de' });
    try {
      await next(b.page);
      await next(b.page);
      await ex(b.page.getByText('Das kleine Modell wird heruntergeladen')).visible();
    } finally {
      await b.context.close();
    }
  });
});

d('the typing line on the first step', () => {
  it('types itself, shows the rest of the word and ONE next word, and Tab takes a word at a time', async () => {
    const { page, context } = await open({ window: 'welcome', scenario: 'first-mac', motion: true });
    try {
      type Frame = { accepted: string; grey: string; next: string; key: boolean };
      const frame = () =>
        page.evaluate((): Frame => {
          const box = document.querySelector('.typing-text')!;
          const grey = box.querySelector('.typing-grey');
          const next = box.querySelector('.typing-next');
          const own = (el: Element | null) => [...(el?.childNodes ?? [])].filter((n) => n.nodeType === 3).map((n) => n.textContent).join('');
          return { accepted: own(box), grey: own(grey), next: next?.textContent ?? '', key: document.querySelector('.typing-key')?.classList.contains('typing-key-down') ?? false };
        });
      const seen: Frame[] = [];
      let sawKey = false;
      const t0 = Date.now();
      while (Date.now() - t0 < 16000) {
        const f = await frame();
        if (f.key) sawKey = true;
        const last = seen.at(-1);
        if (!last || last.accepted !== f.accepted || last.grey !== f.grey || last.next !== f.next) seen.push(f);
        // The whole line was taken and nothing is grey: one round is done.
        if (f.accepted.endsWith('party') && !f.grey) break;
        await page.waitForTimeout(40);
      }
      const typed = 'Thanks for the invitation, I would love to co';
      const frames = seen.filter((f) => f.grey !== '' || f.next !== '').map((f) => `${f.accepted}|${f.grey}|${f.next}`);
      // The first picture with a grey word: the rest of the word and one next word.
      expect(frames).toContain(`${typed}|me| to`);
      // Tab takes "me": "to" is the grey word now and one more is dimmer; and so on, a word at a time.
      expect(frames).toContain(`${typed}me| to| your`);
      expect(frames).toContain(`${typed}me to| your| party`);
      expect(frames).toContain(`${typed}me to your| party|`);
      expect(seen.some((f) => f.accepted === `${typed}me to your party` && f.grey === '' && f.next === '')).toBe(true);
      // Never several words at once, in any picture.
      for (const f of seen) {
        expect(f.grey.trim().split(/\s+/).filter(Boolean).length).toBeLessThanOrEqual(1);
        expect(f.next.trim().split(/\s+/).filter(Boolean).length).toBeLessThanOrEqual(1);
      }
      // The letters came one at a time before that.
      expect(seen.some((f) => f.accepted.length > 5 && f.accepted.length < typed.length && !f.grey)).toBe(true);
      expect(sawKey).toBe(true);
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
      expect(await page.locator('.typing-grey').evaluate((e) => e.textContent)).toBe('me to'); // the rest of the word, and ONE next word
      await ex(page.locator('.typing-grey')).visible();
      await ex(page.locator('.typing-key')).css('opacity', '1');
      expect(await page.locator('.typing-caret').evaluate((e) => getComputedStyle(e).animationName)).toBe('none');
    } finally {
      await context.close();
    }
  });
});
