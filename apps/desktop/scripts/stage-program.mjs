#!/usr/bin/env node
// Puts the programs the app carries where Tauri's bundler looks for them (apps/desktop/src-tauri/binaries, which git ignores):
//
//   macOS and Windows   binaries/grayling-<target>[.exe]            the engine host (`externalBin`: it ends up next to the app's own program)
//   Linux               binaries/linux/grayling, binaries/linux/grayling-ibus     (the packages put them in /usr/lib/grayling)
//
//   node apps/desktop/scripts/stage-program.mjs --target <rust target triple> [--from <dir>] [--profile release|debug] [--no-build]
//
// With `--from <dir>` the programs are taken from a folder that has `<target>/grayling[.exe]` (and, for Linux, `<target>/grayling-ibus`),
// which is what the release workflow's `programs` job uploads. Without it they are built here (cargo build -p grayling-host, and
// -p grayling-ibus on Linux) with the target folder `CARGO_TARGET_DIR` says, else `target/`.
import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..', '..', '..');
const binaries = join(here, '..', 'src-tauri', 'binaries');

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const target = opt('--target', '');
if (!target) {
  console.error('usage: stage-program.mjs --target <rust target triple> [--from <dir>] [--profile release|debug] [--no-build]');
  process.exit(2);
}
const profile = opt('--profile', 'release');
const from = opt('--from', '');
const windows = target.includes('windows');
const linux = target.includes('linux');
const exe = windows ? '.exe' : '';

function built(name) {
  if (from) return join(from, target, name + exe);
  const dir = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, 'target');
  return join(dir, target, profile === 'release' ? 'release' : 'debug', name + exe);
}

if (!from && !args.includes('--no-build')) {
  const packages = linux ? ['grayling-host', 'grayling-ibus'] : ['grayling-host'];
  const cargoArgs = ['build', ...(profile === 'release' ? ['--release'] : []), '--target', target, ...packages.flatMap((p) => ['-p', p])];
  console.log(`cargo ${cargoArgs.join(' ')}`);
  execFileSync('cargo', cargoArgs, { cwd: root, stdio: 'inherit' });
}

function put(source, dest) {
  if (!existsSync(source)) throw new Error(`${source} does not exist`);
  mkdirSync(dirname(dest), { recursive: true });
  copyFileSync(source, dest);
  if (!windows) chmodSync(dest, 0o755);
  console.log(`${source} -> ${dest}`);
}

if (linux) {
  put(built('grayling'), join(binaries, 'linux', 'grayling'));
  put(built('grayling-ibus'), join(binaries, 'linux', 'grayling-ibus'));
} else {
  put(built('grayling'), join(binaries, `grayling-${target}${exe}`));
}
