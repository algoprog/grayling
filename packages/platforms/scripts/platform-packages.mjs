#!/usr/bin/env node
// The release script of the npm packages that carry the `grayling` program.
//
//   node scripts/platform-packages.mjs --programs <dir> --version <x.y.z> [--out <dir>] [--main <dir>] [--set-version] [--partial]
//
// Given a folder of built programs it writes
//
//   <out>/grayling-<platform>-<arch>/   six packages, @algoprog/grayling-<platform>-<arch> (package.json with os, cpu and libc, bin/grayling[.exe], LICENSE, README.md),
//                                       ready for `npm publish`; the main package finds its program in one of them;
//   <main>/program.json                 what `installProgram()` downloads when no platform package was installed (npm skips
//                                       them with --no-optional, on musl, and on systems with no package): for each target the
//                                       archive's file name, size and SHA-256 (it ships in the main package);
//   <main>/package.json                 its `optionalDependencies`, pinned to --version.
//
// The folder of built programs has, for each target (Rust target triple), the program and the archive that CI uploads to the
// GitHub release (the one `installProgram()` downloads):
//
//   <programs>/x86_64-unknown-linux-gnu/grayling                  <programs>/grayling-<version>-x86_64-unknown-linux-gnu.tar.gz
//   <programs>/x86_64-pc-windows-msvc/grayling.exe                <programs>/grayling-<version>-x86_64-pc-windows-msvc.zip
//   ... (aarch64-unknown-linux-gnu, aarch64-apple-darwin, x86_64-apple-darwin, aarch64-pc-windows-msvc)
//
// WHY THE OPTIONAL DEPENDENCIES ARE ADDED HERE AND NOT KEPT IN packages/grayling/package.json: the six packages do not exist on npm
// until a release is published, so while they are not published an `optionalDependencies` entry that names them makes
// `npm install` fail to find them (an optional dependency that cannot be found is skipped, but npm still asks the registry for it
// and, for a package that was never published, warns and can fail a lockfile install with --prefer-offline or an offline mirror).
// The repository's package.json therefore has none, and this script pins them to the version being released, in the copy that is
// published. Run it in the release job, after the programs are built and before `npm publish` of each package.
//
// No dependencies: Node 20 or newer.
import { createHash } from 'node:crypto';
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));

/** The six targets and their packages. Kept in step with PLATFORM_PACKAGES in packages/grayling/src/node/program.ts (a test checks). */
export const PLATFORMS = {
  'x86_64-unknown-linux-gnu': { name: '@algoprog/grayling-linux-x64', os: 'linux', cpu: 'x64', libc: 'glibc', title: 'Linux x64 (glibc)' },
  'aarch64-unknown-linux-gnu': { name: '@algoprog/grayling-linux-arm64', os: 'linux', cpu: 'arm64', libc: 'glibc', title: 'Linux arm64 (glibc)' },
  'aarch64-apple-darwin': { name: '@algoprog/grayling-darwin-arm64', os: 'darwin', cpu: 'arm64', title: 'macOS on Apple silicon' },
  'x86_64-apple-darwin': { name: '@algoprog/grayling-darwin-x64', os: 'darwin', cpu: 'x64', title: 'macOS on Intel' },
  'x86_64-pc-windows-msvc': { name: '@algoprog/grayling-win32-x64', os: 'win32', cpu: 'x64', title: 'Windows x64' },
  'aarch64-pc-windows-msvc': { name: '@algoprog/grayling-win32-arm64', os: 'win32', cpu: 'arm64', title: 'Windows arm64' },
};

const sha256 = (file) => createHash('sha256').update(readFileSync(file)).digest('hex');

/** Writes the packages and program.json. Returns what was written. */
export function build({ programs, version, out, main, license, setVersion = false, partial = false }) {
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) throw new Error(`--version: not a version such as 1.2.3: ${version}`);
  const mainJson = join(main, 'package.json');
  const pkg = JSON.parse(readFileSync(mainJson, 'utf8'));
  if (pkg.version !== version) {
    if (!setVersion) throw new Error(`${mainJson} is version ${pkg.version}, not ${version} (change it, or pass --set-version)`);
    pkg.version = version;
  }
  const written = [];
  const manifest = { version, targets: {} };
  const missing = [];
  for (const [target, p] of Object.entries(PLATFORMS)) {
    const exe = p.os === 'win32' ? 'grayling.exe' : 'grayling';
    const program = join(programs, target, exe);
    const archive = `grayling-${version}-${target}.${p.os === 'win32' ? 'zip' : 'tar.gz'}`;
    if (!existsSync(program) || !existsSync(join(programs, archive))) {
      missing.push(`${target}: ${!existsSync(program) ? program : join(programs, archive)}`);
      continue;
    }
    const dir = join(out, p.name.slice(p.name.indexOf('/') + 1));
    rmSync(dir, { recursive: true, force: true });
    mkdirSync(join(dir, 'bin'), { recursive: true });
    copyFileSync(program, join(dir, 'bin', exe));
    chmodSync(join(dir, 'bin', exe), 0o755);
    copyFileSync(license, join(dir, 'LICENSE'));
    writeFileSync(
      join(dir, 'README.md'),
      `# ${p.name}\n\nThe \`grayling\` program for ${p.title}, used by the [\`grayling\`](https://www.npmjs.com/package/grayling) package. Install that package, not this one.\n`,
    );
    writeFileSync(
      join(dir, 'package.json'),
      JSON.stringify(
        {
          name: p.name,
          version,
          description: `The grayling program for ${p.title}. Installed by the grayling package.`,
          license: 'AGPL-3.0-only',
          repository: { type: 'git', url: 'git+https://github.com/algoprog/grayling.git', directory: 'packages/platforms' },
          homepage: 'https://github.com/algoprog/grayling',
          os: [p.os],
          cpu: [p.cpu],
          // Only where it matters: a Linux with glibc (npm leaves these off an Alpine, where the program would not start).
          ...(p.libc ? { libc: [p.libc] } : {}),
          files: ['bin', 'LICENSE', 'README.md'],
          // Yarn Plug'n'Play must unpack it to run it.
          preferUnplugged: true,
          publishConfig: { access: 'public' },
        },
        null,
        2,
      ) + '\n',
    );
    manifest.targets[target] = { file: archive, size: statSync(join(programs, archive)).size, sha256: sha256(join(programs, archive)) };
    written.push(p.name);
  }
  if (missing.length && !partial) throw new Error(`not built, or no archive for:\n  ${missing.join('\n  ')}\n(--partial writes the others)`);
  if (!written.length) throw new Error('no program found in ' + programs);

  writeFileSync(join(main, 'program.json'), JSON.stringify(manifest, null, 2) + '\n');
  pkg.optionalDependencies = Object.fromEntries(written.sort().map((n) => [n, version]));
  writeFileSync(mainJson, JSON.stringify(pkg, null, 2) + '\n');
  return { written, missing, manifest };
}

function main() {
  const args = process.argv.slice(2);
  const get = (name) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : undefined;
  };
  const has = (name) => args.includes(name);
  const programs = get('--programs');
  const version = get('--version');
  if (!programs || !version || has('--help')) {
    console.error('usage: node scripts/platform-packages.mjs --programs <dir> --version <x.y.z> [--out <dir>] [--main <dir>] [--license <file>] [--set-version] [--partial]');
    process.exit(programs && version ? 0 : 2);
  }
  try {
    const r = build({
      programs: resolve(programs),
      version,
      out: resolve(get('--out') ?? join(here, '..', 'dist')),
      main: resolve(get('--main') ?? join(here, '..', '..', 'grayling')),
      license: resolve(get('--license') ?? join(here, '..', '..', '..', 'LICENSE')),
      setVersion: has('--set-version'),
      partial: has('--partial'),
    });
    console.log(`wrote ${r.written.join(', ')}`);
    if (r.missing.length) console.warn(`left out (--partial):\n  ${r.missing.join('\n  ')}`);
  } catch (e) {
    console.error(`platform-packages: ${e.message}`);
    process.exit(1);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();
