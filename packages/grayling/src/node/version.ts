import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

/**
 * Compares two versions such as `0.124.0` and `0.2.0-rc1` (the same rule as `version_cmp` in
 * crates/grayling-protocol/src/messages.rs): the numbers in order (a missing one is 0), and with all equal a version with a
 * suffix (`-rc1`) is older than the plain one. Returns -1, 0 or 1.
 */
export function versionCmp(a: string, b: string): -1 | 0 | 1 {
  const split = (v: string): [number[], boolean] => {
    v = v.trim().replace(/^v+/, '');
    const i = v.search(/[-+]/);
    const core = i < 0 ? v : v.slice(0, i);
    const suffix = i >= 0 && v[i] === '-';
    return [core.split('.').map((p) => (/^\d+$/.test(p) ? Number(p) : 0)), suffix];
  };
  const [x, xs] = split(a);
  const [y, ys] = split(b);
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const p = x[i] ?? 0;
    const q = y[i] ?? 0;
    if (p !== q) return p < q ? -1 : 1;
  }
  // All numbers equal: with a suffix is older.
  return xs === ys ? 0 : xs ? -1 : 1;
}

let root: string | undefined;

/** The folder of this package (the one with the package.json named `grayling`), wherever this file is compiled to. */
export function packageRoot(): string {
  if (root) return root;
  let dir = dirname(fileURLToPath(import.meta.url));
  for (let i = 0; i < 6; i++) {
    try {
      const j = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8')) as { name?: string };
      if (j.name === 'grayling') return (root = dir);
    } catch {
      // not here: look further up
    }
    dir = dirname(dir);
  }
  throw new Error('grayling: cannot find its own package.json');
}

/** This package's version: the version of the `grayling` program it goes with. */
export function packageVersion(): string {
  return (JSON.parse(readFileSync(join(packageRoot(), 'package.json'), 'utf8')) as { version: string }).version;
}
