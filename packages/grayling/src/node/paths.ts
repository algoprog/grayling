/**
 * Where things are: the data and cache folders and the engine host's socket (docs/protocol.md, "Where"). The same rules as
 * crates/grayling-protocol/src/paths.rs, as plain functions of the system, the environment and a few facts about the computer,
 * so that each system's rules are tested on any system.
 */
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, readFileSync } from 'node:fs';
import { posix } from 'node:path';
import { GraylingError, messageOf } from './errors.js';

/** A Unix socket path of more than this many bytes does not fit in `sockaddr_un` everywhere. */
export const MAX_SOCKET_PATH = 100;

export type GraylingOs = 'linux' | 'macos' | 'windows';

/** Where the host listens: a Unix socket file, or a Windows named pipe (`\\.\pipe\grayling-<16 hex digits>`). */
export type GraylingSocket = { kind: 'unix'; path: string } | { kind: 'pipe'; name: string };

export interface GraylingPaths {
  /** Settings, the lock, `engine.json`, the log: private to the person. */
  data: string;
  /** Downloaded models. */
  cache: string;
  socket: GraylingSocket;
  /** `<data>/engine.lock` */
  lock: string;
  /** `<data>/engine.json` */
  info: string;
  /** `<data>/host.log` */
  log: string;
  /** `<data>/pids.json` */
  pids: string;
}

/** The facts the rules need that the environment does not give. */
export interface PathFacts {
  os: GraylingOs;
  /** Whether this process runs in a container (Docker leaves `/.dockerenv`). */
  container: boolean;
  /** The user's id (Unix) or SID (Windows), as text. */
  user: string;
}

/** The first `digits` hex digits of the SHA-256 of `input`. */
export const sha256Hex = (input: string, digits: number): string => createHash('sha256').update(input, 'utf8').digest('hex').slice(0, digits);

/** The pipe's name: `\\.\pipe\grayling-` and the first 16 hex digits of the SHA-256 of the SID, a line feed, and the data folder. */
export const pipeName = (sid: string, data: string): string => `\\\\.\\pipe\\grayling-${sha256Hex(`${sid}\n${data}`, 16)}`;

/** `base` and `name`, as Rust's `Path::join` does for a relative name: a separator only when `base` does not end in one. */
function join(os: GraylingOs, base: string, name: string): string {
  const win = os === 'windows';
  const last = base[base.length - 1];
  const sep = win ? '\\' : '/';
  const has = last === '/' || (win && last === '\\');
  return base + (has ? '' : sep) + (win ? name.replace(/\//g, '\\') : name);
}

/** The rules, for facts and an environment (`env`: a name's value, if set). Throws when there is no home folder to start from. */
export function resolvePaths(facts: PathFacts, env: (name: string) => string | undefined): GraylingPaths {
  const os = facts.os;
  const get = (k: string): string | undefined => {
    const v = env(k);
    return v ? v : undefined;
  };
  const home = (): string => {
    const h = get(os === 'windows' ? 'USERPROFILE' : 'HOME');
    if (!h) throw new GraylingError('failed', "cannot tell where this person's home folder is (HOME is not set)");
    return h;
  };
  const abs = (v: string | undefined): string | undefined => (v && posix.isAbsolute(v) ? v : undefined);
  const override = get('GRAYLING_HOME');

  let data: string;
  if (override) data = override;
  else if (os === 'linux') {
    const x = abs(get('XDG_DATA_HOME'));
    data = x ? join(os, x, 'grayling') : join(os, home(), '.local/share/grayling');
  } else if (os === 'macos') data = join(os, home(), 'Library/Application Support/Grayling');
  else {
    // Not under AppData: a packaged (Store) app's writes there are redirected into its package (two data folders, two engines), and
    // %LOCALAPPDATA%\Grayling is where the setup program installs. The person's own folder, like the other systems' dot folders.
    data = join(os, home(), '.grayling');
  }

  let cache: string;
  if (override || (facts.container && os !== 'windows')) cache = join(os, data, 'cache');
  else if (os === 'linux') {
    const x = abs(get('XDG_CACHE_HOME'));
    cache = x ? join(os, x, 'grayling') : join(os, home(), '.cache/grayling');
  } else if (os === 'macos') cache = join(os, home(), 'Library/Caches/Grayling');
  else cache = join(os, data, 'cache');

  let socket: GraylingSocket;
  if (os === 'windows') socket = { kind: 'pipe', name: pipeName(facts.user, data) };
  else {
    const runtime = os === 'linux' && !override ? abs(get('XDG_RUNTIME_DIR')) : undefined;
    const path = runtime ? join(os, runtime, 'grayling/engine.sock') : join(os, data, 'run/engine.sock');
    socket = {
      kind: 'unix',
      path: Buffer.byteLength(path) > MAX_SOCKET_PATH ? `/tmp/grayling-${facts.user}-${sha256Hex(data, 12)}/engine.sock` : path,
    };
  }
  return {
    data,
    cache,
    socket,
    lock: join(os, data, 'engine.lock'),
    info: join(os, data, 'engine.json'),
    log: join(os, data, 'host.log'),
    pids: join(os, data, 'pids.json'),
  };
}

let sid: string | undefined;

/** Windows' own `whoami.exe`, not the first `whoami` of the PATH (the one of Git's tools, which comes first in a Git Bash, takes other arguments). */
const systemWhoami = (): string => `${(process.env.SystemRoot || process.env.windir || 'C:\\Windows').replace(/[\\/]+$/, '')}\\System32\\whoami.exe`;

/** The user's SID (Windows), once: from `whoami /user /fo csv /nh`, which prints `"DOMAIN\name","S-1-5-21-…"`. */
export function windowsSid(run: () => string = () => execFileSync(systemWhoami(), ['/user', '/fo', 'csv', '/nh'], { encoding: 'utf8', windowsHide: true, timeout: 10_000 })): string {
  if (sid) return sid;
  let out: string;
  try {
    out = run();
  } catch (e) {
    throw new GraylingError('failed', `cannot tell who this person is (whoami: ${messageOf(e)})`, { cause: e });
  }
  const m = /"(S-\d+(?:-\d+)+)"/.exec(out);
  if (!m) throw new GraylingError('failed', `cannot read the user's SID from: ${out.trim()}`);
  return (sid = m[1]);
}

export const currentOs = (): GraylingOs => (process.platform === 'win32' ? 'windows' : process.platform === 'darwin' ? 'macos' : 'linux');

export interface PathsOptions {
  /** The environment the rules read (default: this process's). */
  env?: NodeJS.ProcessEnv;
  /** `GRAYLING_HOME`: keep everything in this folder (tests, and a person who keeps everything in one place). */
  home?: string;
}

/** This computer's, this person's, from the environment: the data folder, the cache, the socket. */
export function paths(o: PathsOptions = {}): GraylingPaths {
  const env = o.home ? { ...(o.env ?? process.env), GRAYLING_HOME: o.home } : (o.env ?? process.env);
  const os = currentOs();
  const user = os === 'windows' ? windowsSid() : String(process.getuid?.() ?? '');
  const container = os !== 'windows' && existsSync('/.dockerenv');
  // Windows names are not case sensitive.
  const get = os === 'windows' ? (k: string) => env[Object.keys(env).find((x) => x.toUpperCase() === k) ?? k] : (k: string) => env[k];
  return resolvePaths({ os, container, user }, get);
}

/**
 * The socket that the running host says it listens on (`<data>/engine.json`), when that is not the one the rules give this process.
 * Two clients of one person and one data folder whose environments differ (a service has no `XDG_RUNTIME_DIR`, a terminal has one)
 * compute different sockets on Linux, and the host listens on the first one's. Undefined when there is no such file, when it is
 * damaged, or when what it names is not a socket of this person's kind: not an absolute path, not a socket file, one owned by someone
 * else (Unix), not one of Grayling's pipes (Windows). Whether anything answers there is for the caller to find out.
 * (The same as `Paths::announced_socket` in crates/grayling-protocol/src/paths.rs.)
 */
export function announcedSocket(p: GraylingPaths, os: GraylingOs = currentOs()): GraylingSocket | undefined {
  let named: unknown;
  try {
    // A file of a few hundred bytes; anything much larger is not one.
    const text = readFileSync(p.info, { encoding: 'utf8', flag: 'r' });
    if (text.length > 64 * 1024) return undefined;
    const v: unknown = JSON.parse(text);
    if (!v || typeof v !== 'object' || Array.isArray(v)) return undefined;
    named = (v as { socket?: unknown }).socket;
  } catch {
    return undefined;
  }
  if (typeof named !== 'string' || !named) return undefined;
  let socket: GraylingSocket;
  if (os === 'windows') {
    if (!/^\\\\\.\\pipe\\grayling-[0-9a-fA-F]{16}$/.test(named)) return undefined;
    socket = { kind: 'pipe', name: named };
  } else {
    // Absolute, short enough for a `sockaddr_un`, no NUL (a C string would end there), and a socket file that is this person's.
    if (!posix.isAbsolute(named) || Buffer.byteLength(named) >= 108 || named.includes('\0')) return undefined;
    try {
      const st = lstatSync(named);
      if (!st.isSocket() || (process.getuid && st.uid !== process.getuid())) return undefined;
    } catch {
      return undefined;
    }
    socket = { kind: 'unix', path: named };
  }
  const same = p.socket.kind === socket.kind && (p.socket.kind === 'unix' ? p.socket.path === (socket as { path: string }).path : p.socket.name === (socket as { name: string }).name);
  return same ? undefined : socket;
}
