#!/usr/bin/env node
// Sets the version everywhere it is written, for a release:
//
//   node tools/release/set-version.mjs 0.1.2
//
// Then: `cargo update --workspace --offline` here, in apps/desktop/src-tauri and in bindings/python (their Cargo.lock), and a section of CHANGELOG.md.
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const version = process.argv[2] ?? '';
if (!/^\d+\.\d+\.\d+$/.test(version)) {
  console.error('usage: set-version.mjs <x.y.z>');
  process.exit(2);
}
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');

/** Puts the version in `file` with `change`, which must find the place. */
function set(file, change) {
  const path = join(root, file);
  const text = readFileSync(path, 'utf8');
  const next = change(text);
  if (next === text && !text.includes(version)) throw new Error(`${file}: no version found`);
  writeFileSync(path, next);
  console.log(`${file}: ${version}`);
}

// The first `version = "…"` line: [workspace.package] in the root file, [package] in the others.
for (const f of ['Cargo.toml', 'apps/desktop/src-tauri/Cargo.toml', 'bindings/python/Cargo.toml']) set(f, (t) => t.replace(/^version = "[^"]*"/m, `version = "${version}"`));
set('packages/grayling/package.json', (t) => t.replace(/"version": "[^"]*"/, `"version": "${version}"`));
set('packages/grayling/package-lock.json', (t) => {
  let n = 0;
  return t.replace(/"version": "[^"]*"/g, (m) => (n++ < 2 ? `"version": "${version}"` : m));
});
// What the Linux packages tell IBus (a test holds it against what the program prints).
set('apps/ibus/data/grayling.xml', (t) => t.replace(/<version>[^<]*<\/version>/g, `<version>${version}</version>`));
