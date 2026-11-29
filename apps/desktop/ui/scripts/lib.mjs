// Shared by `npm run shots` and the tests: a static server for dist/, and the Chromium that Playwright keeps in ~/.cache/ms-playwright
// (through playwright-core, which downloads nothing).
import { createServer } from 'node:http';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { homedir } from 'node:os';
import { extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';

export const UI = fileURLToPath(new URL('..', import.meta.url));
export const DIST = join(UI, 'dist');

const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml', '.png': 'image/png' };

/** Serve dist/ on a free port. Every request that is not for a file of dist/ is counted as an outside request (there must be none). */
export function serve(root = DIST) {
  const seen = [];
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? '/', 'http://localhost');
    let file = normalize(join(root, decodeURIComponent(url.pathname)));
    if (!file.startsWith(root)) return res.writeHead(403).end();
    if (existsSync(file) && statSync(file).isDirectory()) file = join(file, 'index.html');
    if (!existsSync(file)) {
      seen.push(url.pathname);
      return res.writeHead(404).end('not found');
    }
    res.writeHead(200, { 'content-type': TYPES[extname(file)] ?? 'application/octet-stream', 'cache-control': 'no-store' });
    res.end(readFileSync(file));
  });
  return new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve({ port: server.address().port, missing: seen, close: () => new Promise((r) => server.close(r)) })));
}

/** The newest Chromium that Playwright left in its cache: the headless shell when there is one. */
export function findChromium() {
  const base = process.env.PLAYWRIGHT_BROWSERS_PATH || join(homedir(), '.cache', 'ms-playwright');
  if (!existsSync(base)) return null;
  const dirs = readdirSync(base);
  const newest = (prefix) => dirs.filter((d) => d.startsWith(prefix)).sort((a, b) => Number(b.split('-')[1]) - Number(a.split('-')[1]));
  for (const d of newest('chromium_headless_shell-')) {
    for (const sub of readdirSync(join(base, d))) {
      const exe = join(base, d, sub, 'chrome-headless-shell');
      if (existsSync(exe)) return exe;
    }
  }
  for (const d of newest('chromium-')) {
    for (const sub of readdirSync(join(base, d))) {
      const exe = join(base, d, sub, 'chrome');
      if (existsSync(exe)) return exe;
    }
  }
  return null;
}

export async function launch() {
  const { chromium } = await import('playwright-core');
  const executablePath = findChromium();
  if (!executablePath) throw new Error('No Chromium in ~/.cache/ms-playwright (npx playwright-core install chromium puts one there).');
  return chromium.launch({ executablePath, args: ['--no-sandbox', '--font-render-hinting=none'] });
}

/** What a page should be asked for: a mock scenario and the window. */
export function pageUrl(port, o) {
  const q = new URLSearchParams();
  q.set('mock', o.scenario ?? 'ready');
  q.set('window', o.window ?? 'settings');
  for (const k of ['page', 'theme', 'lang', 'scale', 'platform', 'status', 'live', 'by']) if (o[k] !== undefined) q.set(k, String(o[k]));
  return `http://127.0.0.1:${port}/index.html?${q}`;
}

export const SIZES = { welcome: { width: 720, height: 560 }, settings: { width: 860, height: 640 }, narrow: { width: 480, height: 640 } };

/**
 * Open a page like the app would: a window of that size, the system asking for the colour scheme and less motion, and every console error,
 * Content-Security-Policy violation and request outside the server noted in `problems`.
 */
export async function openPage(browser, port, o) {
  const size = o.size ?? SIZES[o.window ?? 'settings'];
  const context = await browser.newContext({ viewport: size, colorScheme: o.theme === 'light' ? 'light' : 'dark', reducedMotion: o.motion ? 'no-preference' : 'reduce', deviceScaleFactor: o.dpr ?? 2, locale: o.lang && o.lang !== 'en' ? o.lang : 'en-US' });
  // The app's web view freezes Object.prototype (`freezePrototype` of tauri.conf.json): the pages must work with it frozen.
  if (o.freeze) await context.addInitScript(() => Object.freeze(Object.prototype));
  await context.addInitScript(() => {
    window.__violations = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__violations.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  const page = await context.newPage();
  const problems = [];
  page.on('console', (m) => (m.type() === 'error' || m.type() === 'warning') && problems.push(`console ${m.type()}: ${m.text()}`));
  page.on('pageerror', (e) => problems.push(`page error: ${e.message}`));
  page.on('request', (r) => {
    const u = r.url();
    if (!u.startsWith(`http://127.0.0.1:${port}/`) && !u.startsWith('data:') && !u.startsWith('blob:')) problems.push(`outside request: ${u}`);
  });
  await page.goto(pageUrl(port, o));
  await page.waitForSelector('html[data-ready="1"]', { timeout: 15000 });
  await page.evaluate(() => document.fonts.ready);
  return { page, context, problems };
}
