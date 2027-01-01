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
} from '../cicd/lib/version.mjs';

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
  mkdirSync(join(sandbox, 'platforms', 'linux', 'host'), { recursive: true });
  mkdirSync(join(sandbox, 'apps', 'ios', 'Config'), { recursive: true });

  writeFileSync(join(sandbox, 'VERSION'), '2.0.3\n');
  writeFileSync(join(sandbox, 'version.json'), JSON.stringify({
    version: '2.0.3', revision: 94, iosBuildNumber: 16,
  }));
  const tools = join(sandbox, 'packaging', 'desktop');
  mkdirSync(tools, { recursive: true });
  writeFileSync(join(tools, 'package-lock.json'), JSON.stringify({
    lockfileVersion: 3, packages: { '': { name: 'openless-installer-tools' } },
  }));
  writeFileSync(join(sandbox, 'platforms', 'linux', 'host', 'package-revision'), '94\n');
  writeFileSync(
    join(sandbox, 'apps', 'ios', 'Config', 'Version.xcconfig'),
    'MARKETING_VERSION = 0.1.0\nCURRENT_PROJECT_VERSION = 16\n',
  );

  for (const [directory, name] of [
    ['apps/desktop', 'openless-desktop'],
    ['apps/desktop/linux', 'openless-linux-desktop'],
    ['crates/desktop-ui', 'openless-ui'],
  ]) {
    const path = join(sandbox, directory);
    mkdirSync(path, { recursive: true });
    writeFileSync(
      join(path, 'Cargo.toml'),
      `[package]\nname = "${name}"\nversion = "2.0.3"\n[dependencies.keyring]\nversion = "3.6.3"\n`,
    );
  }
  writeFileSync(
    join(sandbox, 'Cargo.lock'),
    ['openless-desktop', 'openless-linux-desktop', 'openless-ui', 'keyring']
      .map((crate) => `[[package]]\nname = "${crate}"\nversion = "${crate === 'keyring' ? '3.6.3' : '2.0.3'}"\n`)
      .join('\n'),
  );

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

  // Keyring dependency version in Cargo.toml and root Cargo.lock must NOT be touched!
  for (const dir of [join(sandbox, 'apps/desktop'), join(sandbox, 'apps/desktop/linux'), join(sandbox, 'crates/desktop-ui')]) {
    const cargoTomlAfter = readFileSync(join(dir, 'Cargo.toml'), 'utf8');
    assert.match(cargoTomlAfter, /\[dependencies\.keyring\]\nversion = "3\.6\.3"/);
  }
  const cargoLockAfter = readFileSync(join(sandbox, 'Cargo.lock'), 'utf8');
  assert.match(cargoLockAfter, /name = "keyring"\nversion = "3\.6\.3"/);
  for (const crate of ['openless-desktop', 'openless-linux-desktop', 'openless-ui']) {
    assert.match(cargoLockAfter, new RegExp(`name = "${crate}"\\nversion = "2\\.1\\.0-Beta\\.1\\+build\\.20261201"`));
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
    readFileSync(join(sandbox, 'platforms', 'linux', 'host', 'package-revision'), 'utf8').trim(),
    '95',
  );

  // Missing derived VERSION file must fail consistency check
  rmSync(join(sandbox, 'VERSION'));
  const missingCheck = checkVersionConsistency({ repoRoot: sandbox });
  assert.equal(missingCheck.ok, false);
  assert.match(missingCheck.mismatches[0], /missing derived version file/);
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('build-version-sync.test.mjs passed');
