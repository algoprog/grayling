#!/usr/bin/env node
// The update server of tools/e2e/update.sh and update.ps1: what the app's updater talks to, on this computer.
//
//   node tools/e2e/update-server.mjs --dir <folder> --mode-file <file> [--port 8899] [--badsig <file>] [--log <file>] [--ready <file>]
//
// <folder> has `latest.json` (made by tools/release/latest-json.mjs with --base-url http://127.0.0.1:8899/files) and `files/` (what it names). What the
// server does with a request is read from <mode-file> each time, so that the test changes it between its runs of the app:
//
//   ok         everything is served, in pieces (about four seconds for the file: a download that can be seen from outside)
//   badsig     latest.json carries another file's signature (made with the same key: well formed, and not for these bytes)
//   truncated  the file's headers say its whole length, and the connection ends at 60 %
//   stall      the file's headers say its whole length, 30 % is sent, and then nothing, with the connection left open
//
// Every request is a line of the log: time, method, path, mode, what was sent. No dependencies.
import { appendFileSync, readFileSync, writeFileSync, statSync, existsSync } from 'node:fs';
import { createServer } from 'node:http';
import { join, normalize, sep } from 'node:path';

const args = process.argv.slice(2);
const opt = (name, fallback = '') => {
  const i = args.indexOf(name);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};
const dir = opt('--dir');
const modeFile = opt('--mode-file');
const port = Number(opt('--port', '8899'));
const badsigFile = opt('--badsig');
const logFile = opt('--log');
if (!dir || !modeFile) {
  console.error('usage: update-server.mjs --dir <folder> --mode-file <file> [--port 8899] [--badsig <file>] [--log <file>] [--ready <file>]');
  process.exit(2);
}
const mode = () => {
  try {
    return readFileSync(modeFile, 'utf8').trim() || 'ok';
  } catch {
    return 'ok';
  }
};
const log = (...parts) => {
  const line = [new Date().toISOString(), ...parts].join(' ');
  if (logFile) appendFileSync(logFile, line + '\n');
};

const server = createServer((req, res) => {
  const m = mode();
  const url = (req.url ?? '/').split('?')[0];
  const done = (what) => log(req.method, url, m, what);
  if (url === '/latest.json') {
    const j = JSON.parse(readFileSync(join(dir, 'latest.json'), 'utf8'));
    if (m === 'badsig' && badsigFile) for (const p of Object.values(j.platforms)) p.signature = readFileSync(badsigFile, 'utf8').trim();
    const body = JSON.stringify(j);
    res.writeHead(200, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(body) });
    res.end(body);
    return done('latest.json');
  }
  if (url.startsWith('/files/')) {
    const file = normalize(join(dir, 'files', decodeURIComponent(url.slice(7))));
    if (!file.startsWith(join(dir, 'files') + sep) || !existsSync(file)) {
      res.writeHead(404).end();
      return done('404');
    }
    const data = readFileSync(file);
    res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-length': data.length });
    let at = 0;
    const end = m === 'truncated' ? Math.floor(data.length * 0.6) : m === 'stall' ? Math.floor(data.length * 0.3) : data.length;
    const piece = Math.max(65536, Math.ceil(data.length / 60));
    const pause = m === 'ok' ? 60 : 0;
    let closed = false;
    req.on('close', () => {
      closed = true;
    });
    const next = () => {
      if (closed) return done(`closed at ${at}`);
      if (at >= end) {
        if (m === 'truncated') {
          done(`cut at ${at} of ${data.length}`);
          return res.socket?.destroy();
        }
        if (m === 'stall') return done(`stopped at ${at} of ${data.length}`);
        res.end();
        return done(`${data.length} bytes`);
      }
      res.write(data.subarray(at, Math.min(end, at + piece)));
      at = Math.min(end, at + piece);
      setTimeout(next, pause);
    };
    return next();
  }
  res.writeHead(404).end();
  done('404');
});
server.listen(port, '127.0.0.1', () => {
  log('listening', port);
  const ready = opt('--ready');
  if (ready) writeFileSync(ready, String(process.pid));
});
