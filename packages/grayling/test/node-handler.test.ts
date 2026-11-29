// grayling/node: the (req, res) function for a POST route, and the checks of a request's body.
import assert from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer, request as httpRequest, type IncomingMessage, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, it } from 'node:test';
import { SUGGEST_DEFAULTS, type SuggestResponse } from '../src/index.js';
import { cleanRequest, connect, GraylingError, handler, RequestError, type GraylingSuggestRequest, type HandlerOptions } from '../src/node/index.js';
import { FakeHost, waitFor } from './fake-host.js';

const OK: SuggestResponse = { word: 'ld', next: ' is', conf: 0.9, confNext: 0.6, show: true, showNext: true, plan: 'mix' };

interface Call {
  req: GraylingSuggestRequest;
  tab?: string;
  signal?: AbortSignal;
}

const servers: Server[] = [];
afterEach(async () => {
  for (const s of servers.splice(0)) {
    s.closeAllConnections();
    await new Promise((r) => s.close(r));
  }
});

async function serve(source: Parameters<typeof handler>[0], o?: HandlerOptions, wrap?: (h: ReturnType<typeof handler>) => Parameters<typeof createServer>[1]) {
  const h = handler(source, o);
  const s = createServer(wrap ? (wrap(h) as never) : (req, res) => void h(req, res));
  servers.push(s);
  await new Promise<void>((r) => s.listen(0, '127.0.0.1', r));
  return { port: (s.address() as AddressInfo).port, server: s };
}

const stub = (answer: () => Promise<SuggestResponse | null> | SuggestResponse | null = () => OK) => {
  const calls: Call[] = [];
  return { calls, suggest: async (req: GraylingSuggestRequest, o?: { signal?: AbortSignal; tab?: string }) => (calls.push({ req, tab: o?.tab, signal: o?.signal }), answer()) };
};

async function post(port: number, body: unknown, headers: Record<string, string> = {}, method = 'POST') {
  const res = await fetch(`http://127.0.0.1:${port}/api/suggest`, {
    method,
    headers: { 'content-type': 'application/json', ...headers },
    body: method === 'POST' ? (typeof body === 'string' ? body : JSON.stringify(body)) : undefined,
  });
  const text = await res.text();
  return { status: res.status, text, json: text ? JSON.parse(text) : undefined, headers: res.headers };
}

describe('cleanRequest (as Hydor’s server checks it)', () => {
  it('keeps what a text box sends, and drops what is empty or false', () => {
    assert.deepEqual(cleanRequest({ surface: 'chat', text: 'hi', reply: 'r', prev: 'p', doc: 'd', session: 's', client: 'c', after: 'x', apart: true, want: 'fix', extra: 1 }), {
      surface: 'chat', text: 'hi', after: 'x', apart: true, want: 'fix', reply: 'r', prev: 'p', doc: 'd', session: 's', client: 'c',
    });
    assert.deepEqual(cleanRequest({ surface: 'text', text: '', reply: '', session: '', client: '', after: '', apart: false, want: 'all' }), { surface: 'text', text: '' });
  });

  it('keeps the last 4000 characters of a text, and the first 600 of the text after the caret', () => {
    const r = cleanRequest({ surface: 'doc', text: 'a'.repeat(10) + 'b'.repeat(4000), reply: 'c'.repeat(5) + 'd'.repeat(4000), after: 'e'.repeat(600) + 'f'.repeat(50) });
    assert.equal(r.text, 'b'.repeat(4000));
    assert.equal(r.reply, 'd'.repeat(4000));
    assert.equal(r.after, 'e'.repeat(600));
  });

  it('refuses what is not as it should be, with a 400 that says which field', () => {
    const bad = (body: unknown, re: RegExp) => assert.throws(() => cleanRequest(body), (e: RequestError) => e instanceof RequestError && e.status === 400 && re.test(e.message));
    bad(null, /object/);
    bad([], /object/);
    bad('x', /object/);
    bad({ text: 'a' }, /surface/);
    bad({ surface: 'mail', text: 'a' }, /surface/);
    bad({ surface: 'text' }, /text/);
    bad({ surface: 'text', text: 3 }, /text/);
    bad({ surface: 'text', text: 'a', reply: 3 }, /reply/);
    bad({ surface: 'text', text: 'a', session: 'x'.repeat(201) }, /session/);
    bad({ surface: 'text', text: 'a', client: 5 }, /client/);
    bad({ surface: 'text', text: 'a', after: 5 }, /after/);
    bad({ surface: 'text', text: 'a', apart: 'yes' }, /apart/);
    bad({ surface: 'text', text: 'a', want: 'some' }, /want/);
  });
});

describe('handler', () => {
  it('a POST gets 200 and the response; with nothing to suggest, 204', async () => {
    const src = stub();
    const { port } = await serve(src);
    const r = await post(port, { surface: 'text', text: 'Hello wor', client: 't-1' });
    assert.equal(r.status, 200);
    assert.deepEqual(r.json, OK);
    assert.match(r.headers.get('content-type') ?? '', /application\/json/);
    assert.equal(r.headers.get('cache-control'), 'no-store');
    assert.equal(src.calls[0].tab, 't-1');
    assert.equal(src.calls[0].req.text, 'Hello wor');
    const none = stub(() => null);
    const n = await serve(none);
    const r2 = await post(n.port, { surface: 'text', text: 'x' });
    assert.equal(r2.status, 204);
    assert.equal(r2.text, '');
  });

  it('the app’s settings decide whether to suggest and with what', async () => {
    let settings = { ...SUGGEST_DEFAULTS, precision: 0.4, typedWords: 33 };
    const src = stub();
    const { port } = await serve(src, { settings: () => settings });
    assert.equal((await post(port, { surface: 'chat', text: 'a', session: 's' })).status, 200);
    assert.deepEqual({ ...src.calls[0].req, surface: undefined, text: undefined, client: undefined }, {
      surface: undefined, text: undefined, client: undefined, session: 's', fix: true, precision: 0.4, next: true, cache: true, switch: true, typedWords: 33, contextWords: 100,
    });
    // Inside a text: no next word, no session cache.
    await post(port, { surface: 'chat', text: 'a', session: 's', after: 'b' });
    assert.equal(src.calls[1].req.next, false);
    assert.equal(src.calls[1].req.cache, false);
    const n = src.calls.length;
    settings = { ...settings, enabled: false };
    assert.equal((await post(port, { surface: 'text', text: 'a' })).status, 204);
    settings = { ...SUGGEST_DEFAULTS, where: { chat: false, docs: true, notes: false, other: false } };
    assert.equal((await post(port, { surface: 'chat', text: 'a' })).status, 204);
    assert.equal((await post(port, { surface: 'text', text: 'a' })).status, 204);
    assert.equal((await post(port, { surface: 'doc', text: 'a' })).status, 200);
    settings = { ...SUGGEST_DEFAULTS, midText: false, fixTypos: false };
    assert.equal((await post(port, { surface: 'text', text: 'a', after: 'b' })).status, 204);
    assert.equal((await post(port, { surface: 'text', text: 'a', want: 'fix' })).status, 204);
    assert.equal((await post(port, { surface: 'text', text: 'a' })).status, 200);
    assert.equal(src.calls.length, n + 2);
  });

  it('options() may add to the options or say no', async () => {
    const src = stub();
    const { port } = await serve(src, { options: (req, http) => (http.headers['x-who'] === 'nobody' ? false : { precision: 0.55 }) });
    assert.equal((await post(port, { surface: 'text', text: 'a' })).status, 200);
    assert.equal(src.calls[0].req.precision, 0.55);
    assert.equal((await post(port, { surface: 'text', text: 'a' }, { 'x-who': 'nobody' })).status, 204);
  });

  it('refuses what is not a good request: 405, 415, 400, 413', async () => {
    const src = stub();
    const { port } = await serve(src, { maxBytes: 2000 });
    const get = await post(port, '', {}, 'GET');
    assert.equal(get.status, 405);
    assert.equal(get.headers.get('allow'), 'POST');
    assert.equal((await post(port, { surface: 'text', text: 'a' }, { 'content-type': 'text/plain' })).status, 415);
    assert.equal((await post(port, '{not json')).status, 400);
    assert.match((await post(port, { surface: 'mail', text: 'a' })).json.error, /surface/);
    assert.equal((await post(port, { surface: 'text', text: 'a'.repeat(5000) })).status, 413);
    // Chunked, with no length to look at first.
    const big = await new Promise<number>((resolve, reject) => {
      const r = httpRequest({ port, method: 'POST', headers: { 'content-type': 'application/json', 'transfer-encoding': 'chunked' } }, (res) => (res.resume(), resolve(res.statusCode ?? 0)));
      r.on('error', reject);
      r.write('{"surface":"text","text":"');
      r.write('a'.repeat(3000));
      r.end('"}');
    });
    assert.equal(big, 413);
    assert.equal(src.calls.length, 0);
  });

  it('only a page of the same origin may ask', async () => {
    const src = stub();
    const { port } = await serve(src);
    const body = { surface: 'text', text: 'a' };
    const host = `127.0.0.1:${port}`;
    assert.equal((await post(port, body)).status, 200, 'no Origin (curl, a server)');
    assert.equal((await post(port, body, { origin: `http://${host}` })).status, 200);
    assert.equal((await post(port, body, { origin: 'http://evil.example' })).status, 403);
    assert.equal((await post(port, body, { origin: 'null' })).status, 403);
    assert.equal((await post(port, body, { 'sec-fetch-site': 'same-origin' })).status, 200);
    assert.equal((await post(port, body, { 'sec-fetch-site': 'none' })).status, 200);
    assert.equal((await post(port, body, { 'sec-fetch-site': 'cross-site' })).status, 403);
    assert.equal((await post(port, body, { 'sec-fetch-site': 'same-site' })).status, 403);
    assert.equal(src.calls.length, 4);
  });

  it('allowed hosts (against DNS rebinding), other origins by name with CORS, and the check turned off', async () => {
    const src = stub();
    const a = await serve(src, { allowedHosts: ['localhost:1'] });
    assert.equal((await post(a.port, { surface: 'text', text: 'a' })).status, 403);

    const b = await serve(src, { origins: ['https://app.example'] });
    const ok = await post(b.port, { surface: 'text', text: 'a' }, { origin: 'https://app.example', 'sec-fetch-site': 'cross-site' });
    assert.equal(ok.status, 200);
    assert.equal(ok.headers.get('access-control-allow-origin'), 'https://app.example');
    const pre = await post(b.port, '', { origin: 'https://app.example', 'access-control-request-method': 'POST' }, 'OPTIONS');
    assert.equal(pre.status, 204);
    assert.equal(pre.headers.get('access-control-allow-methods'), 'POST');
    assert.equal((await post(b.port, { surface: 'text', text: 'a' }, { origin: 'https://other.example' })).status, 403);

    const c = await serve(src, { sameOrigin: false });
    assert.equal((await post(c.port, { surface: 'text', text: 'a' }, { origin: 'http://anywhere.example', 'content-type': 'text/plain' })).status, 200);
  });

  it('the connection closing aborts the suggestion', async () => {
    let signal: AbortSignal | undefined;
    const src = { suggest: (_r: GraylingSuggestRequest, o?: { signal?: AbortSignal }) => new Promise<SuggestResponse | null>((resolve) => ((signal = o?.signal), o?.signal?.addEventListener('abort', () => resolve(null)))) };
    const { port } = await serve(src);
    const req = httpRequest({ port, method: 'POST', headers: { 'content-type': 'application/json' } });
    req.on('error', () => {});
    req.end(JSON.stringify({ surface: 'text', text: 'a' }));
    await waitFor(() => !!signal, 3000, 'the suggestion to start');
    assert.equal(signal?.aborted, false);
    req.destroy();
    await waitFor(() => signal!.aborted, 3000, 'the abort');
  });

  it('a host that is not there is 204; anything else that goes wrong is a 500 that says nothing of it', async () => {
    const down = await serve({ suggest: async () => Promise.reject(new GraylingError('unavailable', 'x')) });
    assert.equal((await post(down.port, { surface: 'text', text: 'a' })).status, 204);
    const broken = await serve({ suggest: async () => Promise.reject(new Error('secret /home/x/path')) });
    const r = await post(broken.port, { surface: 'text', text: 'a' });
    assert.equal(r.status, 500);
    assert.doesNotMatch(r.text, /secret/);
  });

  it('a body a framework has parsed already is used (req.body, or the third argument)', async () => {
    const src = stub();
    const a = await serve(src, {}, (h) => (req, res) => {
      (req as IncomingMessage & { body?: unknown }).body = { surface: 'text', text: 'parsed' };
      void h(req, res);
    });
    await fetch(`http://127.0.0.1:${a.port}/`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: 'ignored' });
    assert.equal(src.calls[0].req.text, 'parsed');
    const b = await serve(src, {}, (h) => (req, res) => void h(req, res, JSON.stringify({ surface: 'text', text: 'third' })));
    await fetch(`http://127.0.0.1:${b.port}/`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: 'ignored' });
    assert.equal(src.calls[1].req.text, 'third');
  });

  it('the page closing the connection cancels the suggestion on the host (a Grayling, against the fake host)', async () => {
    const home = mkdtempSync(join(tmpdir(), 'gn-'));
    const host = await FakeHost.start(home);
    host.handlers.set('suggest', () => 'ignore');
    const g = await connect({ home, program: null });
    try {
      const { port } = await serve(g);
      const req = httpRequest({ port, method: 'POST', headers: { 'content-type': 'application/json' } });
      req.on('error', () => {});
      req.end(JSON.stringify({ surface: 'text', text: 'a' }));
      await waitFor(() => host.frames('suggest').length === 1, 3000, 'the suggest request');
      req.destroy();
      await waitFor(() => host.frames('cancel').length === 1, 3000, 'the cancel');
      assert.equal(host.frames('cancel')[0].target, host.frames('suggest')[0].id);
    } finally {
      await g.close();
      await host.stop();
      rmSync(home, { recursive: true, force: true });
    }
  });

  it('with a Grayling (against the fake host) the page gets what the host says', async () => {
    const home = mkdtempSync(join(tmpdir(), 'gn-'));
    const host = await FakeHost.start(home);
    const g = await connect({ home, program: null });
    try {
      const { port } = await serve(g, { settings: SUGGEST_DEFAULTS });
      const r = await post(port, { surface: 'text', text: 'Hello wor', client: 'tab-9' });
      assert.equal(r.status, 200);
      assert.equal(r.json.word, 'ld');
      assert.equal(host.frames('suggest')[0].tab, 'tab-9');
      assert.equal(host.frames('suggest')[0].fix, true);
    } finally {
      await g.close();
      await host.stop();
      rmSync(home, { recursive: true, force: true });
    }
  });
});
