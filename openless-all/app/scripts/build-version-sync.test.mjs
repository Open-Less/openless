import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  checkVersionConsistency,
  computeNpmDependencyHash,
  parseReleaseTag,
  parseVersion,
  syncVersion,
} from '../../../scripts/cicd/lib/version.mjs';

// 1. Live repository version consistency
const live = checkVersionConsistency();
assert.equal(live.ok, true, `Live version mismatch: ${live.mismatches.join('; ')}`);

// 2. SemVer & tag parsing invariants
const stable = parseVersion('2.0.3');
assert.equal(stable.channel, 'stable');
assert.equal(stable.msiSupported, true);
assert.equal(stable.wixVersion, '2.0.3.0');
assert.equal(stable.releaseTag, 'v2.0.3-tauri');

const beta = parseVersion('2.0.4-Beta.2+build.20261201');
assert.equal(beta.channel, 'beta');
assert.equal(beta.baseVersion, '2.0.4');
assert.equal(beta.releaseCore, '2.0.4-Beta.2');
assert.equal(beta.msiSupported, false);
assert.equal(beta.releaseTag, 'v2.0.4-Beta.2-tauri');

assert.equal(parseReleaseTag('v2.0.4-Beta.2-tauri').channel, 'beta');
assert.equal(parseReleaseTag('v2.0.4-tauri').channel, 'stable');
assert.throws(() => parseVersion('256.0.0'), /exceed Windows MSI/);
assert.throws(() => parseVersion('02.0.3'), /Invalid SemVer/);
assert.throws(() => parseVersion('2.0.3-Beta.01'), /leading zeros/);
assert.throws(() => parseReleaseTag('v2.0.4'), /Invalid Tauri release tag/);

// 3. Isolated sandbox test of atomic multi-file sync + version-independent npm hash
const sandbox = mkdtempSync(join(tmpdir(), 'openless-version-sync-'));
try {
  const allDir = join(sandbox, 'openless-all');
  const appDir = join(allDir, 'app');
  mkdirSync(appDir, { recursive: true });
  mkdirSync(join(allDir, 'linux', 'host'), { recursive: true });
  mkdirSync(join(allDir, 'ios', 'Config'), { recursive: true });

  writeFileSync(join(sandbox, 'VERSION'), '2.0.3\n');
  writeFileSync(
    join(appDir, 'package.json'),
    JSON.stringify({ name: 'openless-app', version: '2.0.3' }, null, 2) + '\n',
  );
  writeFileSync(
    join(appDir, 'package-lock.json'),
    JSON.stringify(
      {
        name: 'openless-app',
        version: '2.0.3',
        lockfileVersion: 3,
        packages: {
          '': { name: 'openless-app', version: '2.0.3', dependencies: { react: '^18.3.1' } },
          'node_modules/react': {
            version: '18.3.1',
            resolved: 'https://registry.npmjs.org/react/-/react-18.3.1.tgz',
          },
        },
      },
      null,
      2,
    ) + '\n',
  );

  const hosts = [{ dir: join(appDir, 'src-tauri'), crate: 'openless' }];
  for (const host of hosts) {
    mkdirSync(host.dir, { recursive: true });
    writeFileSync(
      join(host.dir, 'tauri.conf.json'),
      JSON.stringify({ productName: 'OpenLess', version: '2.0.3' }, null, 2) + '\n',
    );
    writeFileSync(
      join(host.dir, 'Cargo.toml'),
      [
        '[package]',
        `name = "${host.crate}"`,
        'version = "2.0.3"',
        '',
        '[dependencies.keyring]',
        'version = "3.6.3"',
        '',
      ].join('\n'),
    );
    writeFileSync(
      join(host.dir, 'Cargo.lock'),
      [
        'version = 4',
        '',
        '[[package]]',
        'name = "keyring"',
        'version = "3.6.3"',
        '',
        '[[package]]',
        `name = "${host.crate}"`,
        'version = "2.0.3"',
        '',
      ].join('\n'),
    );
  }
  writeFileSync(join(allDir, 'linux', 'host', 'package-revision'), '94\n');
  writeFileSync(
    join(allDir, 'ios', 'Config', 'Version.xcconfig'),
    'MARKETING_VERSION = 0.1.0\nCURRENT_PROJECT_VERSION = 16\n',
  );

  for (const [directory, name] of [
    ['', 'openless-desktop'],
    ['linux', 'openless-linux-desktop'],
    ['ui', 'openless-ui'],
  ]) {
    const path = join(allDir, 'desktop', directory);
    mkdirSync(path, { recursive: true });
    writeFileSync(join(path, 'Cargo.toml'), `[package]\nname = "${name}"\nversion = "2.0.3"\n`);
    if (directory !== 'ui') {
      writeFileSync(
        join(path, 'Cargo.lock'),
        [name, 'openless-ui']
          .map((crate) => `[[package]]\nname = "${crate}"\nversion = "2.0.3"\n`)
          .join('\n'),
      );
    }
  }

  const hashBefore = computeNpmDependencyHash(sandbox);

  const res = syncVersion({
    repoRoot: sandbox,
    newVersion: '2.1.0-Beta.1+build.20261201',
    bumpRevision: true,
    syncIos: true,
    iosBuildNumber: 17,
  });
  assert.equal(res.ok, true);
  assert.equal(res.version, '2.1.0-Beta.1+build.20261201');
  assert.equal(res.state.packageRevision, '95');
  assert.equal(res.state.iosMarketing, '2.1.0');
  assert.equal(res.state.iosBuild, '17');
  assert.deepEqual(
    JSON.parse(readFileSync(join(sandbox, 'version.json'), 'utf8')),
    { version: '2.1.0-Beta.1+build.20261201', revision: 95, iosBuildNumber: 17 },
  );

  // Keyring dependency version in Cargo.toml and Cargo.lock must NOT be touched!
  for (const host of hosts) {
    const cargoTomlAfter = readFileSync(join(host.dir, 'Cargo.toml'), 'utf8');
    assert.match(cargoTomlAfter, /\[dependencies\.keyring\]\nversion = "3\.6\.3"/);
    const cargoLockAfter = readFileSync(join(host.dir, 'Cargo.lock'), 'utf8');
    assert.match(cargoLockAfter, /name = "keyring"\nversion = "3\.6\.3"/);
  }

  // Version bump must NOT invalidate npm dependency hash!
  const hashAfter = computeNpmDependencyHash(sandbox);
  assert.equal(hashAfter, hashBefore, 'Bumping app version must not bust npm cache key');

  // Invalid --revision must reject BEFORE mutating VERSION or manifests
  assert.throws(
    () => syncVersion({ repoRoot: sandbox, newVersion: '2.2.0', revision: '0' }),
    /Invalid package revision/,
  );
  assert.equal(
    readFileSync(join(sandbox, 'VERSION'), 'utf8').trim(),
    '2.1.0-Beta.1+build.20261201',
  );

  // Changing only version.json + sync updates every derived platform file.
  assert.equal(
    readFileSync(join(allDir, 'linux', 'host', 'package-revision'), 'utf8').trim(),
    '95',
  );

  // Missing canonical VERSION file must fail consistency check
  rmSync(join(sandbox, 'VERSION'));
  const missingCheck = checkVersionConsistency({ repoRoot: sandbox });
  assert.equal(missingCheck.ok, false);
  assert.match(missingCheck.mismatches[0], /missing canonical root VERSION/);
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('build-version-sync.test.mjs passed');
