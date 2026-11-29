/**
 * A small `(req, res)` function for `node:http` and frameworks: it takes the POST of a text box (`attach(textarea, { url })`),
 * asks the engine host and answers 200 with the response or 204 with nothing. When the connection closes before the answer, the
 * suggestion is cancelled on the host.
 */
import type { IncomingMessage, ServerResponse } from 'node:http';
import type { SuggestRequest, SuggestResponse, SuggestSettings } from '../index.js';
import { GraylingError } from './errors.js';
import { optionsFor } from './suggest.js';
import type { GraylingRequestOptions, GraylingSuggestRequest } from './types.js';

/** What a request is refused with: an HTTP status and a message for a person. */
export class RequestError extends Error {
  override readonly name = 'RequestError';
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

const SURFACES = ['chat', 'doc', 'text'];
/** The most characters of each text field kept (the text box sends 2,000). */
const LIMIT = 4000;
/** The text after the caret: the box sends 300 characters; this keeps the first 600 of what is sent. */
const AFTER_MAX = 600;

/** A request's body, checked: a text of a few thousand characters at most per field (the last ones; the first of `after`). */
export function cleanRequest(body: unknown): SuggestRequest {
  const b = body && typeof body === 'object' && !Array.isArray(body) ? (body as Record<string, unknown>) : null;
  if (!b) throw new RequestError(400, 'Send the request as an object');
  if (typeof b.surface !== 'string' || !SURFACES.includes(b.surface)) throw new RequestError(400, 'surface: chat, doc or text');
  if (typeof b.text !== 'string') throw new RequestError(400, 'text: the text before the caret');
  const opt = (k: string, max = LIMIT) => {
    const v = b[k];
    if (v == null) return undefined;
    if (typeof v !== 'string') throw new RequestError(400, `${k}: text`);
    return v.length > max ? v.slice(-max) : v;
  };
  const id = (k: string) => {
    const v = b[k];
    if (v == null || v === '') return undefined;
    if (typeof v !== 'string' || v.length > 200) throw new RequestError(400, `${k}: a short text`);
    return v;
  };
  const req: SuggestRequest = { surface: b.surface as SuggestRequest['surface'], text: b.text.length > LIMIT ? b.text.slice(-LIMIT) : b.text };
  const reply = opt('reply');
  const prev = opt('prev');
  const doc = opt('doc');
  const session = id('session');
  const client = id('client');
  const after = b.after;
  if (after != null) {
    if (typeof after !== 'string') throw new RequestError(400, 'after: text');
    if (after) req.after = after.length > AFTER_MAX ? after.slice(0, AFTER_MAX) : after;
  }
  if (b.apart != null) {
    if (typeof b.apart !== 'boolean') throw new RequestError(400, 'apart: true or false');
    if (b.apart) req.apart = true;
  }
  if (b.want != null) {
    if (b.want !== 'all' && b.want !== 'fix') throw new RequestError(400, 'want: all or fix');
    if (b.want === 'fix') req.want = 'fix';
  }
  if (reply) req.reply = reply;
  if (prev) req.prev = prev;
  if (doc) req.doc = doc;
  if (session) req.session = session;
  if (client) req.client = client;
  return req;
}

/** What the handler asks for suggestions: a `Grayling`, or anything with its `suggest`. */
export interface SuggestSource {
  suggest(req: GraylingSuggestRequest, o?: { signal?: AbortSignal; tab?: string }): Promise<SuggestResponse | null>;
}

export interface HandlerOptions {
  /**
   * The app's own settings (`enabled`, `where`, `precision`, …), read for every request (give a function when they can change):
   * they decide whether to suggest at all and the options each request goes with (`optionsFor`).
   */
  settings?: SuggestSettings | (() => SuggestSettings);
  /**
   * Lower level than `settings`: the options of a request, or false for nothing (204). Runs after `settings`, and may be async, so
   * that it can look at who asks.
   */
  options?: (req: SuggestRequest, http: IncomingMessage) => GraylingRequestOptions | false | undefined | Promise<GraylingRequestOptions | false | undefined>;
  /** The most bytes of a body: 256 KB. */
  maxBytes?: number;
  /**
   * Only a page of the same origin may ask (true, the default): a request with an `Origin` or `Sec-Fetch-Site` of another site is
   * refused with 403, and so is one that is not `application/json` (which a page of another site cannot send without asking first).
   * false: no such check (the server checks who asks in some other way).
   */
  sameOrigin?: boolean;
  /**
   * The `Host` values the server answers to, such as `['localhost:4775']`. A server that listens on a local address should give
   * them: a page of another site can be made to point at it by name (DNS rebinding), and it then passes the same-origin check.
   */
  allowedHosts?: string[];
  /** Other origins that may ask, such as `['https://app.example.com']`: they are answered with the CORS headers. */
  origins?: string[];
}

const json = (res: ServerResponse, status: number, body: unknown) => {
  const text = JSON.stringify(body);
  res.writeHead(status, { 'content-type': 'application/json; charset=utf-8', 'content-length': Buffer.byteLength(text), 'cache-control': 'no-store' });
  res.end(text);
};
const none = (res: ServerResponse) => {
  res.writeHead(204, { 'cache-control': 'no-store' });
  res.end();
};

/** The body: what a framework has parsed already (`req.body`, or the third argument), or the stream read up to `max` bytes. */
async function readBody(req: IncomingMessage & { body?: unknown }, given: unknown, max: number): Promise<unknown> {
  const parsed = given !== undefined ? given : req.body;
  if (parsed !== undefined) {
    if (typeof parsed === 'string' || Buffer.isBuffer(parsed)) return parseJson(parsed.toString('utf8'));
    return parsed;
  }
  const length = Number(req.headers['content-length']);
  if (Number.isFinite(length) && length > max) throw new RequestError(413, 'The request is too large');
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const c of req) {
    size += (c as Buffer).length;
    if (size > max) throw new RequestError(413, 'The request is too large');
    chunks.push(c as Buffer);
  }
  return parseJson(Buffer.concat(chunks).toString('utf8'));
}

function parseJson(text: string): unknown {
  try {
    return JSON.parse(text);
  } catch {
    throw new RequestError(400, 'The body is not JSON');
  }
}

/** The origin of the page asking, if it says; refuses (403) a request from another site. Returns the origin to answer with CORS for. */
function checkOrigin(req: IncomingMessage, o: HandlerOptions): string | undefined {
  const host = req.headers.host ?? '';
  if (o.allowedHosts && !o.allowedHosts.includes(host)) throw new RequestError(403, 'This host name is not served here');
  if (o.sameOrigin === false) return undefined;
  const origin = req.headers.origin;
  const site = req.headers['sec-fetch-site'];
  if (origin && o.origins?.includes(origin)) return origin;
  if (typeof site === 'string' && site !== 'same-origin' && site !== 'none') throw new RequestError(403, 'Only the page of this server may ask');
  if (origin) {
    let h = '';
    try {
      h = new URL(origin).host;
    } catch {
      // not a URL: refused below
    }
    if (h !== host) throw new RequestError(403, 'Only the page of this server may ask');
  }
  return undefined;
}

/**
 * `(req, res) => Promise<void>` for a POST route: the body is a `SuggestRequest` (checked by `cleanRequest`), the answer 200 with a
 * `SuggestResponse`, or 204 when there is none. With Express: `app.post('/api/suggest', express.json(), handler(g))`; with Fastify:
 * `handler(g)(request.raw, reply.raw, request.body)` and `reply.hijack()`. It never throws.
 */
export function handler(source: SuggestSource, o: HandlerOptions = {}): (req: IncomingMessage, res: ServerResponse, body?: unknown) => Promise<void> {
  const max = o.maxBytes ?? 256 * 1024;
  return async (req, res, given) => {
    const ac = new AbortController();
    // The request is closed (the person typed on): the suggestion is cancelled.
    res.on('close', () => {
      if (!res.writableFinished) ac.abort();
    });
    try {
      const cors = o.sameOrigin === false ? undefined : checkOrigin(req, o);
      if (cors) {
        res.setHeader('access-control-allow-origin', cors);
        res.setHeader('vary', 'Origin');
        if (req.method === 'OPTIONS') {
          res.setHeader('access-control-allow-methods', 'POST');
          res.setHeader('access-control-allow-headers', 'content-type');
          res.setHeader('access-control-max-age', '600');
          return none(res);
        }
      }
      if (req.method !== 'POST') {
        res.setHeader('allow', 'POST');
        throw new RequestError(405, 'POST a suggest request');
      }
      if (o.sameOrigin !== false && !/^application\/json\b/i.test(String(req.headers['content-type'] ?? ''))) {
        throw new RequestError(415, 'Send the request as application/json');
      }
      const request = cleanRequest(await readBody(req, given, max));
      let options: GraylingRequestOptions | false | undefined = {};
      if (o.settings) {
        options = optionsFor(typeof o.settings === 'function' ? o.settings() : o.settings, request);
        if (!options) return none(res);
      }
      if (o.options) {
        const more = await o.options(request, req);
        if (more === false) return none(res);
        options = { ...options, ...more };
      }
      const out = await source.suggest({ ...request, ...options }, { signal: ac.signal, tab: request.client });
      if (!out || ac.signal.aborted) return none(res);
      json(res, 200, out);
    } catch (e) {
      if (res.writableEnded || res.destroyed) return;
      if (e instanceof RequestError) {
        if (e.status === 413) res.setHeader('connection', 'close');
        return json(res, e.status, { error: e.message });
      }
      // The host is not there or lost the request: nothing to suggest (not a failure of the page).
      if (e instanceof GraylingError && ['unavailable', 'closed', 'timeout', 'replaced', 'busy', 'aborted'].includes(e.code)) return none(res);
      json(res, 500, { error: 'Suggestions failed' });
    }
  };
}
