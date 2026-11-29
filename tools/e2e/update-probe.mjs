#!/usr/bin/env node
// What the engine host says about itself and its clients, for tools/e2e/update.sh and update.ps1 (they have no JSON tool of their own that all three systems share):
//
//   node tools/e2e/update-probe.mjs <home> <field>
//
// field: `pid` (the host's process), `engine` (its version), `desktop` (the versions the clients named `desktop` say, sorted, joined by commas: "-" when
// there is none), `clients` (the names of all clients, sorted, joined by commas). Exit 1, and nothing printed, when no host answers.
// The probe is a client of its own for a moment (`probe`), and never starts a host.
import { dirname, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const [home, field] = process.argv.slice(2);
const here = dirname(fileURLToPath(import.meta.url));
const { connect } = await import(pathToFileURL(resolve(here, '../../packages/grayling/dist/node/index.js')).href);
let g;
try {
  g = await connect({ client: 'probe', home, program: null, start: false, timeouts: { wait: 2000, request: 5000 } });
  const info = await g.info();
  const names = (n) => [...new Set(info.clients.filter((c) => c.client === n).map((c) => c.version))].sort();
  const out = {
    pid: String(info.pid),
    engine: info.engine,
    desktop: names('desktop').join(',') || '-',
    clients: [...new Set(info.clients.map((c) => c.client))].filter((c) => c !== 'probe').sort().join(','),
  }[field];
  console.log(out ?? '');
  await g.close();
  process.exit(0);
} catch {
  try {
    await g?.close();
  } catch {
    /* nothing */
  }
  process.exit(1);
}
