// A stand-in for the `grayling` program, run by test/node-spawn.test.ts through a shell wrapper: `serve` makes a fake host (with a
// lock, so that a second one ends with 0 as the real one does), `version` says its version. What it does comes from the
// environment it was given (GRAYLING_* names reach it): GRAYLING_HOME, GRAYLING_TEST_VERSION, GRAYLING_FAKE.
import { appendFileSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { FakeHost } from './fake-host.js';

const home = process.env.GRAYLING_HOME ?? '';
const version = process.env.GRAYLING_TEST_VERSION || '0.1.0';
const mode = process.env.GRAYLING_FAKE ?? '';

if (process.argv[2] === 'version') {
  console.log(`grayling ${version} (protocol 1)`);
  process.exit(0);
}
if (process.argv[2] !== 'serve') process.exit(2);

if (mode === 'exit1') process.exit(1);
if (mode === 'exit0') process.exit(0);

const lock = join(home, 'engine.lock.d');
mkdirSync(home, { recursive: true });
try {
  mkdirSync(lock);
} catch {
  process.exit(0); // another holds the lock
}

writeFileSync(join(home, `started-${process.pid}.json`), JSON.stringify({ argv: process.argv.slice(2), env: Object.keys(process.env), pid: process.pid }));
const start = async () => {
  const host = await FakeHost.start(home, { engine: version, replaceable: true });
  host.onFrame = (f) => appendFileSync(join(home, `frames-${process.pid}.jsonl`), JSON.stringify(f) + '\n');
  host.onEnd = () => {
    rmSync(lock, { recursive: true, force: true });
    process.exit(0);
  };
};
if (mode === 'late') setTimeout(() => void start(), 700);
else void start();
