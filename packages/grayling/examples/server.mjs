// A server of your own: word suggestions in a textarea, from the Grayling engine on this computer.
//
//   npm run build        (once, in packages/grayling)
//   node examples/server.mjs [--no-open]     then open http://localhost:4775
//
// It connects to the engine host (starting the `grayling` program, and downloading it when it is not installed), answers the
// textarea's POSTs with `handler()`, and serves the page and the browser code of `grayling/web`. The first time you type, the
// engine sets itself up (about 1.2 GB of downloads), and the page says how far it is.
import { spawn } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { dirname, extname, join, normalize, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { connect, findProgram, handler, installProgram } from 'grayling/node';

const dist = join(dirname(fileURLToPath(import.meta.url)), '..', 'dist');
const port = Number(process.env.PORT ?? 4775);

// 1. The engine host: the one that runs, else the program (found, or downloaded) starts one.
let grayling = await connect({ client: 'example', start: false }).catch(() => null);
if (!grayling) {
  let program = findProgram();
  if (!program) {
    console.log('The grayling program is not installed; downloading it…');
    let shown = -1;
    program = await installProgram({
      progress: ({ phase, received, total }) => {
        const pct = phase === 'download' ? Math.floor((100 * received) / total) : 100;
        if (pct !== shown && pct % 10 === 0) console.log(`  ${phase} ${pct}%`), (shown = pct);
      },
    }).catch((e) => {
      console.error(`${e.message}\nSet GRAYLING_BIN to a built grayling program to use it instead.`);
      process.exit(1);
    });
  }
  grayling = await connect({ client: 'example', program });
}
console.log(`engine host ${grayling.host.engine}, pid ${grayling.host.pid}`);

// 2. The routes.
const suggest = handler(grayling, {
  // Only this page may ask: a page of another site, or a name that points at this computer, is refused.
  allowedHosts: [`localhost:${port}`, `127.0.0.1:${port}`],
});

const page = `<!doctype html>
<html lang="en" data-grayling-theme="dark">
<meta charset="utf-8">
<title>Grayling suggestions</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="stylesheet" href="/dist/web/style.css">
<style>
  body { background: #14161a; color: #e6e6e6; font: 16px/1.5 system-ui, sans-serif; margin: 0; padding: 2rem; display: grid; justify-items: center; }
  main { width: min(42rem, 100%); }
  h1 { font-size: 1.2rem; font-weight: 600; }
  textarea { width: 100%; box-sizing: border-box; height: 12rem; background: #1d2026; color: inherit; border: 1px solid #343a44; border-radius: 8px; padding: 0.75rem; font: inherit; resize: vertical; }
  p { color: #9aa3b0; }
  #status { font-size: 0.9rem; }
  code, kbd { color: #e6e6e6; }
</style>
<main>
  <h1>Grayling</h1>
  <p>Type in the box: the rest of the word shows in grey. <kbd>Tab</kbd> takes it, <kbd>Esc</kbd> hides it.</p>
  <textarea id="box" autofocus placeholder="Start typing, for example: Hello wor"></textarea>
  <p id="status">…</p>
</main>
<script type="module">
  import { attach } from '/dist/web/index.js';
  attach(document.getElementById('box'), {
    url: '/api/suggest',
    warm: () => fetch('/api/warm', { method: 'POST' }),
  });
  const status = document.getElementById('status');
  const poll = async () => {
    try {
      const s = await (await fetch('/api/state')).json();
      status.textContent = 'Engine: ' + s.status.state + (s.status.detail ? ' (' + s.status.detail + ')' : '');
    } catch { status.textContent = 'Engine: not reachable'; }
    setTimeout(poll, 2000);
  };
  poll();
</script>
`;

const types = { '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.map': 'application/json' };

const server = createServer(async (req, res) => {
  const url = new URL(req.url ?? '/', 'http://localhost');
  if (url.pathname === '/api/suggest') return suggest(req, res);
  if (url.pathname === '/api/warm' && req.method === 'POST') {
    await grayling.warm();
    res.writeHead(204).end();
    return;
  }
  if (url.pathname === '/api/state') {
    const s = await grayling.state();
    res.writeHead(200, { 'content-type': 'application/json', 'cache-control': 'no-store' }).end(JSON.stringify(s));
    return;
  }
  if (url.pathname === '/') {
    res.writeHead(200, { 'content-type': 'text/html; charset=utf-8', 'cache-control': 'no-store' }).end(page);
    return;
  }
  if (url.pathname.startsWith('/dist/') && types[extname(url.pathname)]) {
    const file = normalize(join(dist, decodeURIComponent(url.pathname.slice('/dist/'.length))));
    if (file.startsWith(dist + sep)) {
      try {
        res.writeHead(200, { 'content-type': types[extname(file)] }).end(await readFile(file));
        return;
      } catch {
        // not there: 404 below
      }
    }
  }
  res.writeHead(404).end('Not found');
});

server.listen(port, '127.0.0.1', () => {
  const where = `http://localhost:${server.address().port}`;
  console.log(`Open ${where}`);
  if (!process.argv.includes('--no-open')) {
    const [cmd, args] = process.platform === 'win32' ? ['cmd', ['/c', 'start', '', where]] : process.platform === 'darwin' ? ['open', [where]] : ['xdg-open', [where]];
    spawn(cmd, args, { stdio: 'ignore', detached: true, windowsHide: true }).on('error', () => {}).unref();
  }
});

const stop = async () => {
  server.close();
  await grayling.close();
  process.exit(0);
};
process.on('SIGINT', stop);
process.on('SIGTERM', stop);
