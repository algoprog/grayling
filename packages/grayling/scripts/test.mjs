// Compile the sources and the tests (tsc → .test-build), then run every *.test.js with node's own test runner.
// (Listed one by one: node 20 and node 22 take directories and globs differently.)
import { spawnSync } from 'node:child_process';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';

const run = (cmd, args) => {
  const r = spawnSync(cmd, args, { stdio: 'inherit', shell: process.platform === 'win32' });
  if (r.status !== 0) process.exit(r.status ?? 1);
};
run('npx', ['tsc', '-p', 'tsconfig.test.json']);
const dir = '.test-build/test';
const files = readdirSync(dir).filter((f) => f.endsWith('.test.js')).map((f) => join(dir, f));
run(process.execPath, ['--test', ...process.argv.slice(2), ...files]);
