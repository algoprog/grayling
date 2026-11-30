// packages/platforms/scripts/platform-packages.mjs: the six packages, program.json, and the optional dependencies of the main package.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { after, describe, it } from 'node:test';
import { PLATFORM_PACKAGES, TARGETS, type ProgramManifest } from '../src/node/index.js';
import { packageRoot } from '../src/node/version.js';
import { sha256, tarGz, zip } from './archives.js';

const script = join(packageRoot(), '..', 'platforms', 'scripts', 'platform-packages.mjs');
const skip = !existsSync(script) && 'packages/platforms is not here';
const tmp: string[] = [];
after(() => tmp.forEach((d) => rmSync(d, { recursive: true, force: true })));

/** A folder of built programs for the targets given, and a main package folder. */
function release(version: string, targets: readonly string[] = TARGETS) {
  const d = mkdtempSync(join(tmpdir(), 'gpl-'));
  tmp.push(d);
  const programs = join(d, 'built');
  const main = join(d, 'main');
  mkdirSync(main, { recursive: true });
  writeFileSync(join(main, 'package.json'), JSON.stringify({ name: 'grayling', version, files: ['dist'] }, null, 2));
  writeFileSync(join(d, 'LICENSE'), 'the licence');
  for (const t of targets) {
    const win = t.includes('windows');
    const exe = win ? 'grayling.exe' : 'grayling';
    const bytes = Buffer.from(`program for ${t}`);
    mkdirSync(join(programs, t), { recursive: true });
    writeFileSync(join(programs, t, exe), bytes, { mode: 0o644 });
    writeFileSync(join(programs, `grayling-${version}-${t}.${win ? 'zip' : 'tar.gz'}`), win ? zip([{ name: exe, data: bytes }]) : tarGz([{ name: exe, data: bytes }]));
  }
  const run = (...extra: string[]) =>
    spawnSync(process.execPath, [script, '--programs', programs, '--version', version, '--out', join(d, 'out'), '--main', main, '--license', join(d, 'LICENSE'), ...extra], { encoding: 'utf8' });
  return { d, programs, main, run, out: join(d, 'out') };
}

describe('platform-packages.mjs', { skip }, () => {
  it('writes the six packages with os, cpu and libc where it matters, a bin folder, the licence and a two-line README', () => {
    const r = release('1.2.3');
    const res = r.run();
    assert.equal(res.status, 0, res.stderr);
    for (const t of TARGETS) {
      const p = PLATFORM_PACKAGES[t];
      const dir = join(r.out, p.name.replace('@algoprog/', ''));
      const pkg = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
      assert.equal(pkg.name, p.name);
      assert.equal(pkg.version, '1.2.3');
      assert.deepEqual(pkg.os, [p.os]);
      assert.deepEqual(pkg.cpu, [p.cpu]);
      assert.deepEqual(pkg.libc, p.libc ? [p.libc] : undefined);
      assert.equal(pkg.license, 'AGPL-3.0-only');
      assert.deepEqual(pkg.files, ['bin', 'LICENSE', 'README.md']);
      assert.deepEqual(pkg.publishConfig, { access: 'public' }, 'a package in a scope is private unless it says so');
      const exe = p.os === 'win32' ? 'grayling.exe' : 'grayling';
      assert.equal(readFileSync(join(dir, 'bin', exe), 'utf8'), `program for ${t}`);
      if (process.platform !== 'win32') assert.ok(statSync(join(dir, 'bin', exe)).mode & 0o100, 'executable'); // Windows has no executable bit
      assert.equal(readFileSync(join(dir, 'LICENSE'), 'utf8'), 'the licence');
      assert.equal(readFileSync(join(dir, 'README.md'), 'utf8').trim().split('\n').filter(Boolean).length, 2);
    }
  });

  it('writes program.json for the main package (the archive’s file, size and SHA-256), and pins the optional dependencies', () => {
    const r = release('1.2.3');
    assert.equal(r.run().status, 0);
    const m = JSON.parse(readFileSync(join(r.main, 'program.json'), 'utf8')) as ProgramManifest;
    assert.equal(m.version, '1.2.3');
    assert.deepEqual(Object.keys(m.targets).sort(), [...TARGETS].sort());
    for (const t of TARGETS) {
      const file = `grayling-1.2.3-${t}.${t.includes('windows') ? 'zip' : 'tar.gz'}`;
      const bytes = readFileSync(join(r.programs, file));
      assert.deepEqual(m.targets[t], { file, size: bytes.length, sha256: sha256(bytes) });
    }
    const pkg = JSON.parse(readFileSync(join(r.main, 'package.json'), 'utf8'));
    assert.deepEqual(pkg.optionalDependencies, Object.fromEntries(Object.values(PLATFORM_PACKAGES).map((p) => [p.name, '1.2.3']).sort()));
    assert.deepEqual(pkg.files, ['dist'], 'the rest of package.json is as it was');
  });

  it('refuses a main package of another version unless told to set it; refuses a bad version', () => {
    const r = release('1.2.3');
    writeFileSync(join(r.main, 'package.json'), JSON.stringify({ name: 'grayling', version: '0.1.0' }));
    const res = r.run();
    assert.equal(res.status, 1);
    assert.match(res.stderr, /0\.1\.0.*1\.2\.3.*--set-version/);
    assert.equal(r.run('--set-version').status, 0);
    assert.equal(JSON.parse(readFileSync(join(r.main, 'package.json'), 'utf8')).version, '1.2.3');
    const bad = spawnSync(process.execPath, [script, '--programs', r.programs, '--version', 'one', '--main', r.main], { encoding: 'utf8' });
    assert.equal(bad.status, 1);
    assert.match(bad.stderr, /not a version/);
  });

  it('a target that was not built is an error that names it; --partial writes the others and pins only those', () => {
    const r = release('1.2.3', TARGETS.filter((t) => t !== 'aarch64-apple-darwin'));
    const res = r.run();
    assert.equal(res.status, 1);
    assert.match(res.stderr, /aarch64-apple-darwin/);
    assert.equal(existsSync(join(r.main, 'program.json')), false, 'nothing is written half way');
    const ok = r.run('--partial');
    assert.equal(ok.status, 0, ok.stderr);
    assert.match(ok.stderr, /aarch64-apple-darwin/);
    assert.equal(existsSync(join(r.out, 'grayling-darwin-arm64')), false);
    assert.equal(Object.keys(JSON.parse(readFileSync(join(r.main, 'package.json'), 'utf8')).optionalDependencies).length, 5);
    assert.equal(Object.keys(JSON.parse(readFileSync(join(r.main, 'program.json'), 'utf8')).targets).length, 5);
  });

  it('the table in the script is the one the Node client uses', async () => {
    const { PLATFORMS } = (await import(pathToFileURL(script).href)) as { PLATFORMS: Record<string, { name: string; os: string; cpu: string; libc?: string }> };
    for (const t of TARGETS) {
      const { name, os, cpu, libc } = PLATFORMS[t];
      assert.deepEqual({ name, os, cpu, ...(libc ? { libc } : {}) }, PLATFORM_PACKAGES[t]);
    }
    assert.equal(Object.keys(PLATFORMS).length, TARGETS.length);
  });
});
