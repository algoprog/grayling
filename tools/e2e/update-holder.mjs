#!/usr/bin/env node
// A second client of the engine host (`client: 'other'`), which holds it open while the app is updated and says in a file whether it is connected:
//
//   node tools/e2e/update-holder.mjs <home> <log file>
//
// One line each time the connection changes: `<time> connected <host pid> <engine version>` or `<time> disconnected`. It never starts a host: when the
// engine is replaced it connects to the new one by itself, which is what the test looks for. Ends on SIGTERM / SIGINT (and when its file `<log>.stop` appears).
//
// It also stands in for a person who types: while the file `<log>.type` exists it asks the engine host for a suggestion every second, as the input
// method does when a box changes (the engine host's count of the suggestions it answered moves, which is what the app takes for typing where it has
// no loop of its own). The line `typing` / `quiet` of the log says when that began and ended.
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
let typing = false;
let sent = 0;
const type = async () => {
  const want = existsSync(`${log}.type`);
  if (want !== typing) {
    typing = want;
    say(want ? 'typing' : 'quiet');
  }
  if (!want || !g.connected) return;
  try {
    await g.suggestRaw({ text: `Thank you very much for ${sent++}`, place: 'other' });
  } catch {
    /* the host may be going away */
  }
};
const timer = setInterval(() => {
  look().catch(() => {});
  if (existsSync(`${log}.stop`)) end();
}, 300);
const typer = setInterval(() => void type(), 1000);
const end = async () => {
  clearInterval(timer);
  clearInterval(typer);
  say('ending');
  await g.close().catch(() => {});
  process.exit(0);
};
process.on('SIGTERM', end);
process.on('SIGINT', end);
