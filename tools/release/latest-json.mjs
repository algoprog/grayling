#!/usr/bin/env node
// Makes `latest.json`, the file the app's updater reads (https://github.com/algoprog/grayling/releases/latest/download/latest.json).
//
//   node tools/release/latest-json.mjs --version 0.1.0 --dir <folder of release files> --out latest.json [--notes <file>] [--repo algoprog/grayling] [--base-url <address>]
//
// For each system it looks in the folder for the file the updater installs, and for its `.sig` (made by `tauri signer sign` on the final,
// signed file: the signature is over the bytes, so it is made last), and writes the entry with the file's address on the release:
//
//   darwin-aarch64, darwin-x86_64     Grayling-macos-<arm64|x64>.app.tar.gz
//   windows-x86_64, windows-aarch64   Grayling-windows-<x64|arm64>-setup.exe
//   linux-x86_64, linux-aarch64       Grayling-linux-<x64|arm64>.AppImage
//
// A system with no file or no signature is left out (an unsigned build has none: then there is no latest.json, and the app does not
// update itself). Exit 1 when no system has both.
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const args = process.argv.slice(2);
const opt = (name, fallback = '') => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const version = opt('--version');
const dir = opt('--dir', '.');
const out = opt('--out', 'latest.json');
const repo = opt('--repo', 'algoprog/grayling');
// Where the files are (default: the release of this version on GitHub; tools/e2e/update.* serve them from this computer).
const base = (opt('--base-url') || `https://github.com/${repo}/releases/download/v${version}`).replace(/\/+$/, '');
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) {
  console.error('--version: not a version such as 1.2.3');
  process.exit(2);
}

const files = {
  'darwin-aarch64': `Grayling-macos-arm64.app.tar.gz`,
  'darwin-x86_64': `Grayling-macos-x64.app.tar.gz`,
  'windows-x86_64': `Grayling-windows-x64-setup.exe`,
  'windows-aarch64': `Grayling-windows-arm64-setup.exe`,
  'linux-x86_64': `Grayling-linux-x64.AppImage`,
  'linux-aarch64': `Grayling-linux-arm64.AppImage`,
};

const platforms = {};
for (const [platform, name] of Object.entries(files)) {
  const sig = join(dir, `${name}.sig`);
  if (!existsSync(join(dir, name)) || !existsSync(sig)) {
    console.error(`left out: ${platform} (${name} or its .sig is missing)`);
    continue;
  }
  platforms[platform] = {
    signature: readFileSync(sig, 'utf8').trim(),
    url: `${base}/${name}`,
  };
}
if (Object.keys(platforms).length === 0) {
  console.error('no signed file: no latest.json');
  process.exit(1);
}
const notesFile = opt('--notes');
const notes = notesFile && existsSync(notesFile) ? readFileSync(notesFile, 'utf8').trim() : `Grayling ${version}`;
writeFileSync(out, JSON.stringify({ version, notes, pub_date: new Date().toISOString(), platforms }, null, 2) + '\n');
console.log(`${out}: ${Object.keys(platforms).join(', ')}`);
