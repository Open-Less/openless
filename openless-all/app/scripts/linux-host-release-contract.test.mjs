import assert from 'node:assert/strict';
import { existsSync } from 'node:fs';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../..', import.meta.url));
const load = (path) => readFile(join(root, path), 'utf8');
const exists = (path) => existsSync(join(root, path));

const [ci, build, release, linux, action, pack, verify, gate, manifest, revisionFile, buildScript, host] =
  await Promise.all([
    load('.github/workflows/ci.yml'),
    load('.github/workflows/build.yml'),
    load('.github/workflows/release.yml'),
    load('scripts/cicd/lib/platforms/linux.mjs'),
    load('openless-all/linux/scripts/build-linux-packages.sh'),
    load('openless-all/app/../linux/scripts/package-linux-qt.sh'),
    load('openless-all/app/../linux/scripts/verify-linux-host-packages.sh'),
    load('openless-all/app/scripts/check-core-deps.ps1'),
    load('openless-all/linux/host/Cargo.toml'),
    load('openless-all/linux/host/package-revision'),
    load('openless-all/linux/host/build.rs'),
    load('openless-all/linux/host/src/update_check.rs'),
  ]);

// ── 1. 一个平台一个文件：Linux 不再有自己的工作流 ──────────────────────────
for (const name of ['check-linux.yml', 'release-linux.yml']) {
  assert.equal(exists(`.github/workflows/${name}`), false, `${name} must not exist`);
}

// CI and reusable release builds share the Linux CLI and the same distro-specific packager.
for (const workflow of [ci, build]) {
  const job = workflow.split('\n  linux:\n')[1].split(/\n  [\w-]+:\n/)[0];
  assert.match(job, /runs-on: ubuntu-24\.04/);
  assert.match(job, /profile: linux-host/);
  assert.match(job, /linux-host-packages/);
}
assert.match(ci, /cli\.mjs check linux/);
assert.match(build, /cli\.mjs linux --mode release/);
assert.match(linux, /'test'.*'openless-linux-host'.*'openless-linux-web'/);
assert.match(linux, /'clippy'.*'openless-linux-host'/);
assert.match(linux, /'build-linux-packages\.sh'/);
assert.match(ci, /references_x11_/);
assert.match(ci, /check-core-deps\.ps1 openless-linux-host/);
assert.match(ci, /openless-tauri-shared\/Cargo\.toml --test remote_tls/);
assert.match(action, /sha256sum \.\/\*\.deb \.\/\*\.rpm > SHA256SUMS/);
assert.ok(action.includes('bash ../linux/scripts/verify-linux-host-packages.sh'));
assert.match(action, /OpenLess_linux_x86_64\.deb/);
assert.match(action, /OpenLess_linux_x86_64\.rpm/);
const fedora = await load('openless-all/linux/scripts/fedora-host-packages.sh');
assert.match(action, /package-linux-qt\.sh --formats deb/);
assert.match(action, /verify-linux-host-packages\.sh --formats deb/);
assert.equal((action.match(/fedora:43 bash .*fedora-host-packages\.sh/g) ?? []).length, 2,
  'build and verification must use separate Fedora containers');
assert.match(action, /fedora-host-packages\.sh build/);
assert.match(action, /fedora-host-packages\.sh verify/);
assert.match(fedora, /CARGO_TARGET_DIR=\/build\/target/);
assert.match(fedora, /unset OPENLESS_HOST_BINARY OPENLESS_QT_BINARY OPENLESS_GTK_BINARY/);
assert.match(fedora, /package-linux-qt\.sh --formats rpm/);
assert.match(fedora, /dnf install -y \/artifacts\/\*\.rpm/);
assert.match(fedora, /verify-linux-host-packages\.sh --formats rpm/);
assert.match(fedora, /openless-linux-web --ctl --help/);
assert.match(verify, /libLayerShellQtInterface\\\.so\\\.5/);
assert.match(verify, /libLayerShellQtInterface\.so\.6/);
assert.doesNotMatch(pack, /QT_HOST_SRC.*-nt|QT_HOST_BIN/);
assert.equal(exists('openless-all/linux/qt/openless-qt'), false, 'no committed Qt ELF fallback');
assert.match(ci, /openless-linux-host-direct-download/, 'CI publishes the direct-download aliases');

assert.match(release, /uses: \.\/\.github\/workflows\/build\.yml/);
assert.match(release, /LINUX_ACCEPTED_RELEASE_TAG: \$\{\{ vars\.LINUX_ACCEPTED_RELEASE_TAG \}\}/);

// ── 5. 版本与依赖边界 ──────────────────────────────────────────────────────
assert.match(gate, /cargo tree --locked/);
assert.match(gate, /tauri\|wry\|webkit2gtk/);
assert.doesNotMatch(manifest, /legacy-preferences-write/);

const revision = revisionFile.trim();
assert.match(revision, /^[1-9][0-9]*$/, 'Linux package revision must be a positive integer');
assert.ok(Number(revision) > 79, 'new Linux packages must upgrade the last -79 candidate');
assert.match(linux, /readPackageRevision\(\)/);
assert.match(buildScript, /rerun-if-changed=package-revision/);
assert.match(buildScript, /rerun-if-env-changed=OPENLESS_LINUX_VERSION/);
assert.match(buildScript, /OPENLESS_APP_VERSION=\{expected\}/);
assert.match(host, /env!\("OPENLESS_APP_VERSION"\)/);
assert.match(verify, /DEB_VERSION=\$\(dpkg-deb --field/);
assert.match(verify, /OpenLess \$DEB_VERSION/);
assert.ok(pack.includes('linux/host/package-revision'));
assert.match(pack, /if \[ "\$VERSION" != "\$EXPECTED_VERSION" \]/);

console.log('linux-host-release contract test passed');
