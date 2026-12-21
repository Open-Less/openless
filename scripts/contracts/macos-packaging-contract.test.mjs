import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { accessSync, constants, existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import {
  DESKTOP_ROOT,
  MACOS_ROOT,
  PACKAGING_ROOT,
  REPO_ROOT,
} from '../cicd/lib/context.mjs';
import { buildMacos, checkMacos } from '../cicd/lib/platforms/macos.mjs';

const normalize = (value) => String(value).replaceAll('\\', '/');

function captureStdout(fn) {
  const chunks = [];
  const originalWrite = process.stdout.write;
  process.stdout.write = (chunk) => {
    chunks.push(String(chunk));
    return true;
  };
  try {
    fn();
  } finally {
    process.stdout.write = originalWrite;
  }
  return normalize(chunks.join(''));
}

// 1. macOS shell scripts pass syntax checks and preserve executable bits.
const bashScripts = [
  'build-mac.sh',
  'macos-build-env.sh',
  'check-macos-audio-usage-description.sh',
  'rustc-macos-proc-macro-wrapper.sh',
  'macos-dmg-bin/hdiutil',
];
if (process.platform !== 'win32') {
  for (const rel of bashScripts) {
    const full = join(MACOS_ROOT, 'scripts', rel);
    assert.ok(existsSync(full), `Missing macOS script: ${rel}`);
    const syntax = spawnSync('bash', ['-n', full], { encoding: 'utf8' });
    assert.equal(syntax.status, 0, `bash -n failed for ${rel}: ${syntax.stderr}`);
  }
  for (const rel of [
    'build-mac.sh',
    'check-macos-audio-usage-description.sh',
    'rustc-macos-proc-macro-wrapper.sh',
    'macos-dmg-bin/hdiutil',
  ]) {
    accessSync(join(MACOS_ROOT, 'scripts', rel), constants.X_OK);
  }
}

// Check bundle identity and paths consumed by the shell entry point.
const buildMacSrc = readFileSync(join(MACOS_ROOT, 'scripts', 'build-mac.sh'), 'utf8');
assert.doesNotMatch(buildMacSrc, /\.\.\/desktop|openless-all/);
assert.match(buildMacSrc, /DESKTOP_ROOT="\$REPO_ROOT\/apps\/desktop"/);
assert.match(buildMacSrc, /PACKAGING_ROOT="\$REPO_ROOT\/packaging\/desktop"/);
assert.match(buildMacSrc, /OPENLESS_BUNDLE_ID=\$\{OPENLESS_BUNDLE_ID:-com\.openless\.app\}/);
assert.match(buildMacSrc, /OPENLESS_APP_DIR_NAME=\$\{OPENLESS_APP_DIR_NAME:-OpenLess\}/);
assert.match(buildMacSrc, /--manifest-path "\$DESKTOP_ROOT\/Cargo\.toml"/);
assert.match(buildMacSrc, /"\$DESKTOP_ROOT\/scripts\/notices\.mjs"/);
assert.match(buildMacSrc, /"\$DESKTOP_ROOT\/scripts\/sign-update\.mjs"/);
assert.match(buildMacSrc, /"\$PACKAGING_ROOT\/node_modules\/\.bin\/tauri"/);

// 3. Packaged bundle metadata & macOS resources resolve cleanly from apps/desktop.
const tauriConf = JSON.parse(readFileSync(join(DESKTOP_ROOT, 'tauri.conf.json'), 'utf8'));
assert.equal(tauriConf.productName, 'OpenLess');
assert.equal(tauriConf.identifier, 'com.openless.app');
for (const rel of [
  tauriConf.bundle?.macOS?.infoPlist,
  tauriConf.bundle?.macOS?.entitlements,
  tauriConf.bundle?.macOS?.dmg?.background,
]) {
  assert.ok(rel, 'Missing macOS bundle path in apps/desktop/tauri.conf.json');
  const resolved = resolve(DESKTOP_ROOT, rel);
  assert.ok(existsSync(resolved), `Missing macOS bundle asset: ${rel} (${resolved})`);
  assert.ok(
    normalize(resolved).startsWith(`${normalize(MACOS_ROOT)}/`),
    `macOS bundle asset must live under platforms/macos: ${rel}`,
  );
}
for (const icon of tauriConf.bundle?.icon ?? []) {
  assert.ok(existsSync(resolve(DESKTOP_ROOT, icon)), `Missing desktop icon: ${icon}`);
}
for (const source of Object.keys(tauriConf.bundle?.resources ?? {})) {
  assert.ok(existsSync(resolve(DESKTOP_ROOT, source)), `Missing bundled resource: ${source}`);
}
const dmgLayout = JSON.parse(readFileSync(join(MACOS_ROOT, 'dmg', 'layout.json'), 'utf8'));
assert.ok(
  existsSync(resolve(MACOS_ROOT, dmgLayout.retinaBackground)),
  `Missing Retina DMG background: ${dmgLayout.retinaBackground}`,
);

// The Python suite next to macos-dmg-layout.py runs against the real
// ds_store and mac_alias packages on macOS. Keep this target portable.
const { CARGO_TARGET_DIR, OPENLESS_BUNDLE_ID, OPENLESS_APP_DIR_NAME, ...cleanEnv } = process.env;
const buildDryRun = captureStdout(() =>
  buildMacos({
    arch: 'aarch64',
    mode: 'release',
    smoke: true,
    dryRun: true,
    env: { ...cleanEnv, CI: 'false', GITHUB_ACTIONS: 'false' },
  }),
);
assert.match(
  buildDryRun,
  new RegExp(
    `(?:\\[dry-run\\] \\(cwd=${normalize(PACKAGING_ROOT).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\) npm(?:\\.cmd)? ci|\\[installer\\] dependencies up to date)`,
  ),
);
assert.match(
  buildDryRun,
  new RegExp(
    `\\[dry-run\\] \\(cwd=${normalize(MACOS_ROOT).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\) bash .*platforms/macos/scripts/build-mac\\.sh`,
  ),
);
assert.match(
  buildDryRun,
  /lipo .*apps\/desktop\/target\/release\/bundle\/macos\/OpenLess\.app\/Contents\/MacOS\/openless -verify_arch arm64/,
);
assert.match(
  buildDryRun,
  /codesign --verify --deep --strict --verbose=2 .*apps\/desktop\/target\/release\/bundle\/macos\/OpenLess\.app/,
);

const customTargetDryRun = captureStdout(() =>
  buildMacos({
    arch: 'x86_64',
    mode: 'debug',
    smoke: true,
    dryRun: true,
    env: { ...cleanEnv, CARGO_TARGET_DIR: 'custom-mac-target', CI: 'true' },
  }),
);
const resolvedCustomTarget = normalize(resolve('custom-mac-target'));
assert.ok(
  customTargetDryRun.includes(`${resolvedCustomTarget}/debug/bundle/macos/OpenLess.app/Contents/MacOS/openless -verify_arch x86_64`),
  customTargetDryRun,
);

const checkDryRun = captureStdout(() =>
  checkMacos({
    dryRun: true,
    env: cleanEnv,
  }),
);
const esc = (p) => normalize(p).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
assert.match(
  checkDryRun,
  new RegExp(`\\[dry-run\\] \\(cwd=${esc(DESKTOP_ROOT)}\\) cargo build --locked --bin openless --timings`),
);
assert.match(
  checkDryRun,
  new RegExp(`\\[dry-run\\] \\(cwd=${esc(REPO_ROOT)}\\) cargo test --locked --package openless-core`),
);
const desktopManifest = readFileSync(join(DESKTOP_ROOT, 'Cargo.toml'), 'utf8');
assert.doesNotMatch(desktopManifest, /^\s*test\s*=\s*false\s*$/m);
assert.doesNotMatch(desktopManifest, /platforms\/macos\/host\/tests\/apple_speech\.rs/);

assert.match(
  checkDryRun,
  new RegExp(`\\[dry-run\\] \\(cwd=${esc(DESKTOP_ROOT)}\\) cargo test --locked --bin openless -- --test-threads=1`),
);
assert.doesNotMatch(checkDryRun, /--test apple_speech/);
assert.match(
  checkDryRun,
  new RegExp(
    `\\[dry-run\\] \\(cwd=${esc(REPO_ROOT)}\\) cargo test --locked --manifest-path crates/adapters-desktop/Cargo\\.toml`,
  ),
);
assert.doesNotMatch(checkDryRun, /crates\/openless-desktop-host/);

console.log('macos-packaging-contract.test.mjs passed');
