// A small static server for the demo page: the page itself, the built grayling/web, and the fonts (from node_modules).
// node serve.mjs [port]   (GRAYLING_WEB: the built package, default ../../packages/grayling/dist)
import { createServer, request } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, extname, join, normalize, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const roots = {
  '/web/': resolve(process.env.GRAYLING_WEB ?? join(here, '../../packages/grayling/dist')),
  '/fs/': join(here, 'node_modules/@fontsource'),
  '/brand/': join(here, '../../brand'),
  '/': here,
};
const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.woff': 'font/woff', '.svg': 'image/svg+xml', '.json': 'application/json' };

// The page asks the engine through this server (`/engine/...` goes to `grayling http` on ENGINE_PORT), so that the page and the
// engine are one origin: `grayling http --origin` answers a preflight with its allow-origin header twice, which browsers refuse.
function toEngine(req, res, enginePort) {
  const up = request({ host: '127.0.0.1', port: enginePort, method: req.method, path: req.url.slice('/engine'.length), headers: { ...req.headers, host: `127.0.0.1:${enginePort}` } }, (r) => {
    res.writeHead(r.statusCode ?? 502, r.headers);
    r.pipe(res);
  });
  up.on('error', () => res.headersSent || res.writeHead(502).end('engine not reachable'));
  res.on('close', () => up.destroy()); // a request ends when its connection does: the engine stops decoding
  req.pipe(up);
}

export function serve(port = 8832, enginePort = Number(process.env.DEMO_ENGINE_PORT ?? 8831)) {
  const server = createServer(async (req, res) => {
    if (req.url.startsWith('/engine/')) return toEngine(req, res, enginePort);
    try {
      const path = decodeURIComponent(new URL(req.url, 'http://x').pathname);
      const prefix = Object.keys(roots).find((p) => path.startsWith(p) && p !== '/') ?? '/';
      const file = normalize(join(roots[prefix], path.slice(prefix.length) || 'index.html'));
      if (!file.startsWith(roots[prefix])) throw new Error('outside');
      const body = await readFile(file.endsWith('/') ? join(file, 'index.html') : file);
      res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream', 'cache-control': 'no-store' });
      res.end(body);
    } catch {
      res.writeHead(404).end('not found');
    }
  });
  return new Promise((ok) => server.listen(port, '127.0.0.1', () => ok(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const port = Number(process.argv[2] ?? 8832);
  await serve(port);
  console.log(`demo page on http://127.0.0.1:${port}/`);
}
