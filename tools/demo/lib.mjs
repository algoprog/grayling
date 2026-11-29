// Shared by film.mjs, stills.mjs and social.mjs: the browser, the page, and pictures taken one after the other.
import { chromium } from 'playwright-core';
import { existsSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { serve } from './serve.mjs';

export const PORT_PAGE = Number(process.env.DEMO_PAGE_PORT ?? 8832);
export const PORT_ENGINE = Number(process.env.DEMO_ENGINE_PORT ?? 8831);

/** A Chromium to drive: CHROMIUM, or one Playwright installed (headless shell or full). */
export function chromiumPath() {
  if (process.env.CHROMIUM) return process.env.CHROMIUM;
  const root = process.env.PLAYWRIGHT_BROWSERS_PATH ?? join(homedir(), '.cache/ms-playwright');
  for (const dir of readdirSync(root).sort().reverse()) {
    for (const rel of ['chrome-headless-shell-linux64/chrome-headless-shell', 'chrome-linux64/chrome', 'chrome-linux/chrome']) {
      const p = join(root, dir, rel);
      if (existsSync(p)) return p;
    }
  }
  throw new Error('no Chromium found: set CHROMIUM');
}

/** Runs `fn(page, { width, height })` on a page of the demo in a Chromium that is closed afterwards, and the page's server. */
export async function withPage({ width, height, scale = 2, theme = 'dark', mode = 'film' }, fn) {
  const server = await serve(PORT_PAGE);
  let browser;
  try {
    browser = await chromium.launch({ executablePath: chromiumPath(), args: ['--disable-gpu', '--font-render-hinting=none'] });
    const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: scale, reducedMotion: 'reduce', colorScheme: theme });
    const page = await ctx.newPage();
    page.on('pageerror', (e) => console.error('page error:', e.message));
    page.on('console', (m) => m.type() === 'error' && console.error('page console:', m.text()));
    await page.goto(`http://127.0.0.1:${PORT_PAGE}/?theme=${theme}&mode=${mode}`);
    await page.waitForFunction('window.demoReady === true');
    await page.evaluate(() => document.fonts.ready);
    return await fn(page, { width, height });
  } finally {
    await browser?.close().catch(() => {});
    await new Promise((r) => server.close(r));
  }
}

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Waits until the box and the engine are quiet, or `max` ms have passed. */
export async function settle(page, quiet = 260, max = 4000) {
  const t0 = Date.now();
  while (Date.now() - t0 < max) {
    if (await page.evaluate((q) => window.demo.quiet(q), quiet)) break;
    await sleep(25);
  }
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
}
