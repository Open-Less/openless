import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { accessSync, constants, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import {
  DESKTOP_ROOT,
  MACOS_ROOT,
  PACKAGING_ROOT,
  REPO_ROOT,
} from '../cicd/lib/context.mjs';
import {
  existingPlatformOutputs,
  listArtifactFiles,
  platformOutputPaths,
  stageExistingPlatformOutputs,
} from '../cicd/lib/artifacts.mjs';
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
assert.doesNotMatch(customTargetDryRun, /\[artifacts\] macOS outputs:/);

const ciStageDryRun = captureStdout(() =>
  buildMacos({
    arch: 'x86_64',
    mode: 'release',
    smoke: true,
    dryRun: true,
    env: {
      ...cleanEnv,
      CARGO_TARGET_DIR: 'custom-mac-target',
      OPENLESS_APP_DIR_NAME: 'OpenLess Custom',
      OPENLESS_BUNDLE_ID: 'org.example.openless.personal',
      OPENLESS_STAGE_ARTIFACTS: '1',
      CI: 'true',
    },
  }),
);
assert.ok(
  ciStageDryRun.includes(`"${resolvedCustomTarget}/release/bundle/macos/OpenLess Custom.app/Contents/MacOS/openless" -verify_arch x86_64`),
  ciStageDryRun,
);
assert.match(ciStageDryRun, /\[artifacts\] macOS outputs: .*artifacts\/macos/);

// Real filesystem fixtures for custom CARGO_TARGET_DIR staging (absolute,
// relative, empty/CI fallback, stale-target isolation, and Windows/Linux paths).
const sandbox = mkdtempSync(join(tmpdir(), 'openless-macos-artifacts-'));
const savedCwd = process.cwd();
try {
  const customAbs = join(sandbox, 'abs-target');
  const dmgDir = join(customAbs, 'release', 'bundle', 'dmg');
  const macBundleDir = join(customAbs, 'release', 'bundle', 'macos');
  const appBinDir = join(macBundleDir, 'OpenLess.app', 'Contents', 'MacOS');
  mkdirSync(dmgDir, { recursive: true });
  mkdirSync(appBinDir, { recursive: true });
  writeFileSync(join(dmgDir, 'OpenLess_2.0.5_aarch64.dmg'), 'fresh-dmg');
  writeFileSync(join(macBundleDir, 'OpenLess_aarch64.app.tar.gz'), 'fresh-tar');
  writeFileSync(join(appBinDir, 'openless'), 'fresh-bin');

  const artifactsRoot = join(sandbox, 'artifacts');
  const stagedAbs = stageExistingPlatformOutputs('macos', {
    mode: 'release',
    root: artifactsRoot,
    clean: true,
    env: { CARGO_TARGET_DIR: customAbs },
  });
  assert.equal(stagedAbs, join(artifactsRoot, 'macos'));
  assert.deepEqual(listArtifactFiles(artifactsRoot), [
    'macos/OpenLess.app/Contents/MacOS/openless',
    'macos/OpenLess_2.0.5_aarch64.dmg',
    'macos/OpenLess_aarch64.app.tar.gz',
  ]);
  assert.equal(readFileSync(join(artifactsRoot, 'macos', 'OpenLess_2.0.5_aarch64.dmg'), 'utf8'), 'fresh-dmg');

  // Relative CARGO_TARGET_DIR resolves consistently against cwd.
  const relCwd = join(sandbox, 'rel-cwd');
  const relDmgDir = join(relCwd, 'rel-target', 'release', 'bundle', 'dmg');
  mkdirSync(relDmgDir, { recursive: true });
  writeFileSync(join(relDmgDir, 'OpenLess_2.0.5_aarch64.dmg'), 'rel-dmg');
  process.chdir(relCwd);
  const stagedRel = stageExistingPlatformOutputs('macos', {
    mode: 'release',
    root: join(sandbox, 'artifacts-rel'),
    clean: true,
    env: { CARGO_TARGET_DIR: 'rel-target' },
  });
  assert.ok(stagedRel);
  assert.equal(
    readFileSync(join(sandbox, 'artifacts-rel', 'macos', 'OpenLess_2.0.5_aarch64.dmg'), 'utf8'),
    'rel-dmg',
  );

  // Empty custom target never falls back to default apps/desktop/target outputs.
  const emptyTarget = join(sandbox, 'empty-target');
  mkdirSync(emptyTarget, { recursive: true });
  const customPaths = platformOutputPaths('macos', {
    mode: 'release',
    env: { CARGO_TARGET_DIR: emptyTarget },
  }).map(normalize);
  assert.ok(customPaths.every((p) => p.startsWith(`${normalize(emptyTarget)}/`)));
  assert.equal(
    stageExistingPlatformOutputs('macos', {
      mode: 'release',
      root: artifactsRoot,
      clean: true,
      env: { CARGO_TARGET_DIR: emptyTarget },
    }),
    null,
  );
  assert.deepEqual(listArtifactFiles(artifactsRoot), []);

  // Blank CARGO_TARGET_DIR preserves the default target path.
  const defaultPaths = platformOutputPaths('macos', {
    mode: 'release',
    env: { CARGO_TARGET_DIR: '   ' },
  }).map(normalize);
  assert.ok(defaultPaths.every((p) => p.startsWith(`${normalize(join(DESKTOP_ROOT, 'target', 'release'))}/`)));

  // Custom product name aligns with buildMacos smoke checks.
  const customAppBin = join(customAbs, 'release', 'bundle', 'macos', 'OpenLess Custom.app', 'Contents', 'MacOS');
  mkdirSync(customAppBin, { recursive: true });
  writeFileSync(join(customAppBin, 'openless'), 'custom-bin');
  const personal = {
    CARGO_TARGET_DIR: customAbs,
    OPENLESS_APP_DIR_NAME: 'OpenLess Custom',
    OPENLESS_BUNDLE_ID: 'org.example.openless.personal',
    OPENLESS_TARGET_ARCH: 'aarch64',
  };
  writeFileSync(join(dmgDir, 'OpenLess Custom_2.0.5_aarch64.dmg'), 'personal');
  writeFileSync(join(dmgDir, 'OpenLess Custom_2.0.4_aarch64.dmg'), 'stale');
  writeFileSync(join(dmgDir, 'OpenLess Custom_2.0.5_x64.dmg'), 'other architecture');
  const current = (env) => existingPlatformOutputs('macos', { mode: 'release', version: '2.0.5', env })
    .map((entry) => entry.target).sort();
  assert.deepEqual(current(personal), ['OpenLess Custom.app', 'OpenLess Custom_2.0.5_aarch64.dmg']);
  assert.deepEqual(current({ CARGO_TARGET_DIR: customAbs, OPENLESS_TARGET_ARCH: 'aarch64' }), [
    'OpenLess.app', 'OpenLess_2.0.5_aarch64.dmg', 'OpenLess_aarch64.app.tar.gz',
  ]);

  // Unsafe product names cannot escape bundle or artifact directories.
  for (const bad of ['../evil', 'a/b', 'a\\b', '..', '.', 'bad:name', 'bad*name']) {
    assert.throws(() => platformOutputPaths('macos', { mode: 'release', env: { OPENLESS_APP_DIR_NAME: bad } }), /Invalid macOS product name/);
    assert.throws(() => buildMacos({ dryRun: true, env: { ...cleanEnv, OPENLESS_APP_DIR_NAME: bad, CI: 'true' } }), /Invalid macOS product name/);
  }

} finally {
  process.chdir(savedCwd);
  rmSync(sandbox, { recursive: true, force: true });
}

const checkDryRun = captureStdout(() =>
  checkMacos({
    dryRun: true,
    env: cleanEnv,
  }),
);
const esc = (p) => normalize(p).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
assert.match(
  checkDryRun,
  new RegExp(`\\[dry-run\\] \\(cwd=${esc(DESKTOP_ROOT)}\\) cargo build --locked --package openless-desktop --package openless-ui --bin openless --example startup_failure --timings`),
);
assert.match(
  checkDryRun,
  new RegExp(`\\[dry-run\\] \\(cwd=${esc(REPO_ROOT)}\\) cargo test --locked --package openless-desktop --package openless-core`),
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
    `\\[dry-run\\] \\(cwd=${esc(REPO_ROOT)}\\) cargo test --locked --package openless-desktop --package openless-macos --package openless-ui --package openless-desktop-host --package openless-desktop-audio --lib`,
  ),
);
assert.doesNotMatch(checkDryRun, /crates\/openless-desktop-host/);
assert.match(checkDryRun, /--package openless-desktop-host --package openless-desktop-audio --lib [^\n]*--test selection_value_outcome/);

console.log('macos-packaging-contract.test.mjs passed');
