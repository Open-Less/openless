import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  constants,
  cpSync,
  existsSync,
  mkdtempSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import {
  CRATES_IO_SOURCE,
  parseCargoTreeLine,
  parseCargoTreeOutput,
  resolveRustDependencies,
} from '../rust-deps.mjs';
import { resolvePythonCommand } from '../cicd/lib/context.mjs';

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');

function sha256(buf) {
  return createHash('sha256').update(buf).digest('hex');
}

// 1. cargo tree line & output parsing (proc-macros, spaces/parens in paths, git, duplicates).
{
  assert.deepEqual(parseCargoTreeLine('anyhow v1.0.105'), {
    name: 'anyhow',
    version: '1.0.105',
    procMacro: false,
    sourceDisplay: null,
  });
  assert.deepEqual(parseCargoTreeLine('anyhow v1.0.105 (*)'), {
    name: 'anyhow',
    version: '1.0.105',
    procMacro: false,
    sourceDisplay: null,
  });
  assert.deepEqual(parseCargoTreeLine('futures-macro v0.3.34 (proc-macro) (*)'), {
    name: 'futures-macro',
    version: '0.3.34',
    procMacro: true,
    sourceDisplay: null,
  });
  assert.deepEqual(
    parseCargoTreeLine('my-pm v0.1.0 (proc-macro) (/tmp/My Workspace (1)/crates/my-pm) (*)'),
    {
      name: 'my-pm',
      version: '0.1.0',
      procMacro: true,
      sourceDisplay: '/tmp/My Workspace (1)/crates/my-pm',
    },
  );
  assert.deepEqual(
    parseCargoTreeLine('openless-desktop v2.0.5-Beta.2 (C:\\work\\openless\\apps\\desktop)'),
    {
      name: 'openless-desktop',
      version: '2.0.5-Beta.2',
      procMacro: false,
      sourceDisplay: 'C:\\work\\openless\\apps\\desktop',
    },
  );
  assert.deepEqual(
    parseCargoTreeLine('ash v0.38.0+1.3.281 (*)'),
    {
      name: 'ash',
      version: '0.38.0+1.3.281',
      procMacro: false,
      sourceDisplay: null,
    },
  );
  assert.deepEqual(
    parseCargoTreeLine('custom-git v0.2.0 (https://github.com/org/repo?branch=main#deadbee)'),
    {
      name: 'custom-git',
      version: '0.2.0',
      procMacro: false,
      sourceDisplay: 'https://github.com/org/repo?branch=main#deadbee',
    },
  );
  assert.equal(parseCargoTreeLine('[build-dependencies]'), null);
  assert.equal(parseCargoTreeLine('   '), null);
  assert.throws(() => parseCargoTreeLine('not-a-valid-tree-line'), /Unable to parse cargo tree line/);

  // Same crate name with multiple versions AND same name+version from distinct sources.
  const multi = parseCargoTreeOutput(
    [
      'root-app v0.1.0 (/ws/app)',
      'shared v1.0.0',
      'shared v2.0.0',
      'shared v1.0.0 (/ws/vendor/shared)',
      'shared v1.0.0 (*)',
    ].join('\n'),
    'root-app',
  );
  assert.equal(multi.length, 4);
  assert.throws(() => parseCargoTreeOutput('other-app v0.1.0 (/ws/other)\n', 'root-app'), /Expected cargo tree root/);
}

// Resolver contract with mock Cargo and an isolated cache.
const tempRoot = mkdtempSync(join(tmpdir(), 'openless-rust-deps-test-'));
try {
  const ws = join(tempRoot, 'ws');
  const appDir = join(ws, 'app');
  const vendorDir = join(ws, 'vendor', 'patched-crate');
  const cargoHome = join(tempRoot, 'cargo-home');
  const srcIndex = join(cargoHome, 'registry', 'src', 'index.crates.io-test');
  const cacheIndex = join(cargoHome, 'registry', 'cache', 'index.crates.io-test');
  const regCrate1 = join(srcIndex, 'alpha-1.0.0');
  const regCrate2 = join(srcIndex, 'alpha-2.0.0');
  const regFallback = join(srcIndex, 'inherited-0.1.0');
  const gitRevision = '1234567890abcdef1234567890abcdef12345678';
  const gitUrl = `${pathToFileURL(join(tempRoot, 'alpha-repo')).href}?rev=1234567`;
  const gitSource = `git+${gitUrl}#${gitRevision}`;
  const checkout = join(cargoHome, 'git', 'checkouts', 'alpha-repo', gitRevision.slice(0, 7));
  const gitCrate = join(checkout, 'crates', 'alpha');
  const gitHead = join(checkout, '.git', 'HEAD');
  for (const dir of [appDir, vendorDir, regCrate1, regCrate2, regFallback, cacheIndex, dirname(gitHead), gitCrate]) {
    mkdirSync(dir, { recursive: true });
  }

  writeFileSync(join(appDir, 'Cargo.toml'), '[package]\nname = "demo-ios"\nversion = "0.1.0"\nlicense = "AGPL-3.0-only"\n');
  writeFileSync(
    join(vendorDir, 'Cargo.toml'),
    '[package]\nname = "alpha"\nversion = "1.0.0"\nlicense = "Apache-2.0"\nrepository = "https://example.com/vendor-alpha"\n',
  );
  writeFileSync(
    join(regCrate1, 'Cargo.toml'),
    String.raw`[package]
name = "alpha"
version = "1.0.0"
"license" = "MIT" # trailing comment
repository = 'https://example.com/alpha-1'
authors = [
  "Alice <alice@example.com>",
  "J\u00f6rg <jorg@example.com>",
]
license-file = "COPYING.txt"

[package.metadata]
license = "SHOULD-NOT-OVERWRITE"
released = 2026-01-02 03:04:05Z
`,
  );
  writeFileSync(join(regCrate1, '.cargo-ok'), '{"v":1}');
  const alpha1Tar = Buffer.from('alpha-1.0.0-tarball');
  writeFileSync(join(cacheIndex, 'alpha-1.0.0.crate'), alpha1Tar);
  const alpha1Sha = sha256(alpha1Tar);

  writeFileSync(
    join(regCrate2, 'Cargo.toml'),
    '[package]\nname = "alpha"\nversion = "2.0.0"\nlicense = "BSD-3-Clause"\nrepository = "https://example.com/alpha-2"\n',
  );
  writeFileSync(join(regCrate2, '.cargo-ok'), '{"v":1}');
  const alpha2Tar = Buffer.from('alpha-2.0.0-tarball');
  writeFileSync(join(cacheIndex, 'alpha-2.0.0.crate'), alpha2Tar);
  const alpha2Sha = sha256(alpha2Tar);

  writeFileSync(
    join(regFallback, 'Cargo.toml'),
    '[package]\nname = "inherited"\nversion = "0.1.0"\nlicense.workspace = true\n',
  );

  writeFileSync(gitHead, `${gitRevision}\n`);
  writeFileSync(
    join(gitCrate, 'Cargo.toml'),
    '[package]\nname = "alpha"\nversion = "1.0.0"\nlicense = "ISC"\n',
  );

  writeFileSync(
    join(ws, 'Cargo.lock'),
    `
[[package]]
name = "demo-ios"
version = "0.1.0"

[[package]]
name = "alpha"
version = "1.0.0"

[[package]]
name = "alpha"
version = "1.0.0"
source = "${CRATES_IO_SOURCE}"
checksum = "${alpha1Sha}"

[[package]]
name = "alpha"
version = "1.0.0"
source = "${gitSource}"

[[package]]
name = "alpha"
version = "2.0.0"
source = "${CRATES_IO_SOURCE}"
checksum = "${alpha2Sha}"

[[package]]
name = "inherited"
version = "0.1.0"
source = "${CRATES_IO_SOURCE}"
checksum = "deadbeef"
`,
  );

  const mockCargo = join(tempRoot, 'mock-cargo.mjs');
  const callLog = join(tempRoot, 'calls.jsonl');
  writeFileSync(
    mockCargo,
    `
import { appendFileSync } from 'node:fs';
const args = process.argv.slice(2);
appendFileSync(${JSON.stringify(callLog)}, JSON.stringify({ args, offline: process.env.CARGO_NET_OFFLINE ?? null }) + '\\n');
const sub = args[0];
const mode = process.env.MOCK_MODE || 'tier1';
if (sub === 'tree') {
  if (mode === 'tree-fail') {
    process.stderr.write('error: failed to download missing-target-crate v0.1.0\\n');
    process.exit(101);
  }
  const lines = [
    'demo-ios v0.1.0 (${appDir.replaceAll('\\', '\\\\')})',
    'alpha v1.0.0',
    'alpha v2.0.0',
    'alpha v1.0.0 (${gitUrl}#${gitRevision.slice(0, 8)})',
    'alpha v1.0.0 (${vendorDir.replaceAll('\\', '\\\\')})',
  ];
  if (mode === 'tier2') lines.push('inherited v0.1.0');
  process.stdout.write(lines.join('\\n') + '\\n');
} else if (sub === 'metadata' && args.includes('--no-deps')) {
  process.stdout.write(JSON.stringify({
    workspace_root: ${JSON.stringify(ws)},
    packages: [{
      name: 'demo-ios',
      version: '0.1.0',
      source: null,
      manifest_path: ${JSON.stringify(join(appDir, 'Cargo.toml'))},
      license: 'AGPL-3.0-only',
      license_file: null,
      repository: null,
      authors: [],
    }],
  }));
} else if (sub === 'metadata') {
  if (mode === 'tier1') {
    process.stderr.write('error: failed to download jni v0.21.1\\n');
    process.exit(101);
  }
  process.stdout.write(JSON.stringify({
    workspace_root: ${JSON.stringify(ws)},
    packages: [
      {
        name: 'inherited',
        version: '0.1.0',
        source: ${JSON.stringify(CRATES_IO_SOURCE)},
        manifest_path: ${JSON.stringify(join(regFallback, 'Cargo.toml'))},
        license: 'ISC',
        license_file: null,
        repository: 'https://example.com/inherited',
        authors: ['Fallback Author'],
      },
      {
        name: 'image',
        version: '0.25.10',
        source: ${JSON.stringify(CRATES_IO_SOURCE)},
        manifest_path: '/should/never/be/included/Cargo.toml',
        license: 'MIT',
        license_file: null,
        repository: null,
        authors: [],
      },
      {
        name: 'lopdf',
        version: '0.47.0',
        source: ${JSON.stringify(CRATES_IO_SOURCE)},
        manifest_path: '/should/never/be/included/lopdf/Cargo.toml',
        license: 'MIT',
        license_file: null,
        repository: null,
        authors: [],
      },
    ],
  }));
} else {
  process.stderr.write('unexpected subcommand: ' + sub);
  process.exit(2);
}
`,
  );

  const resolveFixture = (mode = 'tier1', options = {}) => resolveRustDependencies({
    manifestPath: join(appDir, 'Cargo.toml'),
    packageName: 'demo-ios',
    target: 'aarch64-apple-ios',
    edges: 'normal,build',
    cargoCommand: [process.execPath, mockCargo],
    env: { ...process.env, CARGO_HOME: cargoHome, CARGO_NET_OFFLINE: 'true', MOCK_MODE: mode },
    ...options,
  });

  // The selected crates are available even when full workspace metadata would fail.
  const tier1 = resolveFixture();
  assert.equal(tier1.used_metadata_fallback, false);
  assert.equal(tier1.packages.length, 5);
  // Preserve distinct path, git and registry sources for the same name and version.
  const alphaOnes = tier1.packages.filter((p) => p.name === 'alpha' && p.version === '1.0.0');
  assert.equal(alphaOnes.length, 3);
  assert.deepEqual(
    alphaOnes.map((p) => [p.source_key, p.license]).sort(),
    [
      [gitSource, 'ISC'],
      ['path:vendor/patched-crate', 'Apache-2.0'],
      [CRATES_IO_SOURCE, 'MIT'],
    ],
  );
  const registryAlpha = alphaOnes.find((pkg) => pkg.source === CRATES_IO_SOURCE);
  assert.deepEqual(registryAlpha.authors, ['Alice <alice@example.com>', 'Jörg <jorg@example.com>']);
  assert.equal(registryAlpha.license_file, 'COPYING.txt');
  assert.equal(registryAlpha.repository, 'https://example.com/alpha-1');
  const calls1 = readFileSync(callLog, 'utf8')
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line));
  assert.equal(calls1.length, 2);
  assert.deepEqual(calls1[0].args, [
    'tree', '--manifest-path', join(appDir, 'Cargo.toml'), '-p', 'demo-ios',
    '--target', 'aarch64-apple-ios', '--edges', 'normal,build', '--prefix', 'none',
    '--locked', '--color', 'never', '--format', '{p}',
  ]);
  assert.equal(calls1[0].offline, 'true');

  // Full metadata supplies the inherited license for the selected crate only.
  const tier2 = resolveFixture('tier2', { offline: true });
  assert.equal(tier2.used_metadata_fallback, true);
  assert.equal(tier2.packages.length, 6);
  assert.equal(tier2.packages.find((p) => p.name === 'inherited')?.license, 'ISC');
  assert.equal(tier2.packages.some((p) => p.name === 'image' || p.name === 'lopdf'), false);

  // 3c. CLI default output must omit manifest_path and never leak machine paths.
  const cliOut = execFileSync(
    process.execPath,
    [
      join(REPO_ROOT, 'scripts/rust-deps.mjs'),
      '--manifest-path',
      join(appDir, 'Cargo.toml'),
      '--package',
      'demo-ios',
      '--target',
      'aarch64-apple-ios',
      '--edges',
      'normal,build',
      '--cargo-command',
      JSON.stringify([process.execPath, mockCargo]),
    ],
    {
      encoding: 'utf8',
      env: { ...process.env, CARGO_HOME: cargoHome, MOCK_MODE: 'tier1' },
    },
  );
  assert.ok(!cliOut.includes(tempRoot), 'CLI output must not leak temp/machine paths');
  assert.ok(!cliOut.includes(gitUrl), 'CLI output must not leak local Git URLs');
  assert.ok(!cliOut.includes('manifest_path'), 'CLI default output must omit manifest_path');

  // The cached checkout must agree with the full lock revision.
  writeFileSync(gitHead, `${gitRevision.slice(0, -1)}9\n`);
  assert.throws(() => resolveFixture(), /failed to download jni/);
  writeFileSync(gitHead, `${gitRevision}\n`);

  const lockPath = join(ws, 'Cargo.lock');
  const validLock = readFileSync(lockPath, 'utf8');
  writeFileSync(lockPath, validLock + '\nversion = "0.2.0"\n');
  assert.throws(() => resolveFixture(), /Could not parse .*Cargo\.lock/);
  writeFileSync(lockPath, validLock);

  // A corrupt archive cannot supply a registry package's attribution.
  writeFileSync(join(cacheIndex, 'alpha-1.0.0.crate'), Buffer.from('corrupted-tarball'));
  assert.throws(() => resolveFixture(), /failed to download jni|Failed to resolve/);

  assert.throws(() => resolveFixture('tree-fail'), /missing-target-crate/);
  assert.throws(() => resolveFixture('tier1', { edges: 'all' }), /Unsupported edges/);
} finally {
  rmSync(tempRoot, { recursive: true, force: true });
}

// 4. Static script contracts & committed iOS Rust license bundle integrity.
{
  const noticesSrc = readFileSync(join(REPO_ROOT, 'apps/desktop/scripts/notices.mjs'), 'utf8');
  assert.match(noticesSrc, /resolveRustDependencies/);
  assert.match(noticesSrc, /edges:\s*'normal'/);
  assert.ok(
    !noticesSrc.includes("'--locked', '--offline'"),
    'notices.mjs must not unconditionally force --offline',
  );

  const iosScriptSrc = readFileSync(
    join(REPO_ROOT, 'apps/ios/scripts/collect-rust-licenses.py'),
    'utf8',
  );
  assert.match(iosScriptSrc, /scripts\/rust-deps\.mjs/);
  assert.match(iosScriptSrc, /"normal,build"/);
  assert.match(iosScriptSrc, /c0c56f26d9c051cac4d200c34c84e7ae9aaa853e01a982a1df08b09931e518ae/);
  assert.match(iosScriptSrc, /prepare-core\.py/);
  assert.match(iosScriptSrc, /raise SystemExit\("Missing license text for: "/);

  const iosRustDir = join(REPO_ROOT, 'apps/ios/Resources/Licenses/Rust');
  const manifestPath = join(iosRustDir, 'manifest.json');
  assert.ok(existsSync(manifestPath), 'iOS Rust license manifest.json must exist');
  const manifestRaw = readFileSync(manifestPath, 'utf8');
  const manifest = JSON.parse(manifestRaw);
  assert.ok(Array.isArray(manifest) && manifest.length > 0);

  const names = new Set(manifest.map((entry) => entry.name));
  assert.ok(names.has('openless-ios-host'), 'iOS manifest must include openless-ios-host');
  for (const name of ['openless-core', 'openless-sync-client', 'openless-sync-protocol', 'jiff']) {
    assert.ok(names.has(name), `Missing iOS dependency attribution for ${name}`);
  }
  const appLicense = sha256(readFileSync(join(REPO_ROOT, 'LICENSE')));
  for (const entry of manifest.filter((pkg) => pkg.name.startsWith('openless-'))) {
    assert.equal(entry.license, 'AGPL-3.0-only');
    assert.deepEqual(entry.files, [{ file: '../OpenLess-LICENSE.txt', sha256: appLicense }]);
  }
  for (const leaked of [
    'image',
    'lopdf',
    'native-tls',
    'aws-lc-rs',
    'aws-lc-sys',
    'jni',
    'openssl',
    'openless-desktop',
    'openless-linux-desktop',
  ]) {
    assert.ok(!names.has(leaked), `iOS manifest must not include cross-platform crate ${leaked}`);
  }

  const retained = new Set();
  for (const entry of manifest) {
    assert.ok(
      Array.isArray(entry.files) && entry.files.length > 0,
      `Missing bundled license files for ${entry.name} ${entry.version}`,
    );
    for (const fileEntry of entry.files) {
      const targetFile = resolve(iosRustDir, fileEntry.file);
      assert.ok(existsSync(targetFile), `Referenced license file missing: ${fileEntry.file}`);
      assert.equal(
        sha256(readFileSync(targetFile)),
        fileEntry.sha256,
        `SHA-256 mismatch for ${fileEntry.file}`,
      );
      if (!fileEntry.file.includes('/')) retained.add(fileEntry.file);
    }
  }

  for (const fileName of readdirSync(iosRustDir)) {
    if (fileName === 'manifest.json') continue;
    assert.ok(retained.has(fileName), `Stale license file left in iOS Rust licenses: ${fileName}`);
    const content = readFileSync(join(iosRustDir, fileName), 'utf8');
    assert.ok(!content.includes(REPO_ROOT), `Machine repo path leaked in ${fileName}`);
    assert.ok(!content.includes(homedir()), `Machine home path leaked in ${fileName}`);
  }
  assert.ok(!manifestRaw.includes(REPO_ROOT), 'Machine repo path leaked in manifest.json');
  assert.ok(!manifestRaw.includes(homedir()), 'Machine home path leaked in manifest.json');
}

// Verify desktop and iOS notice generation with the real locked Cargo graphs.
if (process.env.OPENLESS_TEST_LIVE_CARGO === '1') {
  const liveTemp = mkdtempSync(join(tmpdir(), 'openless-rust-live-'));
  try {
    // Copy the cache so all Cargo reads and writes stay in the fixture.
    const realCargoHome = process.env.CARGO_HOME || join(homedir(), '.cargo');
    const cargoHome = join(liveTemp, 'cargo-home');
    mkdirSync(cargoHome);
    for (const directory of ['registry', 'git']) {
      const source = join(realCargoHome, directory);
      if (existsSync(source)) {
        cpSync(source, join(cargoHome, directory), {
          recursive: true, dereference: true, mode: constants.COPYFILE_FICLONE,
        });
      }
    }
    const env = { ...process.env, CARGO_HOME: cargoHome, CARGO_NET_OFFLINE: 'true' };
    const noticesScript = join(REPO_ROOT, 'apps/desktop/scripts/notices.mjs');
    const notice = (target, outDir) => {
      execFileSync(process.execPath, [noticesScript, outDir, target, '--offline'], {
        cwd: REPO_ROOT, env, stdio: 'pipe',
      });
      return readFileSync(join(outDir, 'THIRD-PARTY.txt'), 'utf8');
    };
    const warmMacTarget = 'aarch64-apple-darwin';
    const warmMacNotices = notice(warmMacTarget, join(liveTemp, warmMacTarget));
    for (const [target, noticeText] of [
      [warmMacTarget, warmMacNotices],
      ...['x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu'].map(
        (target) => [target, notice(target, join(liveTemp, target))],
      ),
    ]) {
      assert.ok(noticeText.length > 1000);
      assert.ok(!noticeText.includes(REPO_ROOT), `Repo path leaked for ${target}`);
      assert.ok(!noticeText.includes(homedir()), `Home path leaked for ${target}`);
      assert.ok(!noticeText.includes('jni 0.21.1'), `Android jni leaked into ${target}`);
      assert.ok(!noticeText.includes('aws-lc-rs '), `aws-lc-rs leaked into ${target}`);
    }

    const py = resolvePythonCommand(env);
    const iosOut = join(liveTemp, 'ios');
    execFileSync(py.command, [
      ...py.prefixArgs, join(REPO_ROOT, 'apps/ios/scripts/collect-rust-licenses.py'),
      '--offline', '--output', iosOut,
    ], { cwd: REPO_ROOT, env, stdio: 'pipe' });
    const iosManifest = readFileSync(join(iosOut, 'manifest.json'), 'utf8');
    const committed = readFileSync(join(REPO_ROOT, 'apps/ios/Resources/Licenses/Rust/manifest.json'), 'utf8');
    assert.deepEqual(JSON.parse(iosManifest), JSON.parse(committed), 'Regenerate the iOS Rust notices after graph changes');
    assert.ok(!iosManifest.includes(REPO_ROOT) && !iosManifest.includes(homedir()));
    assert.ok(!iosManifest.includes(liveTemp));

    // Remove the Android-only crate from the copied cache to detect full workspace metadata.
    for (const [subdirectory, filename] of [['cache', 'jni-0.21.1.crate'], ['src', 'jni-0.21.1']]) {
      const cache = join(cargoHome, 'registry', subdirectory);
      for (const index of readdirSync(cache)) {
        rmSync(join(cache, index, filename), { recursive: true, force: true });
      }
    }
    assert.equal(notice(warmMacTarget, join(liveTemp, 'cold-mac')), warmMacNotices);
  } finally {
    rmSync(liveTemp, { recursive: true, force: true });
  }
}
