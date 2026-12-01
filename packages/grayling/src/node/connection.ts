/** One connection to the engine host: lines of JSON over a socket, requests answered by id, events passed on. */
import { spawn } from 'node:child_process';
import { connect as netConnect, type Socket } from 'node:net';
import { GraylingError, messageOf } from './errors.js';
import { announcedSocket, type GraylingPaths } from './paths.js';
import type { Wire } from './wire.js';

/** The longest line, in bytes (without the line feed): docs/protocol.md. */
export const MAX_LINE = 8 * 1024 * 1024;

interface Pending {
  resolve: (v: Wire) => void;
  reject: (e: Error) => void;
  timer: NodeJS.Timeout | undefined;
}

export interface ConnHandlers {
  /** `{"event": …}` lines. */
  event(e: Wire): void;
  /** Lines that were not JSON objects (counted, never shown). */
  garbage?(): void;
}

export class Conn {
  /** Resolves when the connection has ended, whoever ended it. */
  readonly closed: Promise<void>;
  isClosed = false;
  /** Why it ended. */
  reason = '';
  /** The host said `replaced`: it is about to close this connection. */
  replaced = false;
  private resolveClosed!: () => void;
  private pending = new Map<number, Pending>();
  private next = 1;
  private chunks: Buffer[] = [];
  private partial = 0;
  /** A line without an id that is an error (the host could not read a request): the handshake's. */
  onNullError?: (e: GraylingError) => void;

  constructor(
    private readonly socket: Socket,
    private readonly handlers: ConnHandlers,
  ) {
    this.closed = new Promise((r) => (this.resolveClosed = r));
    socket.setNoDelay(true);
    socket.on('data', (c: Buffer) => this.onData(c));
    socket.on('error', (e) => this.end(`the connection failed: ${messageOf(e)}`));
    socket.on('close', () => this.end('the engine host ended the connection'));
    socket.on('end', () => this.end('the engine host ended the connection'));
    if (socket.destroyed) this.end('the connection failed');
  }

  private onData(chunk: Buffer): void {
    let start = 0;
    for (;;) {
      const nl = chunk.indexOf(10, start);
      if (nl < 0) {
        const rest = chunk.subarray(start);
        this.partial += rest.length;
        if (this.partial > MAX_LINE) return this.end('the engine host sent a line longer than the protocol allows');
        if (rest.length) this.chunks.push(rest);
        return;
      }
      const last = chunk.subarray(start, nl);
      const line = this.chunks.length ? Buffer.concat([...this.chunks, last]) : last;
      this.chunks = [];
      this.partial = 0;
      if (line.length > MAX_LINE) return this.end('the engine host sent a line longer than the protocol allows');
      this.line(line);
      if (this.isClosed) return;
      start = nl + 1;
    }
  }

  private line(raw: Buffer): void {
    if (raw.length === 0) return;
    let v: unknown;
    try {
      v = JSON.parse(raw.toString('utf8'));
    } catch {
      this.handlers.garbage?.();
      return;
    }
    if (!v || typeof v !== 'object' || Array.isArray(v)) return void this.handlers.garbage?.();
    const m = v as Wire;
    if (typeof m.event === 'string') {
      try {
        this.handlers.event(m);
      } catch {
        // a listener's failure is not the connection's
      }
      return;
    }
    const id = m.id;
    if ((typeof id !== 'number' && typeof id !== 'string') || !this.pending.has(Number(id))) {
      if (id == null && m.error && typeof m.error === 'object') this.onNullError?.(errorOf(m));
      return;
    }
    const p = this.pending.get(Number(id))!;
    this.pending.delete(Number(id));
    if (p.timer) clearTimeout(p.timer);
    if (m.error && typeof m.error === 'object') {
      const e = errorOf(m);
      if (e.code === 'replaced') this.replaced = true;
      p.reject(e);
    } else p.resolve(m);
  }

  /** A request: its id (to cancel it) and its answer, which has the id and the fields of the host's answer. */
  request(op: string, fields: Wire = {}, timeoutMs = 30_000): { id: number; promise: Promise<Wire> } {
    if (this.isClosed) return { id: 0, promise: Promise.reject(new GraylingError('closed', this.reason || 'the connection has ended')) };
    const id = this.next++;
    const line = JSON.stringify({ ...fields, id, op }) + '\n';
    if (Buffer.byteLength(line) > MAX_LINE + 1) {
      return { id, promise: Promise.reject(new GraylingError('bad', `the request is longer than the protocol allows (${MAX_LINE} bytes)`)) };
    }
    const promise = new Promise<Wire>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new GraylingError('timeout', `the engine host did not answer ${op} in time`));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
    });
    try {
      this.socket.write(line, (err) => {
        if (err) this.end(`the connection failed: ${err.message}`);
      });
    } catch (e) {
      this.end(`the connection failed: ${messageOf(e)}`);
    }
    return { id, promise };
  }

  /** Gives up an answer that is no longer wanted: its promise is rejected as `aborted`, and the host is told to cancel. */
  cancel(id: number): void {
    const p = this.pending.get(id);
    if (!p) return;
    this.pending.delete(id);
    if (p.timer) clearTimeout(p.timer);
    p.reject(new GraylingError('aborted', 'the request was cancelled'));
    if (!this.isClosed) this.request('cancel', { target: id }, 5_000).promise.catch(() => {});
  }

  private end(reason: string): void {
    if (this.isClosed) return;
    this.isClosed = true;
    this.reason = reason;
    this.socket.destroy();
    const all = [...this.pending.values()];
    this.pending.clear();
    for (const p of all) {
      if (p.timer) clearTimeout(p.timer);
      p.reject(new GraylingError('closed', reason));
    }
    this.resolveClosed();
  }

  close(): void {
    this.end('the connection was closed');
  }
}

function errorOf(m: Wire): GraylingError {
  const e = m.error as Wire;
  const code = typeof e.code === 'string' ? e.code : 'failed';
  let message = typeof e.message === 'string' ? e.message : JSON.stringify(e);
  const err = new GraylingError(code, message);
  if (code === 'protocol' && Array.isArray(m.protocols)) {
    err.protocols = m.protocols.filter((p): p is number => typeof p === 'number');
    message = `${message} (the host speaks protocols ${err.protocols.join(', ')})`;
    err.message = message;
  }
  return err;
}

/** Opens one socket. Rejects when nothing listens. */
function openAt(socket: GraylingPaths['socket'], handlers: ConnHandlers): Promise<Conn> {
  const path = socket.kind === 'unix' ? socket.path : socket.name;
  return new Promise((resolve, reject) => {
    const s = netConnect({ path });
    const fail = (e: Error) => {
      s.destroy();
      reject(e);
    };
    s.once('error', fail);
    s.once('connect', () => {
      s.off('error', fail);
      resolve(new Conn(s, handlers));
    });
  });
}

/**
 * Opens the socket (the host's, not yet said hello to): the one the rules give, else the one the host says it listens on in
 * `engine.json` (a client whose environment differs from the one that started the host computes another address, on Linux).
 * Rejects when nothing listens at either, with the first one's error.
 */
export async function openSocket(paths: GraylingPaths, handlers: ConnHandlers): Promise<Conn> {
  try {
    return await openAt(paths.socket, handlers);
  } catch (e) {
    const other = announcedSocket(paths);
    if (!other) throw e;
    try {
      return await openAt(other, handlers);
    } catch {
      throw e;
    }
  }
}

// ---- starting the host ----------------------------------------------------------------------------------------------------

/** The environment names the program is given (the others are left out), besides the prefixes below. */
const KEEP_ENV = new Set([
  'PATH',
  'HOME',
  'USER',
  'LOGNAME',
  'LANG',
  'LC_ALL',
  'TMPDIR',
  'USERPROFILE',
  'LOCALAPPDATA',
  'APPDATA',
  'PROGRAMDATA',
  'SYSTEMROOT',
  'SYSTEMDRIVE',
  'WINDIR',
  'COMSPEC',
  'PATHEXT',
  'TEMP',
  'TMP',
  'CUDA_VISIBLE_DEVICES',
  'HTTPS_PROXY',
  'HTTP_PROXY',
  'ALL_PROXY',
  'NO_PROXY',
  'SSL_CERT_FILE',
  'SSL_CERT_DIR',
  'HF_ENDPOINT',
]);
const KEEP_PREFIX = ['XDG_', 'LC_', 'GRAYLING'];

/** The short environment a started host gets: what it needs to find its folders and the network, nothing else. */
export function hostEnv(env: NodeJS.ProcessEnv): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [k, v] of Object.entries(env)) {
    if (v === undefined) continue;
    const name = k.toUpperCase();
    if (KEEP_ENV.has(name) || KEEP_PREFIX.some((p) => name.startsWith(p))) out[k] = v;
  }
  return out;
}

export interface Spawned {
  /** The exit code once the program has ended (null: by a signal); undefined while it runs. */
  exit: { code: number | null } | undefined;
  /** Why it could not be started at all. */
  error: Error | undefined;
}

/** Starts `program serve` detached from this process (its own process group; Windows: no console), no stdio, a short environment. */
export function spawnHost(program: string, env: NodeJS.ProcessEnv, extraArgs: string[] = []): Spawned {
  const state: Spawned = { exit: undefined, error: undefined };
  const child = spawn(program, ['serve', ...extraArgs], { detached: true, stdio: 'ignore', windowsHide: true, env: hostEnv(env) });
  child.once('error', (e) => (state.error = e));
  child.once('exit', (code) => (state.exit = { code }));
  child.unref();
  return state;
}
