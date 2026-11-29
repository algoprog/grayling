#!/usr/bin/env node
// Sets the version of the workspace and of the desktop app in their Cargo.toml files (what tools/e2e/update-build.sh does between its two builds):
//
//   node tools/e2e/set-version.mjs 0.1.1
//
// The engine host takes its version from the workspace's, so both the app and the program it carries say the new number. Cargo.lock files are
// brought up to date by the next build (it is not run with --locked).
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const version = process.argv[2] ?? '';
if (!/^\d+\.\d+\.\d+$/.test(version)) {
  console.error('usage: set-version.mjs <x.y.z>');
  process.exit(2);
}
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
for (const file of ['Cargo.toml', 'apps/desktop/src-tauri/Cargo.toml']) {
  const path = join(root, file);
  const text = readFileSync(path, 'utf8');
  // The first `version = "…"` line: [workspace.package] in the root file, [package] in the app's.
  const next = text.replace(/^version = "[^"]*"/m, `version = "${version}"`);
  if (next === text && !text.includes(`version = "${version}"`)) throw new Error(`${file}: no version line`);
  writeFileSync(path, next);
  console.log(`${file}: ${version}`);
}
