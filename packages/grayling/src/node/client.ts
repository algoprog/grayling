/** The client of the engine host: `connect()` gives a `Grayling` that finds or starts the host and stays connected to it. */
import { open } from 'node:fs/promises';
import type { SuggestJudged, SuggestResponse, SuggestSettings } from '../index.js';
import { Conn, openSocket, spawnHost } from './connection.js';
import { GraylingError, messageOf } from './errors.js';
import { paths, type GraylingPaths } from './paths.js';
import { findProgram, installProgram, programVersion, startableProgram, type InstallOptions } from './program.js';
import { correctionFromWire, correctToWire, outcomeFromWire, suggestToWire } from './suggest.js';
import {
  GRAYLING_SETTING_DEFAULTS,
  GRAYLING_SETTING_KEYS,
  type AdoptWhat,
  type ClaimedApp,
  type CorrectRequest,
  type Correction,
  type GraylingEvents,
  type GraylingSettings,
  type GraylingState,
  type GraylingSuggestRequest,
  type HostHello,
  type HostInfo,
  type LearnAction,
  type SuggestCounts,
  type SuggestOutcome,
  type TextCounts,
  type TextLine,
  type TextsProvider,
  type UsageAnswer,
} from './types.js';
import { packageVersion, versionCmp } from './version.js';
import { appsFromWire, appsToWire, fromWire, helloFromWire, infoFromWire, OPAQUE, settingsToWire, stateFromWire, toWire, type Wire } from './wire.js';

/** The protocol this client speaks (docs/protocol.md). */
export const PROTOCOL = 1;

/** All the waits, in milliseconds. The defaults are the protocol's; tests make them short. */
export interface Timeouts {
  /** How long to try to connect to a host that is starting: 15 s. */
  start: number;
  /** How long hello may take: 10 s. */
  hello: number;
  /** How long a request may take: 30 s. */
  request: number;
  /** How long a request made while the connection is down waits for it to come back: 3 s. */
  wait: number;
  /** How long to wait for the old host to let go after `replace`: 10 s. */
  replace: number;
  /** The time between tries to connect to a host that is starting: 50 ms. */
  poll: number;
  /** The wait before the first reconnect try (doubled after each failure) and its limit: 0.2 s, 5 s. */
  backoffMin: number;
  backoffMax: number;
  /** The most a provider has to write its texts: 10 min. */
  provider: number;
  /** The least time between two `provide` messages that only say the person typed: 1 min. */
  provideEvery: number;
}

export const DEFAULT_TIMEOUTS: Timeouts = {
  start: 15_000,
  hello: 10_000,
  request: 30_000,
  wait: 3_000,
  replace: 10_000,
  poll: 50,
  backoffMin: 200,
  backoffMax: 5_000,
  provider: 600_000,
  provideEvery: 60_000,
};

export interface ConnectOptions {
  /** Who this is: letters, digits, `.`, `_`, `-`, at most 40 (default `node`). Hydor: `hydor`. */
  client?: string;
  /** Tells two copies of one client apart (default none). */
  instance?: string;
  /** The client's own version (default: this package's). */
  clientVersion?: string;
  /** The `grayling` program to start when nothing answers (default: `findProgram()`). `null`: none. */
  program?: string | null;
  /** false: never start a host (and never replace one); connect to the one that runs, or fail. */
  start?: boolean;
  /** The version of the program (default: `GRAYLING_TEST_VERSION`, else what the program says, else this package's). */
  engine?: string;
  /** `GRAYLING_HOME`: keep everything in this folder (tests). */
  home?: string;
  /** The environment the paths are read from, and the host's is made from (default: this process's). */
  env?: NodeJS.ProcessEnv;
  /** The app's folder, to look for the platform package from (default: the working folder). */
  appDir?: string;
  /** Waits (for tests). */
  timeouts?: Partial<Timeouts>;
  /**
   * When no program is found (and none is given): connect to an engine that already runs (another program started it) and get the
   * program in the background, so that this client can start one when that engine ends (`setProgram`); with no engine running,
   * get the program first, then start it. `progress` hears the download (also in the background). A download that fails leaves the
   * client as it is (`programError` says why, and it reconnects to an engine as before). Only with `connect()`.
   */
  install?: boolean | Pick<InstallOptions, 'progress' | 'signal' | 'baseUrl' | 'manifest' | 'target'>;
}

export interface SuggestCallOptions {
  /** Abort it when the suggestion is no longer wanted: the host is told to cancel. */
  signal?: AbortSignal;
  /** A text box or browser tab: a newer request of the tab drops the one before (default: the request's `client`). */
  tab?: string;
}

type Listener<T> = (value: T) => void;
const sleepFor = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
const isLines = (v: unknown): v is Iterable<TextLine> | AsyncIterable<TextLine> =>
  !!v && typeof v === 'object' && (Symbol.iterator in v || Symbol.asyncIterator in v);

const emptyCounts = (): SuggestCounts => ({
  shown: 0, taken: 0, typedThrough: 0, wrong: 0, saved: 0, typedChars: 0, midShown: 0, midTaken: 0, midThrough: 0, midWrong: 0,
  midSaved: 0, fixShown: 0, fixTaken: 0, fixKept: 0,
});

/** A state for when the host cannot be asked: what was last known, saying that the host is not there. */
function unavailableState(last: GraylingState | undefined, detail: string): GraylingState {
  const zero = { since: Date.now(), total: emptyCounts(), today: emptyCounts(), week: emptyCounts(), month: emptyCounts(), year: emptyCounts() };
  return {
    settings: last?.settings ?? { ...GRAYLING_SETTING_DEFAULTS },
    status: {
      ...(last?.status ?? { llm: { state: 'off' }, model: { kind: 'base' }, training: { state: 'idle' }, usage: zero, thresholds: { judged: 0, needed: 0, fitted: false }, kept: 0, engine: '' }),
      state: 'failed',
      detail,
    },
  };
}

/** A connection to the engine host that keeps itself up. Make one with `connect()`. */
export class Grayling {
  readonly paths: GraylingPaths;
  private readonly t: Timeouts;
  private readonly env: NodeJS.ProcessEnv;
  private program: string | null;
  private readonly canStart: boolean;
  private engine: string;
  private readonly hello: Wire;

  private conn: Conn | null = null;
  private helloAnswer: HostHello | null = null;
  private closing = false;
  private reconnecting = false;
  private lastError: unknown;
  private lastState: GraylingState | undefined;
  private waiters = new Set<{ resolve: (c: Conn | null) => void; timer: NodeJS.Timeout }>();
  private nap: { timer: NodeJS.Timeout; resolve: () => void } | undefined;
  private listeners = new Map<string, Set<Listener<never>>>();
  private watched = '';
  private claimed: ClaimedApp[] | null = null;
  private provider: TextsProvider | null = null;
  private typedAt = 0;
  private providedAt = 0;
  private providedKey = '';
  private provideTimer: NodeJS.Timeout | undefined;
  /** Lines the host sent that were not JSON (a count, for people who look). */
  garbage = 0;
  /** Why the program could not be had in the background (`connect`'s `install`), when it could not. */
  programError: Error | undefined;

  /** @internal Use `connect()`. */
  constructor(o: ConnectOptions = {}) {
    const client = o.client ?? 'node';
    if (!client || client.length > 40 || !/^[A-Za-z0-9._-]+$/.test(client)) {
      throw new GraylingError('bad', 'client: letters, digits, ".", "_" and "-", at most 40');
    }
    this.t = { ...DEFAULT_TIMEOUTS, ...o.timeouts };
    this.env = o.home ? { ...(o.env ?? process.env), GRAYLING_HOME: o.home } : (o.env ?? process.env);
    this.paths = paths({ env: this.env });
    this.canStart = o.start !== false;
    this.program = this.canStart ? (o.program === undefined ? findProgram({ env: this.env, appDir: o.appDir }) : o.program) : null;
    const forced = o.engine ?? (this.env.GRAYLING_TEST_VERSION || undefined);
    this.engine = forced ?? (this.program ? programVersion(this.program, this.env) : null) ?? packageVersion();
    this.hello = {
      protocol: PROTOCOL,
      client,
      instance: o.instance ?? '',
      version: o.clientVersion ?? packageVersion(),
      engine: this.engine,
    };
  }

  // ---- connecting ----------------------------------------------------------------------------------------------------

  /** @internal */
  async open(): Promise<void> {
    this.up(await this.openConn());
  }

  /** Whether this client has a program to start the engine with. */
  get hasProgram(): boolean {
    return !!this.program;
  }

  /**
   * Gives the client the program to start the engine with, when it had none (what `installProgram` made): from now on it starts an
   * engine when none answers, and hands an older one over to its own, as a client that had a program from the start does. (Not for a
   * client made with `start: false`.)
   */
  setProgram(program: string): void {
    if (!this.canStart) return;
    this.program = program;
    const forced = this.env.GRAYLING_TEST_VERSION || undefined;
    this.engine = forced ?? programVersion(program, this.env) ?? packageVersion();
    this.hello.engine = this.engine;
  }

  /** The host's pid, version and protocol, from hello; null while there is no connection. */
  get host(): HostHello | null {
    return this.conn ? this.helloAnswer : null;
  }

  get connected(): boolean {
    return !!this.conn && !this.conn.replaced;
  }

  private async openConn(): Promise<Conn> {
    let replaced = false;
    for (let round = 0; round < 3; round++) {
      const conn = await this.connectStarting();
      let hello: HostHello;
      try {
        hello = await this.shake(conn);
      } catch (e) {
        conn.close();
        throw e;
      }
      // A client that brought a newer program than the host's asks it to hand over, and starts its own.
      const older = !!this.program && this.canStart && versionCmp(this.engine, hello.engine) > 0;
      if (!older || replaced) {
        this.helloAnswer = hello;
        return conn;
      }
      try {
        await conn.request('replace', { engine: this.engine }, this.t.hello).promise;
        replaced = true;
        // The host lets go of the lock and then closes the connections: when this one closes, ours may start.
        await Promise.race([conn.closed, sleepFor(this.t.replace)]);
        conn.close();
      } catch {
        // Too young to hand over, or it will not: it serves this client, as an older host serves a newer client.
        this.helloAnswer = hello;
        return conn;
      }
    }
    throw new GraylingError('start-failed', 'the engine host did not hand over');
  }

  private async shake(conn: Conn): Promise<HostHello> {
    let refused: GraylingError | undefined;
    conn.onNullError = (e) => {
      refused = e;
      conn.close();
    };
    try {
      const a = await conn.request('hello', this.hello, this.t.hello).promise;
      return helloFromWire(a);
    } catch (e) {
      if (refused) throw refused;
      if (e instanceof GraylingError && e.code === 'protocol') {
        const err = new GraylingError('protocol', `The engine host does not speak this client's protocol (${PROTOCOL}): ${e.message}. Update the grayling package or the grayling program.`, { cause: e });
        err.protocols = e.protocols;
        throw err;
      }
      throw e;
    }
  }

  private newSocket(): Promise<Conn> {
    return openSocket(this.paths, {
      event: (e) => this.onEvent(e),
      garbage: () => this.garbage++,
    });
  }

  /** Connects, starting the program when no host answers, and trying again every 50 ms until `timeouts.start`. */
  private async connectStarting(): Promise<Conn> {
    try {
      return await this.newSocket();
    } catch (e) {
      this.lastError = e;
    }
    if (!this.canStart) throw new GraylingError('not-running', 'the engine host is not running');
    const program = this.program;
    if (!program) {
      throw new GraylingError('no-program', 'The engine host is not running and no grayling program was found to start it. Install the package for this system (@algoprog/grayling-<platform>-<arch>), call installProgram(), or set GRAYLING_BIN.');
    }
    // Windows: not out of node_modules (a running program locks its folder); a copy in the data folder.
    const toStart = await startableProgram(program, { env: this.env });
    const deadline = Date.now() + this.t.start;
    let spawned = spawnHost(toStart, this.env);
    let lastSpawn = Date.now();
    let lastErr = messageOf(this.lastError);
    for (;;) {
      await sleepFor(this.t.poll);
      try {
        return await this.newSocket();
      } catch (e) {
        lastErr = messageOf(e);
      }
      if (spawned.error) throw new GraylingError('start-failed', `cannot start ${program}: ${spawned.error.message}`, { cause: spawned.error });
      if (spawned.exit) {
        const code = spawned.exit.code;
        // 0 or 3: another host holds the lock and is starting (or ending): wait for it, and start ours if it does not come.
        if (code === 0 || code === 3) {
          if (Date.now() - lastSpawn >= 500) {
            spawned = spawnHost(toStart, this.env);
            lastSpawn = Date.now();
          }
        } else {
          try {
            return await this.newSocket();
          } catch {
            throw new GraylingError('start-failed', `the engine host could not start (exit ${code ?? 'by a signal'})`);
          }
        }
      }
      if (Date.now() >= deadline) throw new GraylingError('start-failed', `the engine host did not answer in ${Math.round(this.t.start / 1000)} s (${lastErr})`);
    }
  }

  /** A connection is up: wake the asks that wait, put back what was watched, claimed and provided. */
  private up(conn: Conn): void {
    this.conn = conn;
    this.lastError = undefined;
    this.watched = '';
    // (Written before any waiting ask, on one socket: the host handles them in order.)
    this.syncWatch();
    if (this.claimed) void conn.request('claim', { apps: appsToWire(this.claimed) }, this.t.request).promise.catch(() => {});
    if (this.provider) void this.sendProvide(true).catch(() => {});
    for (const w of this.waiters) {
      clearTimeout(w.timer);
      w.resolve(conn);
    }
    this.waiters.clear();
    this.emit('connect', this.helloAnswer!);
    if (this.has('state')) void this.state().then((s) => this.emit('state', s), () => {});
    void conn.closed.then(() => this.down(conn));
  }

  private down(conn: Conn): void {
    if (this.conn !== conn) return;
    this.conn = null;
    this.watched = '';
    this.providedKey = '';
    this.emit('disconnect', { reason: conn.reason });
    // Whoever watches the state is told at once that there is none to ask (and the real one comes with the reconnect).
    if (!this.closing && this.has('state')) this.emit('state', unavailableState(this.lastState, `The engine host is not reachable (${conn.reason})`));
    if (!this.closing) void this.reconnect();
  }

  /** Connects again, with a wait that grows from 0.2 s to 5 s while the host is not there. */
  private async reconnect(): Promise<void> {
    if (this.reconnecting) return;
    this.reconnecting = true;
    let delay = this.t.backoffMin;
    try {
      while (!this.closing) {
        await new Promise<void>((resolve) => {
          this.nap = { resolve, timer: setTimeout(resolve, delay) };
        });
        this.nap = undefined;
        if (this.closing) return;
        try {
          const conn = await this.openConn();
          if (this.closing) return void conn.close();
          this.up(conn);
          return;
        } catch (e) {
          this.lastError = e;
          delay = Math.min(delay * 2, this.t.backoffMax);
        }
      }
    } finally {
      this.reconnecting = false;
    }
  }

  /** The connection, waiting up to `ms` for it to come back; null when it did not (or the client was closed, or `signal` aborted). */
  private waitUp(ms: number, signal?: AbortSignal): Promise<Conn | null> {
    if (this.conn && !this.conn.replaced) return Promise.resolve(this.conn);
    if (this.closing || signal?.aborted) return Promise.resolve(null);
    return new Promise((resolve) => {
      const w = {
        resolve: (c: Conn | null) => (signal?.removeEventListener('abort', onAbort), resolve(c)),
        timer: setTimeout(() => (this.waiters.delete(w), w.resolve(null)), ms),
      };
      const onAbort = () => (clearTimeout(w.timer), this.waiters.delete(w), w.resolve(null));
      signal?.addEventListener('abort', onAbort, { once: true });
      this.waiters.add(w);
    });
  }

  private unavailable(): GraylingError {
    const why = this.lastError ? `: ${messageOf(this.lastError)}` : '';
    return new GraylingError('unavailable', `The engine host is not reachable${why}`);
  }

  /** A request and its answer; made while the connection is down it waits for it (up to `timeouts.wait`), and once more after `replaced`. */
  private async call(op: string, fields: Wire = {}): Promise<Wire> {
    for (let attempt = 0; ; attempt++) {
      const conn = await this.waitUp(this.t.wait);
      if (!conn) throw this.unavailable();
      try {
        return await conn.request(op, fields, this.t.request).promise;
      } catch (e) {
        if (attempt === 0 && e instanceof GraylingError && e.code === 'replaced') continue;
        throw e;
      }
    }
  }

  // ---- events --------------------------------------------------------------------------------------------------------

  private has(event: string): boolean {
    return (this.listeners.get(event)?.size ?? 0) > 0;
  }

  private emit<K extends keyof GraylingEvents>(event: K, value: GraylingEvents[K]): void {
    for (const f of [...(this.listeners.get(event) ?? [])]) {
      try {
        (f as Listener<GraylingEvents[K]>)(value);
      } catch {
        // a listener's failure is not the client's
      }
    }
  }

  /** Listens to an event; returns what stops listening. `state` and `claims` are watched on the host while someone listens. */
  on<K extends keyof GraylingEvents>(event: K, fn: Listener<GraylingEvents[K]>): () => void {
    let set = this.listeners.get(event);
    if (!set) this.listeners.set(event, (set = new Set()));
    set.add(fn as Listener<never>);
    this.syncWatch();
    return () => this.off(event, fn);
  }

  off<K extends keyof GraylingEvents>(event: K, fn: Listener<GraylingEvents[K]>): void {
    this.listeners.get(event)?.delete(fn as Listener<never>);
    this.syncWatch();
  }

  /** The host's state whenever it changes (at most every 150 ms): `on('state', fn)`. */
  watch(fn: Listener<GraylingState>): () => void {
    return this.on('state', fn);
  }

  /** What the host is told to send: the events someone listens to. */
  private syncWatch(): void {
    const events = (['state', 'claims'] as const).filter((e) => this.has(e));
    const key = events.join(',');
    const conn = this.conn;
    if (!conn || key === this.watched || (key === '' && this.watched === '')) return;
    this.watched = key;
    void conn.request('watch', { events }, this.t.request).promise.catch(() => {});
  }

  private onEvent(e: Wire): void {
    switch (e.event) {
      case 'state':
        this.emit('state', (this.lastState = stateFromWire(e)));
        break;
      case 'claims':
        this.emit('claims', appsFromWire(e.apps));
        break;
      case 'texts':
        void this.runProvider(e);
        break;
    }
  }

  // ---- suggestions ---------------------------------------------------------------------------------------------------

  /** A suggestion, or null (and `suggestRaw` says why): off, still starting, cancelled by a newer one of the tab, or the host is not there. */
  async suggest(req: GraylingSuggestRequest, o: SuggestCallOptions = {}): Promise<SuggestResponse | null> {
    return (await this.suggestRaw(req, o)).response;
  }

  /** `suggest`, with the reason there was none: `starting`, `dropped`, `memory`, `failed`, `off`, `elsewhere`, `unavailable`, `aborted`, `timeout`. */
  async suggestRaw(req: GraylingSuggestRequest, o: SuggestCallOptions = {}): Promise<SuggestOutcome<SuggestResponse>> {
    if (o.signal?.aborted) return { response: null, why: 'aborted' };
    const conn = await this.waitUp(this.t.wait, o.signal);
    if (!conn) return { response: null, why: o.signal?.aborted ? 'aborted' : 'unavailable' };
    const { id, promise } = conn.request('suggest', suggestToWire(req, o.tab), this.t.request);
    const onAbort = () => conn.cancel(id);
    o.signal?.addEventListener('abort', onAbort, { once: true });
    try {
      return outcomeFromWire(await promise, req);
    } catch (e) {
      const code = e instanceof GraylingError ? e.code : '';
      if (code === 'aborted') return { response: null, why: 'aborted' };
      if (code === 'timeout') {
        if (!conn.isClosed) void conn.request('cancel', { target: id }, 5_000).promise.catch(() => {});
        return { response: null, why: 'timeout' };
      }
      if (code === 'closed' || code === 'replaced') return { response: null, why: 'unavailable' };
      throw e;
    } finally {
      o.signal?.removeEventListener('abort', onAbort);
    }
  }

  /**
   * Whole-sentence correction (a preview): the sentence the person has just finished, fixed (each change shown only when the model is sure
   * of it) or improved. Null when there is none (`correctRaw` says why).
   */
  async correct(req: CorrectRequest, o: SuggestCallOptions = {}): Promise<Correction | null> {
    return (await this.correctRaw(req, o)).response;
  }

  /**
   * `correct`, with the reason there was none: `off`, `no language model`, `nothing to fix`, `busy`, `starting`, `dropped`, `memory`,
   * `failed`, `unavailable`, `aborted`, `timeout`.
   */
  async correctRaw(req: CorrectRequest, o: SuggestCallOptions = {}): Promise<SuggestOutcome<Correction>> {
    if (o.signal?.aborted) return { response: null, why: 'aborted' };
    const conn = await this.waitUp(this.t.wait, o.signal);
    if (!conn) return { response: null, why: o.signal?.aborted ? 'aborted' : 'unavailable' };
    const { id, promise } = conn.request('correct', correctToWire(req, o.tab), this.t.request);
    const onAbort = () => conn.cancel(id);
    o.signal?.addEventListener('abort', onAbort, { once: true });
    try {
      return correctionFromWire(await promise, req);
    } catch (e) {
      const code = e instanceof GraylingError ? e.code : '';
      if (code === 'aborted') return { response: null, why: 'aborted' };
      if (code === 'timeout') {
        if (!conn.isClosed) void conn.request('cancel', { target: id }, 5_000).promise.catch(() => {});
        return { response: null, why: 'timeout' };
      }
      if (code === 'closed' || code === 'replaced') return { response: null, why: 'unavailable' };
      throw e;
    } finally {
      o.signal?.removeEventListener('abort', onAbort);
    }
  }

  /** A text box got the focus: what is set up is loaded (the first one ever starts the set-up). Null when the host is not there. */
  async warm(): Promise<GraylingState | null> {
    try {
      return this.remember(stateFromWire(await this.call('warm')));
    } catch (e) {
      if (isDown(e)) return null;
      throw e;
    }
  }

  /**
   * Try again now, after a failed download or a language model that did not start: the host forgets the failures it was waiting out and
   * starts again at once (a download goes on from what is there). Null when the host is not there.
   */
  async retry(): Promise<GraylingState | null> {
    try {
      return this.remember(stateFromWire(await this.call('retry')));
    } catch (e) {
      if (isDown(e)) return null;
      throw e;
    }
  }

  /** Chat text for the session cache (the person's own words are `own: true`). Best effort: nothing happens when the host is not there. */
  async session(id: string, texts: string[], own?: boolean[]): Promise<void> {
    try {
      await this.call('session', { session: id, texts, ...(own ? { own } : {}) });
    } catch (e) {
      if (!isDown(e)) throw e;
    }
  }

  // ---- state and settings --------------------------------------------------------------------------------------------

  private remember(s: GraylingState): GraylingState {
    return (this.lastState = s);
  }

  /**
   * The settings and the status. When the host cannot be reached it is still an answer: the last state known, with `status.state`
   * `failed` and the reason in `status.detail`.
   */
  async state(): Promise<GraylingState> {
    try {
      return this.remember(stateFromWire(await this.call('state')));
    } catch (e) {
      if (isDown(e)) {
        const why = e instanceof GraylingError ? e.message : messageOf(e);
        return unavailableState(this.lastState, /not reachable/.test(why) ? why : `The engine host is not reachable (${why})`);
      }
      throw e;
    }
  }

  /** Changes some of the host's settings (shared by every client); every field is checked, and a bad one is the error `bad`. */
  async set(patch: Partial<GraylingSettings>): Promise<GraylingState> {
    return this.remember(stateFromWire(await this.call('set', { settings: settingsToWire(patch) })));
  }

  // ---- counts, kept words, learning ----------------------------------------------------------------------------------

  /** Adds counts (and judged guesses) of what suggestions did: never any text. Gives this client's usage and thresholds. */
  async usage(counts: Partial<SuggestCounts>, judged?: SuggestJudged): Promise<UsageAnswer> {
    const body = toWire({ counts, ...(judged ? { judged } : {}) }, OPAQUE.usage);
    const a = await this.call('usage', body);
    return fromWire<UsageAnswer>({ usage: a.usage, thresholds: a.thresholds });
  }

  /** Starts this client's counts again from nothing (and what was judged with them). */
  async resetUsage(): Promise<GraylingState> {
    return this.remember(stateFromWire(await this.call('usage.reset')));
  }

  /** A word the person kept as typed: never offered as a typo again, to any client. How many are kept now. */
  async keep(word: string): Promise<number> {
    return Number((await this.call('keep', { word })).kept ?? 0);
  }

  /** Forgets every kept word. */
  async forgetKept(): Promise<GraylingState> {
    return this.remember(stateFromWire(await this.call('kept.forget')));
  }

  /** Controls learning: `now` (also goes on with a paused run), `pause`, `stop`, `forget` (the personal model). */
  async learn(action: LearnAction): Promise<GraylingState> {
    return this.remember(stateFromWire(await this.call('learn', { action })));
  }

  // ---- providing texts, claiming ---------------------------------------------------------------------------------------

  /**
   * Says this client has texts to learn from (`fn`), or no longer (`null`). When a learning run begins the host asks for them and
   * `fn` writes them (see `TextsProvider`). Call it again with `typedAt` (milliseconds; 0: unknown) when the person has typed: it
   * is sent at most once a minute. It is put back after a reconnect.
   */
  async provide(fn: TextsProvider | null, typedAt = 0): Promise<void> {
    const was = !!this.provider;
    this.provider = fn;
    this.typedAt = typedAt;
    if (!fn || !was) {
      clearTimeout(this.provideTimer);
      this.provideTimer = undefined;
      await this.sendProvide(true);
      return;
    }
    const wait = this.providedAt + this.t.provideEvery - Date.now();
    if (wait <= 0) await this.sendProvide(false);
    else if (!this.provideTimer) {
      this.provideTimer = setTimeout(() => {
        this.provideTimer = undefined;
        void this.sendProvide(false).catch(() => {});
      }, wait);
      this.provideTimer.unref?.();
    }
  }

  private async sendProvide(force: boolean): Promise<void> {
    const conn = this.conn;
    if (!conn || conn.replaced) return;
    const body = { on: !!this.provider, typed_at: this.typedAt };
    const key = JSON.stringify(body);
    if (!force && key === this.providedKey) return;
    this.providedKey = key;
    this.providedAt = Date.now();
    await conn.request('provide', body, this.t.request).promise;
  }

  private async runProvider(e: Wire): Promise<void> {
    const conn = this.conn;
    if (!conn) return;
    const ref = String(e.ref ?? '');
    const reply = (fields: Wire) => conn.request('texts', { ref, ...fields }, this.t.request).promise.catch(() => {});
    const fn = this.provider;
    if (!fn) return void (await reply({ error: 'this client has no texts to give' }));
    const ac = new AbortController();
    const timer = setTimeout(() => ac.abort(), this.t.provider);
    try {
      const n = (v: unknown) => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
      const job = { file: String(e.file ?? ''), since: n(e.since), until: n(e.until), freshSince: n(e.fresh_since), signal: ac.signal };
      const out = await fn(job);
      const counts = isLines(out) ? await writeTexts(job.file, out, job.freshSince, ac.signal) : out;
      if (!counts || typeof counts !== 'object') throw new Error('the texts provider returned neither the lines nor their counts');
      const c = counts as Partial<TextCounts>;
      await reply({ user: n(c.user), agent: n(c.agent), doc: n(c.doc), fresh: n(c.fresh) });
    } catch (err) {
      await reply({ error: messageOf(err).slice(0, 500) });
    } finally {
      clearTimeout(timer);
    }
  }

  /** The programs of this client that show suggestions of their own: the desktop app leaves them alone. They are this connection's. */
  async claim(apps: ClaimedApp[]): Promise<void> {
    this.claimed = apps;
    const conn = this.conn;
    if (conn && !conn.replaced) await conn.request('claim', { apps: appsToWire(apps) }, this.t.request).promise;
  }

  // ---- the rest --------------------------------------------------------------------------------------------------------

  /** Brings in what an earlier Hydor kept for itself, once, each only where the host has none. What was adopted. */
  async adopt(what: AdoptWhat): Promise<string[]> {
    const { venvGpu, ...rest } = what;
    const body: Wire = { ...rest, ...(venvGpu !== undefined ? { venv_gpu: venvGpu } : {}) };
    const a = await this.call('adopt', body);
    return Array.isArray(a.adopted) ? a.adopted.map(String) : [];
  }

  /** The host's process, folders and clients. */
  async info(): Promise<HostInfo> {
    return infoFromWire(await this.call('info'));
  }

  /**
   * Asks the host to end, and ends this client (it would otherwise start the host again). With `ifAlone` the host ends only when this
   * is the only connection it has; the answer says whether it is ending (this client ends either way).
   */
  async stopHost(options: { ifAlone?: boolean } = {}): Promise<boolean> {
    let stopping = true;
    try {
      const a = await this.call('stop', options.ifAlone ? { if_alone: true } : undefined);
      if (options.ifAlone && a.stopping === false) stopping = false;
    } finally {
      await this.close();
    }
    return stopping;
  }

  /** Ends the connection, and does not connect again. The host goes on (it ends itself ten minutes after the last client left). */
  async close(): Promise<void> {
    this.closing = true;
    clearTimeout(this.provideTimer);
    if (this.nap) {
      clearTimeout(this.nap.timer);
      this.nap.resolve();
    }
    for (const w of this.waiters) {
      clearTimeout(w.timer);
      w.resolve(null);
    }
    this.waiters.clear();
    const conn = this.conn;
    if (conn) {
      conn.close();
      await conn.closed;
    }
  }
}

const isDown = (e: unknown): boolean => e instanceof GraylingError && ['unavailable', 'closed', 'timeout', 'replaced'].includes(e.code);

/** Writes the lines to `file` (JSON lines) and counts them. */
async function writeTexts(file: string, lines: Iterable<TextLine> | AsyncIterable<TextLine>, freshSince: number, signal: AbortSignal): Promise<TextCounts> {
  const counts: TextCounts = { user: 0, agent: 0, doc: 0, fresh: 0 };
  // Opened for writing without being made: the host made it, private, and it stays so.
  const fh = await open(file, 'w');
  try {
    let batch = '';
    for await (const l of lines as AsyncIterable<TextLine>) {
      if (signal.aborted) throw new Error('the texts took too long');
      if (!l || (l.kind !== 'user' && l.kind !== 'agent' && l.kind !== 'doc') || typeof l.text !== 'string' || typeof l.ts !== 'number' || !Number.isFinite(l.ts)) {
        throw new Error('a text line needs kind (user, agent or doc), text and ts');
      }
      counts[l.kind]++;
      if (l.kind === 'user' && l.ts > freshSince) counts.fresh++;
      batch += JSON.stringify(l) + '\n';
      if (batch.length > 1 << 16) {
        await fh.write(batch);
        batch = '';
      }
    }
    if (batch) await fh.write(batch);
  } finally {
    await fh.close();
  }
  return counts;
}

/** Connects to the engine host, starting the `grayling` program when none answers. Rejects when it cannot (`GraylingError`). */
export async function connect(o: ConnectOptions = {}): Promise<Grayling> {
  const g = new Grayling(o);
  if (!o.install || g.hasProgram || o.start === false || o.program === null) {
    await g.open();
    return g;
  }
  const opts = o.install === true ? {} : o.install;
  const install = () => installProgram({ ...opts, env: o.env, home: o.home });
  try {
    await g.open();
  } catch (e) {
    if (!(e instanceof GraylingError) || e.code !== 'no-program') throw e;
    // No engine runs: the program first, then an engine of this client's own.
    g.setProgram(await install());
    await g.open();
    return g;
  }
  // An engine runs already and answered: the program comes meanwhile, for the day that engine ends.
  void install().then(
    (program) => g.setProgram(program),
    (e) => void (g.programError = e instanceof Error ? e : new Error(String(e))),
  );
  return g;
}

export { GRAYLING_SETTING_KEYS };
export type { SuggestSettings };
