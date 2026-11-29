// Connects the Node client (packages/grayling, built) to the engine host that runs, without starting one, and prints who answered:
// {"pid", "engine", "data"}. Used by tools/e2e/app-windows.ps1 to prove that the Node client and the packed app find the same engine.
// With `--start <program>` it starts one from that program when none runs (the other way round).
import { connect } from '../../packages/grayling/dist/node/index.js';

const i = process.argv.indexOf('--start');
const program = i > 0 ? process.argv[i + 1] : undefined;
try {
  const g = await connect(program ? { client: 'e2e-node', program } : { client: 'e2e-node', start: false });
  const info = await g.info();
  console.log(JSON.stringify({ pid: g.host?.pid, engine: g.host?.engine, data: info.data }));
  await g.close();
  process.exit(0);
} catch (e) {
  console.log(JSON.stringify({ error: String(e?.message ?? e), code: e?.code }));
  process.exit(1);
}
