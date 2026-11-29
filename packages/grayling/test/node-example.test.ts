// examples/server.mjs: the page, the browser code, the route, and what it refuses. Against the fake host.
import assert from 'node:assert/strict';
import { spawn, type ChildProcess } from 'node:child_process';
import { request as httpRequest } from 'node:http';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { after, describe, it } from 'node:test';
import { packageRoot } from '../src/node/version.js';
import { FakeHost } from './fake-host.js';

const root = packageRoot();
const skip = !existsSync(join(root, 'dist', 'node', 'index.js')) ? 'npm run build first' : process.platform === 'win32' ? 'unix sockets' : false;

describe('examples/server.mjs', { skip }, () => {
  const homes: string[] = [];
  const procs: ChildProcess[] = [];
  after(() => {
    procs.forEach((p) => p.kill('SIGKILL'));
    homes.forEach((h) => rmSync(h, { recursive: true, force: true }));
  });

  it('serves a page with a textarea that has suggestions, the browser code, and answers its POSTs; refuses the others', async () => {
    const home = mkdtempSync(join(tmpdir(), 'ge-'));
    homes.push(home);
    const host = await FakeHost.start(home);
    const p = spawn(process.execPath, [join(root, 'examples', 'server.mjs'), '--no-open'], {
      env: { ...process.env, GRAYLING_HOME: home, PORT: '0' },
      stdio: ['ignore', 'pipe', 'inherit'],
    });
    procs.push(p);
    try {
      const lines = createInterface({ input: p.stdout! });
      const url = await new Promise<string>((resolve, reject) => {
        lines.on('line', (l) => /^Open (http:\S+)/.exec(l) && resolve(/^Open (http:\S+)/.exec(l)![1]));
        p.once('exit', () => reject(new Error('the example ended')));
      });
      // The example allows the name and port it was started with (PORT 0 is any: the host check then refuses, so ask as localhost:<port>).
      const html = await fetch(url);
      assert.equal(html.status, 200);
      const text = await html.text();
      assert.match(text, /<textarea id="box"/);
      assert.match(text, /data-grayling-theme="dark"/);
      assert.match(text, /attach\(/);
      const js = await fetch(`${url}/dist/web/index.js`);
      assert.equal(js.status, 200);
      assert.match(js.headers.get('content-type') ?? '', /javascript/);
      assert.equal((await fetch(`${url}/dist/web/style.css`)).status, 200);
      assert.equal((await fetch(`${url}/dist/../package.json`)).status, 404);
      assert.equal((await fetch(`${url}/dist/%2e%2e/package.json`)).status, 404);
      assert.equal((await fetch(`${url}/nope`)).status, 404);
      const state = await (await fetch(`${url}/api/state`)).json();
      assert.equal(state.status.state, 'ready');
      assert.equal((await fetch(`${url}/api/warm`, { method: 'POST' })).status, 204);
      assert.equal(host.frames('warm').length, 1);
      // With PORT 0 the allowed host names (localhost:0) are not the real ones: the check refuses, as it should for an unknown name.
      const r = await fetch(`${url}/api/suggest`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ surface: 'text', text: 'Hello wor' }) });
      assert.equal(r.status, 403);
    } finally {
      p.kill('SIGKILL');
      await host.stop();
    }
  });

  it('with the port it was given, the textarea’s POST gets the suggestion', async () => {
    const home = mkdtempSync(join(tmpdir(), 'ge-'));
    homes.push(home);
    const host = await FakeHost.start(home);
    const port = 20000 + Math.floor(Math.random() * 20000);
    const p = spawn(process.execPath, [join(root, 'examples', 'server.mjs'), '--no-open'], { env: { ...process.env, GRAYLING_HOME: home, PORT: String(port) }, stdio: ['ignore', 'pipe', 'inherit'] });
    procs.push(p);
    try {
      const lines = createInterface({ input: p.stdout! });
      await new Promise<void>((resolve, reject) => {
        lines.on('line', (l) => /^Open /.test(l) && resolve());
        p.once('exit', () => reject(new Error('the example ended (the port may be taken)')));
      });
      // (http.request, not fetch: it keeps the Host header it is given.)
      const post = (headers: Record<string, string> = {}, hostName = `localhost:${port}`) =>
        new Promise<{ status: number; body: string }>((resolve, reject) => {
          const r = httpRequest({ port, host: '127.0.0.1', method: 'POST', path: '/api/suggest', headers: { 'content-type': 'application/json', host: hostName, ...headers } }, (res) => {
            let body = '';
            res.on('data', (c) => (body += c));
            res.on('end', () => resolve({ status: res.statusCode ?? 0, body }));
          });
          r.on('error', reject);
          r.end(JSON.stringify({ surface: 'text', text: 'Hello wor', client: 'tab-1' }));
        });
      const ok = await post({ origin: `http://localhost:${port}` });
      assert.equal(ok.status, 200);
      assert.equal(JSON.parse(ok.body).word, 'ld');
      assert.equal(host.frames('suggest')[0].tab, 'tab-1');
      assert.equal((await post({ origin: 'http://evil.example' })).status, 403);
      assert.equal((await post({}, 'rebinding.example:80')).status, 403);
    } finally {
      p.kill('SIGKILL');
      await host.stop();
    }
  });
});
