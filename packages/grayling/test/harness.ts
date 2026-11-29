// A small harness for the ported checks: `ok` and `eq` record what failed (and go on, as Hydor's script harness did), and
// `check` runs one group of them as a node:test test that fails with every failure listed.
import assert from 'node:assert/strict';
import { test } from 'node:test';

let failures: string[] = [];
export let passed = 0;

export const ok = (cond: unknown, what: string): void => {
  if (cond) passed++;
  else failures.push(`FAIL ${what}`);
};
export const eq = (a: unknown, b: unknown, what: string): void => ok(JSON.stringify(a) === JSON.stringify(b), `${what}: got ${JSON.stringify(a)}, wanted ${JSON.stringify(b)}`);
export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** One group of checks as a test: it fails when any check in it failed, saying which. */
export function check(name: string, fn: () => void | Promise<void>): void {
  test(name, async () => {
    failures = [];
    await fn();
    const bad = failures;
    failures = [];
    assert.equal(bad.length, 0, `${bad.length} checks failed:\n${bad.join('\n')}`);
  });
}

/** Call last in a file: prints how many checks it ran (node:test counts tests, not checks). */
export function report(file: string): void {
  test(`${file}: how many checks ran`, () => {
    console.log(`# ${file}: ${passed} checks passed`);
  });
}
