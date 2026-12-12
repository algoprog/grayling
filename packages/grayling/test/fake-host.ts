// A fake engine host written in JS: a net server on the unix socket of a temp GRAYLING_HOME, speaking docs/protocol.md. What each
// op answers can be replaced per test; every frame it received is kept.
import { mkdirSync, rmSync } from 'node:fs';
import { createServer, type Server, type Socket } from 'node:net';
import { dirname } from 'node:path';
import { paths } from '../src/node/index.js';

export type Frame = Record<string, any>;
export type Reply = Frame | 'ignore' | { error: { code: string; message: string }; extra?: Frame } | void;

export class FakeConn {
  frames: Frame[] = [];
  helloed = false;
  private buf = '';
  constructor(
    readonly host: FakeHost,
    readonly socket: Socket,
  ) {
    socket.on('data', (d) => {
      this.buf += d.toString('utf8');
      let i: number;
      while ((i = this.buf.indexOf('\n')) >= 0) {
        const line = this.buf.slice(0, i);
        this.buf = this.buf.slice(i + 1);
        void this.line(line);
      }
    });
    socket.on('error', () => {});
    socket.on('close', () => host.conns.delete(this));
  }
  send(obj: Frame): void {
    this.sendRaw(JSON.stringify(obj) + '\n');
  }
  sendRaw(s: string | Buffer): void {
    if (!this.socket.destroyed) this.socket.write(s);
  }
  destroy(): void {
    this.socket.destroy();
  }
  private async line(line: string): Promise<void> {
    let f: Frame;
    try {
      f = JSON.parse(line);
    } catch {
      return;
    }
    this.frames.push(f);
    this.host.received.push(f);
    this.host.onFrame?.(f);
    const r = await this.host.answer(f, this);
    if (r === 'ignore') return;
    if (r && 'error' in r) return this.send({ id: f.id, error: r.error, ...(r as any).extra });
    this.send({ id: f.id, ...(r ?? { ok: true }) });
  }
}

export interface FakeOptions {
  engine?: string;
  protocols?: number[];
  pid?: number;
  /** A `replace` from a newer client is taken (answers ok, closes everyone, and ends). */
  replaceable?: boolean;
}

export const snakeState = (engine: string): Frame => ({
  settings: { llm: 'auto', quant: 'q8', threads: 0, personalise: true, schedule: 'nightly', user_weight: 4, train_threads: 0, train_gpu: true, mirror: '' },
  status: {
    state: 'ready',
    llm: { state: 'memory', free_mb: 100, total_mb: 4000, need_mb: 8000 },
    model: { kind: 'personal', trained_at: 1700000000000, tokens: 12345, languages: { eng_Latn: 10, ell_Grek: 2 } },
    training: { state: 'running', progress: { done: 1, total: 4 }, started_at: 5, last_at: 4, no_gpu: 'no card', device: { kind: 'cpu' } },
    stats: { requests: 3, p50_ms: 11, p90_ms: 30 },
    usage: { since: 1, total: counts(1), today: counts(2), week: counts(3), month: counts(4), year: counts(5) },
    thresholds: { judged: 5, needed: 400, fitted: false },
    kept: 2,
    engine,
  },
});

export const counts = (n: number): Frame => ({
  shown: n, taken: n, typed_through: n, wrong: n, saved: n, typed_chars: n, mid_shown: n, mid_taken: n, mid_through: n, mid_wrong: n,
  mid_saved: n, fix_shown: n, fix_taken: n, fix_kept: n,
});

export class FakeHost {
  conns = new Set<FakeConn>();
  received: Frame[] = [];
  /** Per op: what to answer (replaces the default). */
  handlers = new Map<string, (f: Frame, c: FakeConn) => Reply | Promise<Reply>>();
  engine: string;
  pid: number;
  settings: Frame = {};
  private server!: Server;
  readonly socketPath: string;
  private readonly isPipe: boolean;
  onEnd?: () => void;
  onFrame?: (f: Frame) => void;

  constructor(
    readonly home: string,
    readonly o: FakeOptions = {},
  ) {
    this.engine = o.engine ?? '0.1.0';
    this.pid = o.pid ?? process.pid;
    const s = paths({ home }).socket;
    // A Unix socket file, or (Windows) the named pipe's full name.
    this.socketPath = s.kind === 'unix' ? s.path : s.name;
    this.isPipe = s.kind !== 'unix';
  }

  static async start(home: string, o: FakeOptions = {}): Promise<FakeHost> {
    const h = new FakeHost(home, o);
    await h.listen();
    return h;
  }

  listen(): Promise<void> {
    mkdirSync(this.isPipe ? this.home : dirname(this.socketPath), { recursive: true, mode: 0o700 });
    if (!this.isPipe) rmSync(this.socketPath, { force: true });
    this.server = createServer((s) => {
      const c = new FakeConn(this, s);
      this.conns.add(c);
    });
    return new Promise((resolve, reject) => {
      this.server.once('error', reject);
      this.server.listen(this.socketPath, resolve);
    });
  }

  /** Drops every connection; the host goes on listening. */
  drop(): void {
    for (const c of [...this.conns]) c.destroy();
  }

  /** Ends: no more connections, and the socket file gone. */
  async stop(): Promise<void> {
    this.drop();
    await new Promise<void>((r) => this.server.close(() => r()));
    if (!this.isPipe) rmSync(this.socketPath, { force: true });
  }

  frames(op: string): Frame[] {
    return this.received.filter((f) => f.op === op);
  }

  broadcast(obj: Frame): void {
    for (const c of this.conns) if (c.helloed) c.send(obj);
  }

  async answer(f: Frame, c: FakeConn): Promise<Reply> {
    if (f.op === 'hello') {
      const protocols = this.o.protocols ?? [1];
      if (!protocols.includes(f.protocol)) return { error: { code: 'protocol', message: 'not a protocol this host speaks' }, extra: { protocols } } as Reply;
      c.helloed = true;
      return { protocol: protocols[0], engine: this.engine, pid: this.pid };
    }
    if (!c.helloed) {
      c.send({ id: f.id ?? null, error: { code: 'hello', message: 'say hello first' } });
      c.destroy();
      return 'ignore';
    }
    const h = this.handlers.get(f.op);
    if (h) return h(f, c);
    switch (f.op) {
      case 'warm':
      case 'retry':
      case 'state':
        return snakeState(this.engine);
      case 'set':
        this.settings = { ...this.settings, ...f.settings };
        return { ...snakeState(this.engine), settings: { ...snakeState(this.engine).settings, ...this.settings } };
      case 'suggest':
        return {
          word: 'ld', next: ' is', conf: 0.9, conf_next: 0.6, theta: 0.5, show: true, show_next: true, plan: 'mix', lang: 'eng_Latn', model: 'base', rows: 3,
          ms: { total: 12, llm: 5, slm: 7 },
        };
      case 'usage':
        return { usage: snakeState(this.engine).status.usage, thresholds: snakeState(this.engine).status.thresholds };
      case 'usage.reset':
      case 'kept.forget':
      case 'learn':
        return snakeState(this.engine);
      case 'keep':
        return { kept: 3 };
      case 'adopt':
        return { adopted: ['usage', 'kept'] };
      case 'info':
        return {
          pid: this.pid, engine: this.engine, data: this.home, cache: `${this.home}/cache`, log: `${this.home}/host.log`, worker_mb: 50, llama_pid: 77,
          clients: [...this.conns].map(() => ({ client: 'x', instance: '', version: '1', since: 1 })),
        };
      case 'stop':
        if (f.if_alone && this.conns.size > 1) return { ok: true, stopping: false };
        setTimeout(() => void this.stop().then(() => this.onEnd?.()), 10);
        return f.if_alone ? { ok: true, stopping: true } : { ok: true };
      case 'replace':
        if (this.o.replaceable) {
          setTimeout(() => void this.stop().then(() => this.onEnd?.()), 30);
          return { ok: true };
        }
        return { error: { code: 'cannot', message: 'not replaceable' } } as Reply;
      default:
        return { ok: true };
    }
  }
}

export async function waitFor(cond: () => boolean | Promise<boolean>, ms = 5000, what = 'condition'): Promise<void> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (await cond()) return;
    await new Promise((r) => setTimeout(r, 15));
  }
  throw new Error(`timed out waiting for ${what}`);
}

export const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
