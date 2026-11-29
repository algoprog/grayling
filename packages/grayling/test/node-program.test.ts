// grayling/node: finding the program, and downloading it (size, SHA-256, resuming, unpacking, atomically).
import assert from 'node:assert/strict';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, afterEach, describe, it } from 'node:test';
import { randomBytes } from 'node:crypto';
import { gunzipSync, gzipSync } from 'node:zlib';
import { currentTarget, findProgram, GraylingError, installProgram, PLATFORM_PACKAGES, startableProgram, TARGETS, type InstallProgress, type ProgramManifest } from '../src/node/index.js';
import { fromTarGz, fromZip } from '../src/node/archive.js';
import { packageVersion } from '../src/node/version.js';
import { sha256, tarGz, zip } from './archives.js';

const tmp: string[] = [];
const dir = () => {
  const d = mkdtempSync(join(tmpdir(), 'gp-'));
  tmp.push(d);
  return d;
};
after(() => tmp.forEach((d) => rmSync(d, { recursive: true, force: true })));

const win = process.platform === 'win32';
const exe = win ? 'grayling.exe' : 'grayling';

describe('which system', () => {
  it('the six targets, and none for what has no program (musl, 32-bit, other systems)', () => {
    assert.equal(currentTarget('linux', 'x64', false), 'x86_64-unknown-linux-gnu');
    assert.equal(currentTarget('linux', 'arm64', false), 'aarch64-unknown-linux-gnu');
    assert.equal(currentTarget('darwin', 'arm64'), 'aarch64-apple-darwin');
    assert.equal(currentTarget('darwin', 'x64'), 'x86_64-apple-darwin');
    assert.equal(currentTarget('win32', 'x64'), 'x86_64-pc-windows-msvc');
    assert.equal(currentTarget('win32', 'arm64'), 'aarch64-pc-windows-msvc');
    assert.equal(currentTarget('linux', 'x64', true), null);
    assert.equal(currentTarget('linux', 'arm', false), null);
    assert.equal(currentTarget('freebsd', 'x64'), null);
    assert.equal(TARGETS.length, 6);
    assert.deepEqual(Object.values(PLATFORM_PACKAGES).map((p) => p.name).sort(), ['grayling-darwin-arm64', 'grayling-darwin-x64', 'grayling-linux-arm64', 'grayling-linux-x64', 'grayling-win32-arm64', 'grayling-win32-x64']);
    // glibc only on Linux, so that npm leaves them off an Alpine.
    for (const p of Object.values(PLATFORM_PACKAGES)) assert.equal(p.libc, p.os === 'linux' ? 'glibc' : undefined);
  });
});

describe('findProgram', () => {
  const put = (file: string, mode = 0o755) => {
    mkdirSync(join(file, '..'), { recursive: true });
    writeFileSync(file, '#!/bin/sh\n', { mode });
    return file;
  };
  const target = currentTarget();

  it('the option, then GRAYLING_BIN, then the platform package, then the data folder; a file that is not there is skipped', { skip: win || !target }, () => {
    const home = dir();
    const app = dir();
    const env = { GRAYLING_HOME: home } as NodeJS.ProcessEnv;
    assert.equal(findProgram({ env, appDir: app }), null);

    const inData = put(join(home, 'bin', packageVersion(), exe));
    assert.equal(findProgram({ env, appDir: app }), inData);

    const pkg = PLATFORM_PACKAGES[target!].name;
    mkdirSync(join(app, 'node_modules', pkg), { recursive: true });
    writeFileSync(join(app, 'node_modules', pkg, 'package.json'), JSON.stringify({ name: pkg, version: packageVersion() }));
    const inPkg = put(join(app, 'node_modules', pkg, 'bin', exe));
    assert.equal(findProgram({ env, appDir: app }), inPkg);

    const viaEnv = put(join(dir(), 'mine'));
    assert.equal(findProgram({ env: { ...env, GRAYLING_BIN: viaEnv }, appDir: app }), viaEnv);
    assert.equal(findProgram({ env: { ...env, GRAYLING_BIN: join(home, 'nowhere') }, appDir: app }), inPkg);

    const viaOption = put(join(dir(), 'opt'));
    assert.equal(findProgram({ env: { ...env, GRAYLING_BIN: viaEnv }, appDir: app, program: viaOption }), viaOption);
    assert.equal(findProgram({ env, appDir: app, program: join(home, 'nowhere') }), inPkg);
  });

  it('a program that npm left without the executable bit is made executable', { skip: win || !target }, () => {
    const app = dir();
    const pkg = PLATFORM_PACKAGES[target!].name;
    mkdirSync(join(app, 'node_modules', pkg, 'bin'), { recursive: true });
    writeFileSync(join(app, 'node_modules', pkg, 'package.json'), '{"name":"x","version":"1"}');
    const f = join(app, 'node_modules', pkg, 'bin', exe);
    writeFileSync(f, '#!/bin/sh\n', { mode: 0o644 });
    assert.equal(findProgram({ env: { GRAYLING_HOME: dir() }, appDir: app }), f);
    assert.ok(statSync(f).mode & 0o100);
    chmodSync(f, 0o644);
  });
});

describe('reading an archive', () => {
  const payload = Buffer.from('#!/bin/sh\necho program\n' + 'x'.repeat(5000));
  const other = Buffer.from('not the program');

  it('a .tar.gz: the file anywhere in it, with a path before it, a long path (pax), and directories', () => {
    assert.deepEqual(fromTarGz(tarGz([{ name: 'grayling', data: payload }]), 'grayling'), payload);
    assert.deepEqual(fromTarGz(tarGz([{ name: 'README', data: other }, { name: 'grayling-0.1.0-x/grayling', data: payload }]), 'grayling'), payload);
    assert.deepEqual(fromTarGz(tarGz([{ name: `${'deep/'.repeat(40)}grayling`, data: payload }], { pax: true }), 'grayling'), payload);
    assert.throws(() => fromTarGz(tarGz([{ name: 'README', data: other }]), 'grayling'), (e: GraylingError) => e.code === 'unpack' && /does not hold grayling/.test(e.message));
    assert.throws(() => fromTarGz(Buffer.from('not gzip'), 'grayling'), (e: GraylingError) => e.code === 'unpack');
    // A damaged header is noticed.
    const bad = tarGz([{ name: 'grayling', data: payload }]);
    const raw = gunzipSync(bad);
    raw[10] ^= 0xff;
    assert.throws(() => fromTarGz(gzipSync(raw), 'grayling'), (e: GraylingError) => e.code === 'unpack' && /damaged/.test(e.message));
  });

  it('a .zip: deflated or stored, in a folder, and missing', () => {
    assert.deepEqual(fromZip(zip([{ name: 'grayling.exe', data: payload }]), 'grayling.exe'), payload);
    assert.deepEqual(fromZip(zip([{ name: 'a/b/grayling.exe', data: payload }, { name: 'x', data: other }], { stored: true }), 'grayling.exe'), payload);
    assert.throws(() => fromZip(zip([{ name: 'x', data: other }]), 'grayling.exe'), (e: GraylingError) => e.code === 'unpack');
    assert.throws(() => fromZip(Buffer.from('nope'), 'grayling.exe'), (e: GraylingError) => e.code === 'unpack');
  });
});

describe('installProgram', () => {
  // Random bytes, so that the archive is as large as the file (a gzip of repeats would be a few hundred bytes).
  const payload = Buffer.concat([Buffer.from('#!/bin/sh\necho installed\n'), randomBytes(300_000)]);
  const version = packageVersion();
  const T = 'x86_64-unknown-linux-gnu';
  const servers: Server[] = [];
  afterEach(async () => {
    for (const s of servers.splice(0)) {
      s.closeAllConnections();
      await new Promise((r) => s.close(r));
    }
  });

  interface Served {
    url: string;
    requests: { range?: string; at: number }[];
    manifest: ProgramManifest;
  }

  /** A release folder in a server: `archive` at /<file>; `behave` may cut or change the answer. */
  async function serve(archive: Buffer, file: string, behave?: (req: IncomingMessage, res: ServerResponse, n: number, send: () => void) => void): Promise<Served> {
    const requests: Served['requests'] = [];
    const s = createServer((req, res) => {
      const range = req.headers.range;
      requests.push({ range, at: Date.now() });
      const send = () => {
        const m = range && /^bytes=(\d+)-$/.exec(range);
        if (m) {
          const from = Number(m[1]);
          res.writeHead(206, { 'content-range': `bytes ${from}-${archive.length - 1}/${archive.length}`, 'content-length': archive.length - from });
          res.end(archive.subarray(from));
        } else {
          res.writeHead(200, { 'content-length': archive.length });
          res.end(archive);
        }
      };
      if (req.url !== `/${file}`) {
        res.writeHead(404);
        return void res.end();
      }
      if (behave) behave(req, res, requests.length, send);
      else send();
    });
    servers.push(s);
    await new Promise<void>((r) => s.listen(0, '127.0.0.1', r));
    return { url: `http://127.0.0.1:${(s.address() as AddressInfo).port}`, requests, manifest: { version, targets: { [T]: { file, size: archive.length, sha256: sha256(archive) } } } };
  }

  const opts = (home: string, s: Served, extra: object = {}) => ({ env: { GRAYLING_HOME: home } as NodeJS.ProcessEnv, baseUrl: s.url, manifest: s.manifest, target: T as typeof T, ...extra });
  const archive = () => tarGz([{ name: `grayling-${version}-${T}/grayling`, data: payload }, { name: `grayling-${version}-${T}/README`, data: Buffer.from('r') }]);

  it('downloads, checks, unpacks into <data>/bin/<version>, executable, with nothing left over; the second time it does nothing', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const s = await serve(archive(), file);
    const home = dir();
    const seen: InstallProgress[] = [];
    const path = await installProgram({ ...opts(home, s), progress: (p) => seen.push(p) });
    assert.equal(path, join(home, 'bin', version, 'grayling'));
    assert.deepEqual(readFileSync(path), payload);
    assert.ok(statSync(path).mode & 0o100, 'executable');
    assert.deepEqual(readdirSync(join(home, 'bin', version)), ['grayling']);
    assert.deepEqual(readdirSync(join(home, 'bin')).filter((n) => n !== '.download' && n !== version), [], 'no folder left over');
    assert.deepEqual(readdirSync(join(home, 'bin', '.download')), [], 'no partial file or lock left');
    assert.deepEqual([...new Set(seen.map((p) => p.phase))], ['download', 'check', 'unpack']);
    const last = seen.filter((p) => p.phase === 'download').pop()!;
    assert.deepEqual([last.received, last.total], [archive().length, archive().length]);
    assert.equal(s.requests.length, 1);
    // The program is found there afterwards.
    assert.equal(findProgram({ env: { GRAYLING_HOME: home } as NodeJS.ProcessEnv, appDir: dir() }), path);
    // And installing again downloads nothing.
    assert.equal(await installProgram(opts(home, s)), path);
    assert.equal(s.requests.length, 1);
  });

  it('a download that was cut is resumed with a Range request, and the result is checked whole', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const a = archive();
    const cutAt = Math.floor(a.length / 3);
    const s = await serve(a, file, (req, res, n, send) => {
      if (n === 1) {
        res.writeHead(200, { 'content-length': a.length });
        res.write(a.subarray(0, cutAt));
        setTimeout(() => res.destroy(), 20);
      } else send();
    });
    const home = dir();
    const path = await installProgram(opts(home, s));
    assert.deepEqual(readFileSync(path), payload);
    assert.equal(s.requests.length, 2);
    assert.equal(s.requests[0].range, undefined);
    assert.equal(s.requests[1].range, `bytes=${cutAt}-`);
  });

  it('a partial file from an earlier run is resumed too; a server that ignores Range sends it all again', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const a = archive();
    const s = await serve(a, file, (req, res, n, send) => {
      // Ignores the Range header: 200 with everything.
      res.writeHead(200, { 'content-length': a.length });
      res.end(a);
    });
    const home = dir();
    mkdirSync(join(home, 'bin', '.download'), { recursive: true });
    writeFileSync(join(home, 'bin', '.download', `${file}.part`), a.subarray(0, 1000));
    const path = await installProgram(opts(home, s));
    assert.equal(s.requests[0].range, 'bytes=1000-');
    assert.deepEqual(readFileSync(path), payload);
  });

  it('a file that is not the one published is thrown away', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const a = archive();
    const evil = Buffer.from(a);
    evil[evil.length - 20] ^= 1;
    const s = await serve(evil, file);
    s.manifest.targets[T]!.sha256 = sha256(a);
    s.manifest.targets[T]!.size = evil.length;
    const home = dir();
    await assert.rejects(installProgram(opts(home, s)), (e: GraylingError) => e.code === 'checksum' && /SHA-256/.test(e.message));
    assert.equal(existsSync(join(home, 'bin', version)), false);
    assert.deepEqual(readdirSync(join(home, 'bin', '.download')), []);
    // A server that sends too much, or too little, is the same.
    s.manifest.targets[T]!.size = evil.length - 5;
    await assert.rejects(installProgram(opts(home, s)), (e: GraylingError) => e.code === 'checksum');
  });

  it('a .zip is unpacked too', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.zip`;
    const s = await serve(zip([{ name: 'grayling', data: payload }]), file);
    const path = await installProgram(opts(dir(), s));
    assert.deepEqual(readFileSync(path), payload);
  });

  it('an archive without the program is an error, and so is a missing file or a server error', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const s = await serve(tarGz([{ name: 'README', data: Buffer.from('x') }]), file);
    await assert.rejects(installProgram(opts(dir(), s)), (e: GraylingError) => e.code === 'unpack');
    const m = { ...s.manifest, targets: { [T]: { ...s.manifest.targets[T]!, file: 'missing.tar.gz' } } };
    await assert.rejects(installProgram(opts(dir(), s, { manifest: m })), (e: GraylingError) => e.code === 'download' && /404/.test(e.message));
  });

  it('says so when there is no program.json, or none for this system, or it is for another version', { skip: win }, async () => {
    const s = await serve(archive(), 'x.tar.gz');
    await assert.rejects(installProgram(opts(dir(), s, { manifest: null })), (e: GraylingError) => e.code === 'no-manifest' && /program\.json/.test(e.message));
    await assert.rejects(installProgram(opts(dir(), s, { manifest: { version, targets: { 'aarch64-apple-darwin': { file: 'a', size: 1, sha256: 'x' } } } })), (e: GraylingError) => e.code === 'unsupported' && /no program for x86_64-unknown-linux-gnu/.test(e.message) && /aarch64-apple-darwin/.test(e.message));
    await assert.rejects(installProgram(opts(dir(), s, { manifest: { version: '99.0.0', targets: {} } })), (e: GraylingError) => e.code === 'no-manifest' && /99\.0\.0/.test(e.message));
  });

  it('the download can be cancelled; what was downloaded stays for the next time', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const a = archive();
    const s = await serve(a, file, (req, res) => {
      res.writeHead(200, { 'content-length': a.length });
      res.write(a.subarray(0, 5000));
      // and nothing more
    });
    const home = dir();
    const ac = new AbortController();
    const p = installProgram({ ...opts(home, s), signal: ac.signal, progress: (x) => x.received >= 5000 && ac.abort() });
    await assert.rejects(p, (e: GraylingError) => e.code === 'aborted');
    assert.equal(existsSync(join(home, 'bin', version, 'grayling')), false);
    assert.equal(statSync(join(home, 'bin', '.download', `${file}.part`)).size, 5000);
    assert.equal(existsSync(join(home, 'bin', '.download', `${version}.lock`)), false, 'the lock is let go');
  });

  it('two at once download once', { skip: win }, async () => {
    const file = `grayling-${version}-${T}.tar.gz`;
    const a = archive();
    const s = await serve(a, file, (req, res, n, send) => setTimeout(send, 200));
    const home = dir();
    const [x, y] = await Promise.all([installProgram(opts(home, s)), installProgram(opts(home, s))]);
    assert.equal(x, y);
    assert.equal(s.requests.length, 1);
    assert.deepEqual(readFileSync(x), payload);
  });
});

describe('the program that is started (Windows: a copy outside node_modules)', () => {
  const setup = () => {
    const d = dir();
    const pkg = join(d, 'app', 'node_modules', 'grayling-win32-x64', 'bin');
    mkdirSync(pkg, { recursive: true });
    const program = join(pkg, 'grayling.exe');
    writeFileSync(program, 'program bytes');
    const home = join(d, 'home');
    return { d, program, home, bin: join(home, 'bin', packageVersion(), 'grayling.exe') };
  };
  const env = (home: string) => ({ GRAYLING_HOME: home }) as NodeJS.ProcessEnv;

  it('copies the package\'s program to <data>/bin/<version>/grayling.exe and starts that', async () => {
    const { program, home, bin } = setup();
    const got = await startableProgram(program, { env: env(home), platform: 'win32' });
    assert.equal(got, bin);
    assert.equal(readFileSync(bin, 'utf8'), 'program bytes');
    // No temporary file is left.
    assert.deepEqual(readdirSync(join(home, 'bin', packageVersion())), ['grayling.exe']);
  });

  it('uses the copy as it is when it is the same, and replaces one that differs', async () => {
    const { program, home, bin } = setup();
    await startableProgram(program, { env: env(home), platform: 'win32' });
    const before = statSync(bin).mtimeMs;
    await new Promise((r) => setTimeout(r, 20));
    assert.equal(await startableProgram(program, { env: env(home), platform: 'win32' }), bin);
    assert.equal(statSync(bin).mtimeMs, before, 'not copied again');
    writeFileSync(program, 'newer program bytes');
    assert.equal(await startableProgram(program, { env: env(home), platform: 'win32' }), bin);
    assert.equal(readFileSync(bin, 'utf8'), 'newer program bytes');
  });

  it('removes the folders of older versions, and leaves what is not a version', async () => {
    const { program, home } = setup();
    mkdirSync(join(home, 'bin', '0.0.1'), { recursive: true });
    writeFileSync(join(home, 'bin', '0.0.1', 'grayling.exe'), 'old');
    mkdirSync(join(home, 'bin', '.download'), { recursive: true });
    await startableProgram(program, { env: env(home), platform: 'win32' });
    assert.equal(existsSync(join(home, 'bin', '0.0.1')), false);
    assert.equal(existsSync(join(home, 'bin', '.download')), true);
    assert.equal(existsSync(join(home, 'bin', packageVersion(), 'grayling.exe')), true);
  });

  it('is the path given anywhere but on Windows, and for a program that is not in a package', async () => {
    const { program, home, d } = setup();
    assert.equal(await startableProgram(program, { env: env(home), platform: 'linux' }), program);
    const own = join(d, 'own', 'grayling.exe');
    mkdirSync(join(d, 'own'), { recursive: true });
    writeFileSync(own, 'x');
    assert.equal(await startableProgram(own, { env: env(home), platform: 'win32' }), own);
    assert.equal(existsSync(join(home, 'bin')), false, 'nothing was copied');
  });

  it('keeps the package\'s own program when the copy cannot be replaced and differs', async () => {
    const { program, home, bin } = setup();
    // A directory where the file should be: the rename fails, as it does for a copy that runs.
    mkdirSync(bin, { recursive: true });
    assert.equal(await startableProgram(program, { env: env(home), platform: 'win32' }), program);
  });
});
