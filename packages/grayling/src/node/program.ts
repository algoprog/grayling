/** Finding the `grayling` program, and downloading it when it is not there. */
import { execFileSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { accessSync, chmodSync, constants, createReadStream, readFileSync, statSync } from 'node:fs';
import { copyFile, mkdir, open, readdir, readFile, rename, rm, stat, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { dirname, join, resolve, sep } from 'node:path';
import { fromTarGz, fromZip } from './archive.js';
import { hostEnv } from './connection.js';
import { GraylingError, messageOf } from './errors.js';
import { paths, type PathsOptions } from './paths.js';
import { packageRoot, packageVersion } from './version.js';

/** The systems a program is built for (Rust target triples). */
export const TARGETS = [
  'x86_64-unknown-linux-gnu',
  'aarch64-unknown-linux-gnu',
  'aarch64-apple-darwin',
  'x86_64-apple-darwin',
  'x86_64-pc-windows-msvc',
  'aarch64-pc-windows-msvc',
] as const;
export type Target = (typeof TARGETS)[number];

/** The npm package of each target (`optionalDependencies` of `grayling`, see packages/platforms). In a scope, where nobody else can make packages. */
export const PLATFORM_PACKAGES: Record<Target, { name: string; os: string; cpu: string; libc?: string }> = {
  'x86_64-unknown-linux-gnu': { name: '@algoprog/grayling-linux-x64', os: 'linux', cpu: 'x64', libc: 'glibc' },
  'aarch64-unknown-linux-gnu': { name: '@algoprog/grayling-linux-arm64', os: 'linux', cpu: 'arm64', libc: 'glibc' },
  'aarch64-apple-darwin': { name: '@algoprog/grayling-darwin-arm64', os: 'darwin', cpu: 'arm64' },
  'x86_64-apple-darwin': { name: '@algoprog/grayling-darwin-x64', os: 'darwin', cpu: 'x64' },
  'x86_64-pc-windows-msvc': { name: '@algoprog/grayling-win32-x64', os: 'win32', cpu: 'x64' },
  'aarch64-pc-windows-msvc': { name: '@algoprog/grayling-win32-arm64', os: 'win32', cpu: 'arm64' },
};

let musl: boolean | undefined;
/** Whether this Linux uses musl (Alpine): the report of Node says which C library it runs on. */
function isMusl(): boolean {
  if (musl !== undefined) return musl;
  try {
    const report = process.report?.getReport() as unknown as { header?: { glibcVersionRuntime?: string } } | undefined;
    musl = !report?.header?.glibcVersionRuntime;
  } catch {
    musl = false;
  }
  return musl;
}

/** The target this process runs on, or null when no program is published for it (32-bit, musl, other systems). */
export function currentTarget(platform: string = process.platform, arch: string = process.arch, onMusl?: boolean): Target | null {
  if (platform === 'linux') {
    if (onMusl ?? isMusl()) return null;
    return arch === 'x64' ? 'x86_64-unknown-linux-gnu' : arch === 'arm64' ? 'aarch64-unknown-linux-gnu' : null;
  }
  if (platform === 'darwin') return arch === 'arm64' ? 'aarch64-apple-darwin' : arch === 'x64' ? 'x86_64-apple-darwin' : null;
  if (platform === 'win32') return arch === 'x64' ? 'x86_64-pc-windows-msvc' : arch === 'arm64' ? 'aarch64-pc-windows-msvc' : null;
  return null;
}

const exeName = (): string => (process.platform === 'win32' ? 'grayling.exe' : 'grayling');

/** Whether `file` is a program that can be run (on Unix: made executable when it is not, as an npm install may leave it). */
function runnable(file: string): boolean {
  try {
    if (!statSync(file).isFile()) return false;
    if (process.platform === 'win32') return true;
    try {
      accessSync(file, constants.X_OK);
    } catch {
      chmodSync(file, 0o755);
      accessSync(file, constants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

export interface FindProgramOptions extends PathsOptions {
  /** A path of one's own (it is used when it exists). */
  program?: string;
  /** The app's folder, to look for the platform package from (default: the working folder). */
  appDir?: string;
}

/**
 * The `grayling` program to start: `program`, `GRAYLING_BIN`, the platform package (`@algoprog/grayling-<platform>-<arch>`, looked for from
 * this module and from the app's folder), `<data>/bin/<version>/grayling[.exe]` (what `installProgram` makes). Null when none is
 * there. Each is used only when the file exists.
 */
export function findProgram(o: FindProgramOptions = {}): string | null {
  const env = o.env ?? process.env;
  for (const p of [o.program, env.GRAYLING_BIN]) if (p && runnable(p)) return p;
  const target = currentTarget();
  if (target) {
    const pkg = PLATFORM_PACKAGES[target].name;
    const from = [createRequire(import.meta.url), createRequire(join(o.appDir ?? process.cwd(), 'noop.js'))];
    for (const req of from) {
      try {
        const file = join(dirname(req.resolve(`${pkg}/package.json`)), 'bin', exeName());
        if (runnable(file)) return file;
      } catch {
        // not installed there
      }
    }
  }
  try {
    const file = join(paths(o).data, 'bin', packageVersion(), exeName());
    if (runnable(file)) return file;
  } catch {
    // no data folder to look in
  }
  return null;
}

/** Whether `file` is inside a package folder (a `node_modules` folder somewhere above it). */
function inPackage(file: string): boolean {
  return resolve(file).split(sep).includes('node_modules');
}

const hashes = new Map<string, string>();

/** The SHA-256 of a file, kept for as long as its size and modification time are the same. */
async function sha256Cached(file: string): Promise<string> {
  const st = await stat(file);
  const key = `${file}\n${st.size}\n${st.mtimeMs}`;
  let h = hashes.get(key);
  if (!h) {
    h = await sha256Of(file);
    hashes.set(key, h);
  }
  return h;
}

export interface StartableOptions extends PathsOptions {
  /** Another system than this one (tests). */
  platform?: string;
}

/**
 * The program to start the engine host with. On Windows a running program locks its file, and a program started from
 * `node_modules` would lock that folder (`npm install`, and an app's own installer, fail while the host runs): the program of a
 * package is copied to `<data>\bin\<version>\grayling.exe` first (a temporary file, then renamed; used as it is when its size and
 * SHA-256 are the same; a copy that cannot be replaced because it runs is fine when it is the same), and that copy is started.
 * The folders of older versions there are removed when nothing holds them. Anywhere else, and for a program that is not in a
 * package (`GRAYLING_BIN`, one's own, `installProgram`'s), it is the path given. `findProgram()` still says where the package's own is.
 */
export async function startableProgram(program: string, o: StartableOptions = {}): Promise<string> {
  const platform = o.platform ?? process.platform;
  if (platform !== 'win32' || !inPackage(program)) return program;
  try {
    const version = packageVersion();
    const bin = join(paths(o).data, 'bin');
    const dest = join(bin, version, 'grayling.exe');
    const [size, hash] = [(await stat(program)).size, await sha256Cached(program)];
    const same = async () => (await sizeOf(dest)) === size && (await sha256Of(dest)) === hash;
    if (!(await same().catch(() => false))) {
      await mkdir(join(bin, version), { recursive: true, mode: 0o700 });
      const tmp = join(bin, version, `grayling.exe.${process.pid}-${randomBytes(4).toString('hex')}.tmp`);
      try {
        await copyFile(program, tmp);
        try {
          await rename(tmp, dest);
        } catch (e) {
          // The copy there runs (or another process just made it): fine when it is the same file; else the package's own is used.
          if (!(await same().catch(() => false))) return program;
        }
      } finally {
        await rm(tmp, { force: true });
      }
    }
    await removeOldVersions(bin, version);
    return dest;
  } catch {
    return program;
  }
}

/** Removes the version folders of `<data>/bin` other than `keep` (one that holds a running program stays: it cannot be removed). */
async function removeOldVersions(bin: string, keep: string): Promise<void> {
  for (const name of await readdir(bin).catch(() => [] as string[])) {
    if (name === keep || name.startsWith('.') || !/^\d/.test(name) || name.endsWith('.tmp')) continue;
    await rm(join(bin, name), { recursive: true, force: true }).catch(() => undefined);
  }
}

const versions = new Map<string, string | null>();

/** The version a program says it is (`grayling version`), once per path; null when it does not say. */
export function programVersion(program: string, env: NodeJS.ProcessEnv = process.env): string | null {
  if (versions.has(program)) return versions.get(program) ?? null;
  let v: string | null = null;
  try {
    const out = execFileSync(program, ['version'], { encoding: 'utf8', timeout: 10_000, windowsHide: true, env: hostEnv(env), stdio: ['ignore', 'pipe', 'ignore'] });
    v = /grayling\s+(\S+)/.exec(out)?.[1] ?? null;
  } catch {
    v = null;
  }
  versions.set(program, v);
  return v;
}

// ---- downloading ----------------------------------------------------------------------------------------------------------

/** `program.json`, made at release time (packages/platforms/scripts/platform-packages.mjs): what to download for each target. */
export interface ProgramManifest {
  version: string;
  targets: Partial<Record<Target, { file: string; size: number; sha256: string }>>;
}

/** The `program.json` that ships in this package, or null when there is none (a development copy). */
export function readManifest(): ProgramManifest | null {
  try {
    return JSON.parse(readFileSync(join(packageRoot(), 'program.json'), 'utf8')) as ProgramManifest;
  } catch {
    return null;
  }
}

export interface InstallProgress {
  phase: 'download' | 'check' | 'unpack';
  /** Bytes of the archive downloaded so far, and in all. */
  received: number;
  total: number;
}

export interface InstallOptions extends FindProgramOptions {
  signal?: AbortSignal;
  progress?: (p: InstallProgress) => void;
  /** Where the release files are (default: the GitHub release of this version). For tests and mirrors. */
  baseUrl?: string;
  /** Another target than this system's (tests). */
  target?: Target;
  /** What to download, when the app has it from somewhere else than the package's own `program.json` (tests). */
  manifest?: ProgramManifest | null;
}

const sleep = (ms: number, signal?: AbortSignal) =>
  new Promise<void>((resolve) => {
    const t = setTimeout(resolve, ms);
    signal?.addEventListener('abort', () => (clearTimeout(t), resolve()), { once: true });
  });

const sizeOf = (p: string) => stat(p).then((s) => s.size, () => 0);

function aborted(signal?: AbortSignal): GraylingError | null {
  return signal?.aborted ? new GraylingError('aborted', 'the download was cancelled') : null;
}

/** Downloads `url` into `part`, resuming what is there (a Range request), up to three tries. */
async function download(url: string, part: string, size: number, o: InstallOptions): Promise<void> {
  let lastError: unknown;
  for (let attempt = 1; attempt <= 3; attempt++) {
    let have = await sizeOf(part);
    if (have > size) {
      await rm(part, { force: true });
      have = 0;
    }
    if (have === size) return;
    try {
      const res = await fetch(url, { headers: have ? { range: `bytes=${have}-` } : {}, signal: o.signal, redirect: 'follow' });
      let append = have > 0;
      if (res.status === 206) {
        if (!res.headers.get('content-range')?.startsWith(`bytes ${have}-`)) append = false;
      } else if (res.status === 200) append = false;
      else if (res.status === 416) {
        await rm(part, { force: true });
        throw new GraylingError('download', `${url}: the server cannot resume the download (HTTP 416); starting again`);
      } else throw new GraylingError('download', `${url}: HTTP ${res.status}`);
      if (!res.body) throw new GraylingError('download', `${url}: no body`);
      let received = append ? have : 0;
      const fh = await open(part, append ? 'a' : 'w', 0o600);
      try {
        for await (const chunk of res.body as unknown as AsyncIterable<Uint8Array>) {
          await fh.write(chunk);
          received += chunk.length;
          o.progress?.({ phase: 'download', received, total: size });
        }
      } finally {
        await fh.close();
      }
      if ((await sizeOf(part)) >= size) return;
      lastError = new GraylingError('download', `${url}: the connection ended after ${await sizeOf(part)} of ${size} bytes`);
    } catch (e) {
      const a = aborted(o.signal);
      if (a) throw a;
      lastError = e;
    }
    if (attempt < 3) await sleep(attempt * 500, o.signal);
  }
  throw lastError instanceof GraylingError ? lastError : new GraylingError('download', `could not download ${url}: ${messageOf(lastError)}`, { cause: lastError });
}

async function sha256Of(file: string): Promise<string> {
  const h = createHash('sha256');
  for await (const c of createReadStream(file)) h.update(c as Buffer);
  return h.digest('hex');
}

/** Takes the lock of one install (a file made by the first to ask); one whose process is gone is taken over. */
async function lockInstall(file: string, ready: () => boolean, signal?: AbortSignal): Promise<(() => Promise<void>) | 'ready'> {
  for (;;) {
    try {
      const fh = await open(file, 'wx', 0o600);
      await fh.writeFile(String(process.pid));
      await fh.close();
      return () => rm(file, { force: true });
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== 'EEXIST') throw e;
    }
    if (ready()) return 'ready';
    const pid = Number(await readFile(file, 'utf8').catch(() => ''));
    let alive = true;
    if (pid > 0) {
      try {
        process.kill(pid, 0);
      } catch (e) {
        alive = (e as NodeJS.ErrnoException).code === 'EPERM';
      }
    }
    if (!alive) await rm(file, { force: true });
    else await sleep(300, signal);
    const a = aborted(signal);
    if (a) throw a;
  }
}

/**
 * Downloads the `grayling` program for this version and this system from the GitHub release, checks its size and SHA-256 against
 * `program.json` (which ships in the package), and unpacks it into `<data>/bin/<version>/`: into a folder of its own first, then
 * renamed, so that a program that is there is whole. A download that stopped is resumed. Returns the program's path (at once when
 * it is there already).
 */
export async function installProgram(o: InstallOptions = {}): Promise<string> {
  const version = packageVersion();
  const exe = exeName();
  const bin = join(paths(o).data, 'bin');
  const final = join(bin, version, exe);
  if (runnable(final)) return final;

  const target = o.target ?? currentTarget();
  if (!target) {
    const system = `${process.platform} ${process.arch}${process.platform === 'linux' && isMusl() ? ' (musl)' : ''}`;
    throw new GraylingError(
      'unsupported',
      `No grayling program is published for ${system}; programs exist for ${TARGETS.join(', ')}. Build one with cargo (cargo build --release -p grayling-host) and set GRAYLING_BIN to it.`,
    );
  }
  const manifest = o.manifest === undefined ? readManifest() : o.manifest;
  if (!manifest) {
    throw new GraylingError('no-manifest', `This copy of grayling has no program.json, so it does not know what to download (a development copy?). Install a release from npm, or set GRAYLING_BIN to a grayling program.`);
  }
  if (manifest.version !== version) {
    throw new GraylingError('no-manifest', `program.json is for grayling ${manifest.version}, but this is ${version}. Reinstall the package.`);
  }
  const entry = manifest.targets[target];
  if (!entry) {
    throw new GraylingError('unsupported', `This release of grayling (${version}) has no program for ${target}; it has ${Object.keys(manifest.targets).join(', ') || 'none'}.`);
  }
  const url = `${(o.baseUrl ?? `https://github.com/algoprog/grayling/releases/download/v${version}`).replace(/\/+$/, '')}/${entry.file}`;

  await mkdir(join(bin, '.download'), { recursive: true, mode: 0o700 });
  const part = join(bin, '.download', `${entry.file}.part`);
  const release = await lockInstall(join(bin, '.download', `${version}.lock`), () => runnable(final), o.signal);
  if (release === 'ready') return final;
  try {
    if (runnable(final)) return final;
    await download(url, part, entry.size, o);
    o.progress?.({ phase: 'check', received: entry.size, total: entry.size });
    if ((await sizeOf(part)) !== entry.size || (await sha256Of(part)) !== entry.sha256.toLowerCase()) {
      await rm(part, { force: true });
      throw new GraylingError('checksum', `The download of ${url} is not the file that was published (its size or SHA-256 differ); it was thrown away. Try again.`);
    }
    o.progress?.({ phase: 'unpack', received: entry.size, total: entry.size });
    const bytes = await readFile(part);
    const program = entry.file.endsWith('.zip') ? fromZip(bytes, exe) : fromTarGz(bytes, exe);
    const tmp = join(bin, `${version}.${process.pid}-${randomBytes(4).toString('hex')}.tmp`);
    await mkdir(tmp, { recursive: true, mode: 0o700 });
    try {
      await writeFile(join(tmp, exe), program, { mode: 0o755 });
      try {
        await rename(tmp, join(bin, version));
      } catch (e) {
        // Another process unpacked it first: its copy is whole (it was renamed into place).
        if (!runnable(final)) {
          // A folder of that name without the program (an earlier failure): replace it.
          await rm(join(bin, version), { recursive: true, force: true });
          await rename(tmp, join(bin, version)).catch(() => {
            throw e;
          });
        }
      }
    } finally {
      await rm(tmp, { recursive: true, force: true });
    }
    await rm(part, { force: true });
    if (!runnable(final)) throw new GraylingError('unpack', `the program was unpacked, but ${final} cannot be run`);
    return final;
  } finally {
    await release();
  }
}

