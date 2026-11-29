#!/usr/bin/env node
// Fills the templates of packaging/ with a release's version and checksums, and writes the results.
//
//   node tools/release/fill-templates.mjs --version 0.1.0 --dir <folder of release files> --out <folder>
//
//   packaging/homebrew/grayling.rb.in              -> <out>/homebrew/grayling.rb
//   packaging/winget/*.yaml.in (three files)       -> <out>/winget/manifests/a/algoprog/Grayling/<version>/algoprog.Grayling*.yaml
//
// The checksums are read from the files themselves (the .dmg of each macOS architecture, the setup program of each Windows one).
// Placeholders: @VERSION@, @DATE@, @SHA256_MACOS_ARM64@, @SHA256_MACOS_X64@, @SHA256_WINDOWS_X64@, @SHA256_WINDOWS_ARM64@. A placeholder that is
// left over is an error.
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
const args = process.argv.slice(2);
const opt = (name, fallback = '') => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const version = opt('--version');
const dir = opt('--dir', '.');
const out = opt('--out', 'filled');
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error('--version: not a version such as 1.2.3');
  process.exit(2);
}
const sha = (name) => createHash('sha256').update(readFileSync(join(dir, name))).digest('hex');
const values = {
  VERSION: version,
  DATE: new Date().toISOString().slice(0, 10),
  SHA256_MACOS_ARM64: sha(`Grayling-${version}-macos-arm64.dmg`),
  SHA256_MACOS_X64: sha(`Grayling-${version}-macos-x64.dmg`),
  SHA256_WINDOWS_X64: sha(`Grayling-${version}-windows-x64-setup.exe`),
  SHA256_WINDOWS_ARM64: sha(`Grayling-${version}-windows-arm64-setup.exe`),
};
const fill = (text, file) => {
  const done = text.replace(/@([A-Z0-9_]+)@/g, (m, k) => {
    if (!(k in values)) throw new Error(`${file}: placeholder ${m} is not known`);
    return values[k];
  });
  return done;
};
const write = (path, text) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
  console.log(path);
};

const brew = join(root, 'packaging/homebrew');
write(join(out, 'homebrew/grayling.rb'), fill(readFileSync(join(brew, 'grayling.rb.in'), 'utf8'), 'grayling.rb.in'));
const winget = join(root, 'packaging/winget');
for (const f of readdirSync(winget).filter((n) => n.endsWith('.yaml.in'))) {
  const name = f.replace(/\.in$/, '');
  write(join(out, 'winget/manifests/a/algoprog/Grayling', version, name), fill(readFileSync(join(winget, f), 'utf8'), f));
}
