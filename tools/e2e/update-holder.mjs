#!/usr/bin/env node
// A second client of the engine host (`client: 'other'`), which holds it open while the app is updated and says in a file whether it is connected:
//
//   node tools/e2e/update-holder.mjs <home> <log file>
//
// One line each time the connection changes: `<time> connected <host pid> <engine version>` or `<time> disconnected`. It never starts a host: when the
// engine is replaced it connects to the new one by itself, which is what the test looks for. Ends on SIGTERM / SIGINT (and when its file `<log>.stop` appears).
import { appendFileSync, existsSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const [home, log] = process.argv.slice(2);
if (!home || !log) {
  console.error('usage: update-holder.mjs <home> <log file>');
  process.exit(2);
}
const here = dirname(fileURLToPath(import.meta.url));
const { connect } = await import(pathToFileURL(resolve(here, '../../packages/grayling/dist/node/index.js')).href);
const say = (text) => appendFileSync(log, `${new Date().toISOString()} ${text}\n`);

const g = await connect({ client: 'other', home, program: null, start: false });
let last = null;
const look = async () => {
  let now = g.connected;
  let detail = '';
  if (now) {
    try {
      const info = await g.info();
      detail = ` ${info.pid} ${info.engine}`;
    } catch {
      now = false;
    }
  }
  const key = now ? `connected${detail}` : 'disconnected';
  if (key !== last) {
    last = key;
    say(key);
  }
};
say('started');
const timer = setInterval(() => {
  look().catch(() => {});
  if (existsSync(`${log}.stop`)) end();
}, 300);
const end = async () => {
  clearInterval(timer);
  say('ending');
  await g.close().catch(() => {});
  process.exit(0);
};
process.on('SIGTERM', end);
process.on('SIGINT', end);
