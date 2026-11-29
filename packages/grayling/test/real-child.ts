// A Node process for test/node-real.test.ts: waits for "go" on its input, connects to the real host (starting it if need be),
// says which host it got, and ends when told "done".
import { createInterface } from 'node:readline';
import { connect } from '../src/node/index.js';

const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
await lines.next();
try {
  const g = await connect({ program: process.env.GRAYLING_TEST_PROGRAM, client: 'child', instance: process.argv[2] ?? '', timeouts: { start: 20_000 } });
  console.log(JSON.stringify({ pid: g.host?.pid, engine: g.host?.engine }));
  await lines.next();
  await g.close();
} catch (e) {
  console.log(JSON.stringify({ error: String(e) }));
}
process.exit(0);
