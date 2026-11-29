// grayling/node: where things are (the same rules as crates/grayling-protocol/src/paths.rs), versions, the wire's names.
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, it } from 'node:test';
import { MAX_SOCKET_PATH, pipeName, resolvePaths, versionCmp, type PathFacts } from '../src/node/index.js';
import { sha256Hex, windowsSid } from '../src/node/paths.js';
import { camel, fromWire, snake, toWire } from '../src/node/wire.js';
import { packageRoot } from '../src/node/version.js';
import { snakeState } from './fake-host.js';

const env = (pairs: Record<string, string>) => (k: string) => pairs[k];
const facts = (os: PathFacts['os'], container = false): PathFacts => ({ os, container, user: os === 'windows' ? 'S-1-5-21-1-2-3-1001' : '1000' });

describe('paths (the rules of paths.rs)', () => {
  it('linux defaults', () => {
    const p = resolvePaths(facts('linux'), env({ HOME: '/home/a', XDG_RUNTIME_DIR: '/run/user/1000' }));
    assert.equal(p.data, '/home/a/.local/share/grayling');
    assert.equal(p.cache, '/home/a/.cache/grayling');
    assert.deepEqual(p.socket, { kind: 'unix', path: '/run/user/1000/grayling/engine.sock' });
    assert.equal(p.lock, '/home/a/.local/share/grayling/engine.lock');
    assert.equal(p.info, '/home/a/.local/share/grayling/engine.json');
  });

  it('linux with XDG folders and without a runtime folder; a relative XDG folder is ignored', () => {
    const p = resolvePaths(facts('linux'), env({ HOME: '/home/a', XDG_DATA_HOME: '/d', XDG_CACHE_HOME: '/c' }));
    assert.equal(p.data, '/d/grayling');
    assert.equal(p.cache, '/c/grayling');
    assert.deepEqual(p.socket, { kind: 'unix', path: '/d/grayling/run/engine.sock' });
    assert.equal(resolvePaths(facts('linux'), env({ HOME: '/h', XDG_DATA_HOME: 'rel' })).data, '/h/.local/share/grayling');
  });

  it('an empty variable is not set', () => {
    assert.equal(resolvePaths(facts('linux'), env({ HOME: '/h', XDG_DATA_HOME: '' })).data, '/h/.local/share/grayling');
  });

  it('a container keeps the cache in the data folder', () => {
    assert.equal(resolvePaths(facts('linux', true), env({ HOME: '/root' })).cache, '/root/.local/share/grayling/cache');
  });

  it('macOS', () => {
    const p = resolvePaths(facts('macos'), env({ HOME: '/Users/a', XDG_RUNTIME_DIR: '/ignored' }));
    assert.equal(p.data, '/Users/a/Library/Application Support/Grayling');
    assert.equal(p.cache, '/Users/a/Library/Caches/Grayling');
    assert.deepEqual(p.socket, { kind: 'unix', path: '/Users/a/Library/Application Support/Grayling/run/engine.sock' });
  });

  it('GRAYLING_HOME is the same on every Unix', () => {
    for (const os of ['linux', 'macos'] as const) {
      const p = resolvePaths(facts(os, true), env({ GRAYLING_HOME: '/tmp/g', HOME: '/h', XDG_RUNTIME_DIR: '/run/u' }));
      assert.equal(p.data, '/tmp/g');
      assert.equal(p.cache, '/tmp/g/cache');
      assert.deepEqual(p.socket, { kind: 'unix', path: '/tmp/g/run/engine.sock' });
    }
  });

  it('a long socket path moves to /tmp, by the digest of the data folder', () => {
    const long = `/tmp/${'x'.repeat(90)}`;
    const p = resolvePaths(facts('linux'), env({ GRAYLING_HOME: long }));
    // 4e12f28eea80 is also in the test of paths.rs: the two sides compute it alike.
    assert.deepEqual(p.socket, { kind: 'unix', path: '/tmp/grayling-1000-4e12f28eea80/engine.sock' });
    assert.equal(sha256Hex(long, 12), '4e12f28eea80');
    // Exactly at the limit stays.
    const at = `/t/${'y'.repeat(MAX_SOCKET_PATH - '/t//run/engine.sock'.length)}`;
    const q = resolvePaths(facts('linux'), env({ GRAYLING_HOME: at }));
    assert.ok(q.socket.kind === 'unix' && q.socket.path.startsWith(at));
    // One over moves. (Bytes, not characters.)
    const over = `/t/${'y'.repeat(MAX_SOCKET_PATH - '/t//run/engine.sock'.length + 1)}`;
    assert.ok(resolvePaths(facts('linux'), env({ GRAYLING_HOME: over })).socket.kind === 'unix' && (resolvePaths(facts('linux'), env({ GRAYLING_HOME: over })).socket as { path: string }).path.startsWith('/tmp/grayling-1000-'));
    const wide = `/t/${'é'.repeat(45)}`; // 45 characters, 90 bytes: over the limit in bytes only
    assert.ok((resolvePaths(facts('linux'), env({ GRAYLING_HOME: wide })).socket as { path: string }).path.startsWith('/tmp/grayling-1000-'));
  });

  it('the Windows pipe depends on the user and the folder, and is named as in paths.rs', () => {
    // The person's own folder, not AppData: a packaged app's AppData is redirected into its package.
    const e = env({ USERPROFILE: 'C:\\Users\\a', LOCALAPPDATA: 'C:\\Users\\a\\AppData\\Local' });
    const p = resolvePaths(facts('windows'), e);
    assert.equal(p.data, 'C:\\Users\\a\\.grayling');
    assert.equal(p.cache, 'C:\\Users\\a\\.grayling\\cache');
    assert.equal(p.lock, 'C:\\Users\\a\\.grayling\\engine.lock');
    // The digest of "<SID>\n<data folder>": the same literal is asserted in paths.rs.
    assert.deepEqual(p.socket, { kind: 'pipe', name: '\\\\.\\pipe\\grayling-cc8fb76aecf5cc5e' });
    assert.equal(pipeName('S-1-5-21-1-2-3-1001', 'C:\\Users\\a\\.grayling'), '\\\\.\\pipe\\grayling-cc8fb76aecf5cc5e');
    const other = resolvePaths({ ...facts('windows'), user: 'S-1-5-21-9-9-9-1002' }, e);
    assert.notDeepEqual(p.socket, other.socket);
    const home = resolvePaths(facts('windows'), env({ USERPROFILE: 'D:\\x', GRAYLING_HOME: 'D:\\g' }));
    assert.equal(home.data, 'D:\\g');
    assert.equal(home.cache, 'D:\\g\\cache');
    assert.notDeepEqual(p.socket, home.socket);
    // A home folder given with a trailing separator is not doubled; LOCALAPPDATA plays no part.
    assert.equal(resolvePaths(facts('windows'), env({ USERPROFILE: 'C:\\L\\' })).data, 'C:\\L\\.grayling');
    assert.throws(() => resolvePaths(facts('windows'), env({ LOCALAPPDATA: 'C:\\L' })), /home folder/);
  });

  it('no home folder is an error', () => {
    assert.throws(() => resolvePaths(facts('linux'), env({})), /home folder/);
  });

  it('the SID comes from whoami (once)', () => {
    assert.equal(windowsSid(() => '"DESKTOP-1\\chris","S-1-5-21-1111-2222-3333-1001"\r\n'), 'S-1-5-21-1111-2222-3333-1001');
    // Cached: a second call does not run it again.
    assert.equal(windowsSid(() => { throw new Error('ran again'); }), 'S-1-5-21-1111-2222-3333-1001');
  });
});

describe('versions (version_cmp of messages.rs)', () => {
  it('compares the numbers, a missing one as 0, and a suffix as older', () => {
    assert.equal(versionCmp('0.124.0', '0.2.0'), 1);
    assert.equal(versionCmp('0.2.0', '0.10.0'), -1);
    assert.equal(versionCmp('1.0', '1.0.0'), 0);
    assert.equal(versionCmp('v1.2.3', '1.2.3'), 0);
    assert.equal(versionCmp('0.2.0-rc1', '0.2.0'), -1);
    assert.equal(versionCmp('0.2.0', '0.2.0-rc1'), 1);
    assert.equal(versionCmp('0.2.0-rc1', '0.2.0-rc2'), 0);
    assert.equal(versionCmp('0.2.0+build5', '0.2.0'), 0);
    assert.equal(versionCmp('0.2.1-rc1', '0.2.0'), 1);
    assert.equal(versionCmp('x', '0'), 0);
  });
});

describe('the names on the wire', () => {
  it('camelCase and snake_case, both ways, including a digit', () => {
    assert.equal(snake('typedThrough'), 'typed_through');
    assert.equal(snake('p50Ms'), 'p50_ms');
    assert.equal(camel('p50_ms'), 'p50Ms');
    assert.equal(camel('fix_kept'), 'fixKept');
    assert.equal(snake('wmClass'), 'wm_class');
    assert.equal(snake('shown'), 'shown');
  });

  it('keys that are data are not renamed: language codes, plan names', () => {
    const state = fromWire<any>({ settings: { user_weight: 4 }, status: { model: { kind: 'personal', trained_at: 1, languages: { eng_Latn: 10, ell_Grek: 2 } }, stats: { p50_ms: 3 } } }, ['status.model.languages']);
    assert.deepEqual(state.status.model.languages, { eng_Latn: 10, ell_Grek: 2 });
    assert.equal(state.status.model.trainedAt, 1);
    assert.equal(state.settings.userWeight, 4);
    assert.equal(state.status.stats.p50Ms, 3);
    // Without the rule a code with lower-case letters after the underscore would be renamed: that is why the rule exists.
    assert.deepEqual(fromWire<any>({ languages: { zho_hans: 1 } }).languages, { zhoHans: 1 });
    assert.deepEqual(fromWire<any>({ status: { model: { languages: { zho_hans: 1 } } } }, ['status.model.languages']).status.model.languages, { zho_hans: 1 });
    const judged = { mix: { right: [1], total: [2] } };
    assert.deepEqual(toWire({ counts: { typedThrough: 1 }, judged }, ['judged']), { counts: { typed_through: 1 }, judged });
  });

  it('every field of the state the host sends is read, and none is lost or renamed twice', () => {
    const wire = snakeState('0.1.0');
    const back = toWire(fromWire(wire, ['status.model.languages']), ['status.model.languages']);
    assert.deepEqual(back, wire);
  });

  // The two sides keep step: every field of the Rust types (messages.rs) is named alike here.
  const rust = join(packageRoot(), '..', '..', 'crates', 'grayling-protocol', 'src', 'messages.rs');
  it('every field name of messages.rs survives snake → camel → snake', { skip: !existsSync(rust) && 'the Rust source is not here' }, () => {
    const src = readFileSync(rust, 'utf8');
    const names = new Set([...src.matchAll(/^\s*pub (\w+):/gm)].map((m) => m[1]));
    const counts = /counts!\(([^)]*)\)/.exec(src)?.[1] ?? '';
    for (const n of counts.split(',').map((s) => s.trim()).filter(Boolean)) names.add(n);
    assert.ok(names.size > 60, `read ${names.size} names`);
    for (const k of names) assert.equal(snake(camel(k)), k, k);
  });

  it('the status, usage and counts fields of the Rust types are in SuggestStatus (src/index.ts), but those named here', { skip: !existsSync(rust) && 'the Rust source is not here' }, () => {
    const src = readFileSync(rust, 'utf8');
    const ts = readFileSync(join(packageRoot(), 'src', 'index.ts'), 'utf8');
    // What the host has and the app's type does not: `engine`, the version of the host.
    const differs = new Set(['engine']);
    const fields = (name: string) => {
      const m = new RegExp(`pub struct ${name} \\{([^}]*)\\}`).exec(src);
      assert.ok(m, name);
      return [...m[1].matchAll(/^\s*pub (\w+):/gm)].map((x) => x[1]);
    };
    const counts = (/counts!\(([^)]*)\)/.exec(src)?.[1] ?? '').split(',').map((s) => s.trim()).filter(Boolean);
    const all = ['Status', 'SetupStatus', 'MemoryStatus', 'LlmStatus', 'ModelStatus', 'TrainingStatus', 'Device', 'Stats', 'Usage', 'Thresholds', 'TrainProgress'].flatMap(fields).concat(counts);
    const missing = all.filter((k) => !differs.has(k) && !new RegExp(`\\b${camel(k)}\\??:`).test(ts));
    assert.deepEqual(missing, []);
  });
});
