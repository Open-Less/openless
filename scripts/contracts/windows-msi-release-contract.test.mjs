import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DESKTOP_ROOT, PACKAGING_ROOT, REPO_ROOT, WINDOWS_ROOT } from '../cicd/lib/context.mjs';
import { platformOutputPaths } from '../cicd/lib/artifacts.mjs';
import { buildWindows, buildWindowsImeDlls, checkWindows, prepareWixOverlay, windowsImeRevision } from '../cicd/lib/platforms/windows.mjs';

// Exercise both ends of the native protocol. A release cannot report a stale
// revision or succeed if the sender and the installed service drift apart.
const imeSender = readFileSync(join(WINDOWS_ROOT, 'src/ime_protocol.rs'), 'utf8');
const imeService = readFileSync(join(WINDOWS_ROOT, 'ime/src/tsf_session_state.h'), 'utf8');
const revision = windowsImeRevision();
assert.match(revision, /^0x[0-9A-F]{8}$/);
assert.ok(imeService.includes('kStatusProtocolVersion = ' + revision + ';'));
assert.throws(() => windowsImeRevision(imeSender, imeService.replace(revision, '0x00000000')), /mismatch/);
assert.throws(() => windowsImeRevision(imeSender.replace('IME_COPYDATA_CANCEL', 'REMOVED'), imeService), /Incomplete/);
assert.throws(() => windowsImeRevision(imeSender, imeService.replace('0x00100000', '0x00000400')), /mismatch/);
assert.throws(() => windowsImeRevision('', ''), /Incomplete/);

if (process.platform === 'win32') {
  const runtime = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      join(WINDOWS_ROOT, 'scripts', 'windows-ime-install-smoke.test.ps1'),
    ],
    { encoding: 'utf8' },
  );
  assert.equal(runtime.status, 0, runtime.stdout + runtime.stderr);
  console.log(runtime.stdout.trim());
}

// Verify installer tooling locks @tauri-apps/cli 2.x cleanly in packaging/desktop.
const pkg = JSON.parse(readFileSync(join(PACKAGING_ROOT, 'package.json'), 'utf8'));
const lock = JSON.parse(readFileSync(join(PACKAGING_ROOT, 'package-lock.json'), 'utf8'));
assert.match(String(pkg.dependencies?.['@tauri-apps/cli'] ?? ''), /^2\./);
assert.equal(
  lock.packages?.['node_modules/@tauri-apps/cli']?.version,
  pkg.dependencies['@tauri-apps/cli'],
  'packaging/desktop/package-lock.json must lock the exact @tauri-apps/cli version',
);

// Verify WiX schema contract when installer node_modules is materialized.
const schemaPath = join(PACKAGING_ROOT, 'node_modules/@tauri-apps/cli/config.schema.json');
if (existsSync(schemaPath)) {
  const schema = JSON.parse(readFileSync(schemaPath, 'utf8'));
  assert.ok(schema.definitions.WixConfig.properties.version.type.includes('string'));
}

// Verify apps/desktop/tauri.conf.json Windows packaging hooks, WiX fragments, and resources resolve cleanly.
const conf = JSON.parse(readFileSync(join(DESKTOP_ROOT, 'tauri.conf.json'), 'utf8'));
const nsisHooks = resolve(DESKTOP_ROOT, conf.bundle.windows.nsis.installerHooks);
assert.equal(nsisHooks, join(WINDOWS_ROOT, 'nsis', 'openless-ime-hooks.nsh'));
assert.ok(existsSync(nsisHooks), `Missing NSIS installer hooks: ${nsisHooks}`);
const hooks = readFileSync(nsisHooks, 'utf8');
const preinstall = hooks.match(/!macro NSIS_HOOK_PREINSTALL\b([\s\S]*?)!macroend/)?.[1] ?? '';
assert.match(preinstall, /OPENLESS_IME_APPLY preflight[\s\S]*OPENLESS_IME_STAGE_AND_REPLACE/);
assert.match(hooks, /GetTempFileName \$R8 "\$COMMONFILES64"/);
assert.doesNotMatch(hooks, /ExecWait[^\r\n]*?'"\$INSTDIR/);

const wixFragments = (conf.bundle.windows.wix.fragmentPaths ?? []).map((entry) =>
  resolve(DESKTOP_ROOT, entry),
);
const imeWxs = join(WINDOWS_ROOT, 'wix', 'openless-ime.wxs');
assert.ok(wixFragments.includes(imeWxs), `WiX fragmentPaths must resolve to ${imeWxs}`);
for (const fragment of wixFragments) {
  assert.ok(existsSync(fragment), `Missing WiX fragment: ${fragment}`);
}

for (const resourceSource of Object.keys(conf.bundle.resources ?? {})) {
  const resolvedResource = resolve(DESKTOP_ROOT, resourceSource);
  assert.ok(existsSync(resolvedResource), `Missing bundle resource referenced by tauri.conf.json: ${resourceSource}`);
}

// Verify prepareWixOverlay renders a string 4-part WiX version and resolves IME fragments against apps/desktop/tauri.conf.json.
const sandbox = mkdtempSync(join(tmpdir(), 'openless-wix-contract-'));
try {
  copyFileSync(join(DESKTOP_ROOT, 'tauri.conf.json'), join(sandbox, 'tauri.conf.json'));
  const { overlayPath, parsed } = prepareWixOverlay({ bundleRoot: sandbox });
  const overlay = JSON.parse(readFileSync(overlayPath, 'utf8'));
  assert.equal(typeof overlay.bundle.windows.wix.version, 'string');
  assert.equal(overlay.bundle.windows.wix.version, parsed.wixVersion);
  assert.match(overlay.bundle.windows.wix.version, /^\d+\.\d+\.\d+\.0$/);
  assert.equal(overlay.bundle.resources['target/native-licenses/LICENSE'], 'licenses/LICENSE');
  assert.equal(overlay.bundle.resources['target/native-licenses/THIRD-PARTY.txt'], 'licenses/THIRD-PARTY.txt');

  // Verify MSI-supported stable version materializes target/openless-ime.wxs with XML-escaped DLL paths.
  const msiSandbox = mkdtempSync(join(tmpdir(), 'openless-wix-msi-contract-'));
  try {
    copyFileSync(join(DESKTOP_ROOT, 'tauri.conf.json'), join(msiSandbox, 'tauri.conf.json'));
    const dllX64 = 'C:\\Build & Test\\x64\\OpenLessIme.dll';
    const dllX86 = 'C:\\Build & Test\\x86\\OpenLessIme.dll';
    const setupExe = 'C:\\Build & Test\\x64\\OpenLessImeSetup.exe';
    const stable = prepareWixOverlay({
      bundleRoot: msiSandbox,
      imeDllX64: dllX64,
      imeDllX86: dllX86,
      imeSetupExe: setupExe,
      version: '2.0.5',
    });
    const stableOverlay = JSON.parse(readFileSync(stable.overlayPath, 'utf8'));
    assert.equal(stableOverlay.bundle.windows.wix.version, '2.0.5.0');
    assert.deepEqual(stableOverlay.bundle.windows.wix.fragmentPaths, ['target/openless-ime.wxs']);
    const renderedWxs = readFileSync(join(msiSandbox, 'target', 'openless-ime.wxs'), 'utf8');
    assert.match(renderedWxs, /Name="OpenLessIme-2\.0\.5\.dll"/);
    assert.ok(renderedWxs.includes('Source="C:\\Build &amp; Test\\x64\\OpenLessIme.dll"'));
    assert.ok(renderedWxs.includes('Source="C:\\Build &amp; Test\\x86\\OpenLessIme.dll"'));
    assert.ok(renderedWxs.includes('SourceFile="C:\\Build &amp; Test\\x64\\OpenLessImeSetup.exe"'));
    assert.doesNotMatch(renderedWxs, /\$\(env\.OPENLESS_IME_|\{\{version\}\}/);

    // Omitting imeSetupExe must not emit a partially substituted WiX fragment.
    const incompleteTarget = join(msiSandbox, 'incomplete-target');
    prepareWixOverlay({
      bundleRoot: msiSandbox,
      targetDir: incompleteTarget,
      imeDllX64: dllX64,
      imeDllX86: dllX86,
      version: '2.0.5',
    });
    assert.equal(existsSync(join(incompleteTarget, 'openless-ime.wxs')), false);

    // Custom targetDir keeps overlay, rendered WiX fragment, and license paths inside targetDir.
    const customTarget = join(msiSandbox, 'custom-target');
    const custom = prepareWixOverlay({
      bundleRoot: msiSandbox,
      targetDir: customTarget,
      imeDllX64: dllX64,
      imeDllX86: dllX86,
      imeSetupExe: setupExe,
      version: '2.0.5',
    });
    assert.equal(custom.overlayPath, join(customTarget, 'tauri.native.json'));
    const customOverlay = JSON.parse(readFileSync(custom.overlayPath, 'utf8'));
    assert.equal(customOverlay.bundle.resources[join(customTarget, 'native-licenses', 'LICENSE')], 'licenses/LICENSE');
    assert.deepEqual(customOverlay.bundle.windows.wix.fragmentPaths, [join(customTarget, 'openless-ime.wxs')]);
    assert.ok(existsSync(join(customTarget, 'openless-ime.wxs')));
  } finally {
    rmSync(msiSandbox, { recursive: true, force: true });
  }
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

// Verify dry-run Windows build & check pipelines use migrated workspace paths.
function captureDryRun(fn) {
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
  return chunks.join('');
}

const checkPlan = captureDryRun(() => checkWindows({ dryRun: true }));
assert.match(checkPlan, /OpenLessImeSetup\.exe"? preflight /);
assert.match(checkPlan, /test --locked --package openless-windows --lib/);
assert.match(checkPlan, /test --locked --package openless-desktop --bin openless -- --test-threads=1/);
assert.match(checkPlan, /--manifest-path crates\/adapters-desktop\/Cargo\.toml/);
assert.match(checkPlan, /--manifest-path vendor\/cpal\/Cargo\.toml --lib --test windows_lifecycle/);
assert.match(checkPlan, /platforms[\\/]windows[\\/]scripts[\\/]windows-preflight\.ps1/);
assert.match(checkPlan, /platforms[\\/]windows[\\/]scripts[\\/]test-windows-hang-diagnostics\.py/);
assert.match(checkPlan, /platforms[\\/]windows[\\/]scripts[\\/]windows-ime-install-smoke\.test\.ps1/);
assert.match(checkPlan, /platforms[\\/]windows[\\/]scripts[\\/]windows-ime-build\.ps1/);
assert.doesNotMatch(checkPlan, /openless-desktop-host\/Cargo\.toml|\.\.\/\.\.\/vendor\/cpal|openless-all/);

const { CARGO_TARGET_DIR: _ignoredTarget, ...cleanEnv } = process.env;
const gnuBuildPlan = captureDryRun(() => buildWindows({ toolchain: 'gnu', mode: 'release', dryRun: true, env: cleanEnv }));
assert.match(
  gnuBuildPlan,
  /(cwd=.*packaging[\\/]desktop\) npm(\.cmd)? ci|\[installer\] dependencies up to date)/,
);
assert.match(gnuBuildPlan, /cwd=.*apps[\\/]desktop\) cargo build --locked --timings --bin openless --target x86_64-pc-windows-gnu --release/);
assert.match(gnuBuildPlan, /packaging[\\/]desktop[\\/]node_modules[\\/].*tauri/);
assert.match(gnuBuildPlan, /apps[\\/]desktop[\\/]target[\\/]windows-ime-msvc[\\/]x64[\\/]Release/);
assert.match(gnuBuildPlan, /apps[\\/]desktop[\\/]target[\\/]windows-ime-msvc[\\/]x86[\\/]Release/);
assert.doesNotMatch(gnuBuildPlan, /openless-all/);

// Custom CARGO_TARGET_DIR propagates through notices, IME DLLs, Tauri overlay, and GNU artifact staging.
const customWinTarget = resolve('custom-win-target');
const customWinPlan = captureDryRun(() => buildWindows({
  toolchain: 'gnu',
  mode: 'release',
  dryRun: true,
  env: { ...cleanEnv, CARGO_TARGET_DIR: 'custom-win-target', CI: 'true' },
})).replaceAll('\\', '/');
const normWinTarget = customWinTarget.replaceAll('\\', '/');
assert.ok(customWinPlan.includes(`${normWinTarget}/native-licenses`));
assert.ok(customWinPlan.includes(`${normWinTarget}/windows-ime-msvc/x64/Release`));
assert.ok(customWinPlan.includes(`${normWinTarget}/tauri.native.json`));
assert.ok(!customWinPlan.includes('apps/desktop/target/'));
const customWinPaths = platformOutputPaths('windows', {
  mode: 'release',
  env: { CARGO_TARGET_DIR: customWinTarget },
  targetTriple: 'x86_64-pc-windows-gnu',
}).map((p) => p.replaceAll('\\', '/'));
assert.ok(customWinPaths.includes(`${normWinTarget}/x86_64-pc-windows-gnu/release/openless.exe`));
assert.ok(customWinPaths.includes(`${normWinTarget}/windows-ime-msvc/x64/Release/OpenLessIme.dll`));
assert.ok(customWinPaths.every((p) => p.startsWith(`${normWinTarget}/`)));

// Verify Windows PowerShell scripts do not retain pre-migration relative paths.
const windowsScriptsDir = join(WINDOWS_ROOT, 'scripts');
const staleScriptPathPatterns = [
  /\\\.\.\\desktop\b|\.\.\\desktop\b|\.\.\/desktop\b/,
  /\.\.\\\.\.\\app\b|\.\.\/\.\.\/app\b/,
  /\.\.\\\.\.\\desktop\\packaging\b/,
  /\.\.\/windows\/scripts\//,
];
for (const entry of readdirSync(windowsScriptsDir).filter((name) => name.endsWith('.ps1')).sort()) {
  const source = readFileSync(join(windowsScriptsDir, entry), 'utf8');
  for (const pattern of staleScriptPathPatterns) {
    assert.doesNotMatch(
      source,
      pattern,
      `platforms/windows/scripts/${entry} still references a pre-migration path (${pattern})`,
    );
  }
}

// Verify build-windows-ime action caches and PE-verifies both DLLs and OpenLessImeSetup.exe.
const imeAction = readFileSync(join(REPO_ROOT, '.github', 'actions', 'build-windows-ime', 'action.yml'), 'utf8');
assert.match(imeAction, /windows-ime-v2-/);
assert.equal((imeAction.match(/OpenLessImeSetup\.exe/g) ?? []).length >= 3, true);
assert.match(imeAction, /OpenLessImeSetup\.exe'; Machine = 0x8664/);

// Verify prebuilt IME cache reuse requires OpenLessImeSetup.exe on x64 and skips rebuild only when all 3 files exist.
const prebuiltSandbox = mkdtempSync(join(tmpdir(), 'openless-prebuilt-ime-'));
try {
  const x64Dir = join(prebuiltSandbox, 'windows-ime-msvc', 'x64', 'Release');
  const x86Dir = join(prebuiltSandbox, 'windows-ime-msvc', 'x86', 'Release');
  mkdirSync(x64Dir, { recursive: true });
  mkdirSync(x86Dir, { recursive: true });
  writeFileSync(join(x64Dir, 'OpenLessIme.dll'), 'x64-dll');
  writeFileSync(join(x86Dir, 'OpenLessIme.dll'), 'x86-dll');
  const prebuiltMissingPlan = captureDryRun(() =>
    buildWindowsImeDlls({
      dryRun: true,
      targetDir: prebuiltSandbox,
      env: { ...cleanEnv, OPENLESS_PREBUILT_WINDOWS_IME: '1' },
    }),
  );
  assert.match(prebuiltMissingPlan, /-Platform x64/);
  assert.doesNotMatch(prebuiltMissingPlan, /-Platform Win32/);

  writeFileSync(join(x64Dir, 'OpenLessImeSetup.exe'), 'x64-setup');
  let completeOutputs;
  const prebuiltCompletePlan = captureDryRun(() => {
    completeOutputs = buildWindowsImeDlls({
      dryRun: true,
      targetDir: prebuiltSandbox,
      env: { ...cleanEnv, OPENLESS_PREBUILT_WINDOWS_IME: '1' },
    });
  });
  assert.equal(prebuiltCompletePlan.trim(), '');
  assert.equal(completeOutputs.OPENLESS_IME_SETUP_EXE, join(x64Dir, 'OpenLessImeSetup.exe'));
} finally {
  rmSync(prebuiltSandbox, { recursive: true, force: true });
}

assert.ok(existsSync(join(REPO_ROOT, 'crates', 'adapters-desktop', 'Cargo.toml')));
assert.ok(existsSync(join(REPO_ROOT, 'vendor', 'cpal', 'Cargo.toml')));

console.log('windows-msi-release-contract.test.mjs passed');
