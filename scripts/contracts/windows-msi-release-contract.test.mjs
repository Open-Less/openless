import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { DESKTOP_ROOT, PACKAGING_ROOT, REPO_ROOT, WINDOWS_ROOT } from '../cicd/lib/context.mjs';
import {
  listArtifactFiles,
  platformOutputPaths,
  stageExistingPlatformOutputs,
  windowsInstallerPaths,
} from '../cicd/lib/artifacts.mjs';
import {
  buildWindows,
  buildWindowsImeDlls,
  checkWindows,
  prepareWixOverlay,
  runWindowsInstallerSmoke,
  windowsImeRevision,
} from '../cicd/lib/platforms/windows.mjs';
import { readVersionState } from '../cicd/lib/version.mjs';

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
const ownerSection = hooks.match(/Section "-OpenLess machine file owner"([\s\S]*?)SectionEnd/)?.[1] ?? '';
assert.match(ownerSection, /GetCurrentProcess\(\)[\s\S]*OpenProcessToken\(p r0, i 0x0080,/);
assert.match(ownerSection, /S-1-5-32-544[\s\S]*SetTokenInformation\(p r1, i 4, \*p r2, i \$\{NSIS_PTR_SIZE\}\)/);
assert.match(ownerSection, /LocalFree\(p r2\)[\s\S]*CloseHandle\(p r1\)[\s\S]*SetErrorLevel 0x40004\s+Abort/);
assert.doesNotMatch(ownerSection, /SetNamedSecurityInfo|SetFileSecurity|SetSecurityInfo|AdjustTokenPrivileges|SetOutPath/);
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
assert.match(checkPlan, /test --locked --package openless-desktop --package openless-windows --lib/);
assert.match(checkPlan, /test --locked --package openless-desktop --bin openless -- --test-threads=1/);
assert.match(checkPlan, /test --locked --package openless-desktop --package openless-desktop-host --package openless-desktop-audio --lib --tests --timings/);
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
assert.ok(customWinPaths.some((p) => p.endsWith('/bundle/nsis/*.exe')));
assert.ok(customWinPaths.some((p) => p.endsWith('/bundle/msi/*.msi')));
assert.ok(customWinPaths.every((p) => p.startsWith(`${normWinTarget}/`)));

// Verify exact version+format installer selection, mixed historical artifacts, Beta MSI gate, and missing-file failure.
const stagingSandbox = mkdtempSync(join(tmpdir(), 'openless-win-staging-'));
try {
  const targetDir = join(stagingSandbox, "OpenLess 'Target' Dir");
  const artifactsDir = join(stagingSandbox, 'artifacts');
  const releaseDir = join(targetDir, 'release');
  const nsisDir = join(releaseDir, 'bundle', 'nsis');
  const msiDir = join(releaseDir, 'bundle', 'msi');
  const provDir = join(releaseDir, 'bundle', 'provenance');
  const x64ImeDir = join(targetDir, 'windows-ime-msvc', 'x64', 'Release');
  const x86ImeDir = join(targetDir, 'windows-ime-msvc', 'x86', 'Release');
  for (const dir of [nsisDir, msiDir, provDir, x64ImeDir, x86ImeDir]) mkdirSync(dir, { recursive: true });
  const touch = (file, body = 'data') => writeFileSync(file, body, 'utf8');
  touch(join(nsisDir, 'OpenLess_2.0.5_x64-setup.exe'), 'nsis-205');
  touch(join(nsisDir, 'OpenLess_2.0.5_x64-setup.exe.sig'), 'sig-205');
  touch(join(nsisDir, 'OpenLess_2.0.4_x64-setup.exe'), 'nsis-204');
  touch(join(nsisDir, 'OpenLess_2.0.4_x64-setup.exe.sig'), 'sig-204');
  touch(join(nsisDir, 'OpenLess_2.0.6-Beta.1_x64-setup.exe'), 'nsis-beta');
  touch(join(nsisDir, 'OpenLess_2.0.6-1_x64-setup.exe'), 'nsis-num-beta');
  touch(join(nsisDir, 'Other.exe'), 'other');
  touch(join(msiDir, 'OpenLess_2.0.5_x64_en-US.msi'), 'msi-205');
  touch(join(msiDir, 'OpenLess_2.0.5_x64_en-US.msi.sig'), 'msi-sig-205');
  touch(join(msiDir, 'OpenLess_2.0.4_x64_en-US.msi'), 'msi-204');
  touch(join(msiDir, 'OpenLess_2.0.6-Beta.1_x64_en-US.msi'), 'stale-beta-msi');
  touch(join(msiDir, 'OpenLess_2.0.6-1_x64_en-US.msi'), 'stale-num-beta-msi');
  touch(join(provDir, 'openless-provenance.json'), '{}');
  touch(join(releaseDir, 'openless.exe'), 'exe');
  touch(join(releaseDir, 'openless.pdb'), 'pdb');
  touch(join(x64ImeDir, 'OpenLessIme.dll'), 'x64');
  touch(join(x86ImeDir, 'OpenLessIme.dll'), 'x86');

  const env = { ...cleanEnv, CARGO_TARGET_DIR: targetDir };
  const stage = (version, bundles = 'all') => stageExistingPlatformOutputs('windows', {
    mode: 'release', root: artifactsDir, clean: true, env, version, bundles,
  });
  stage('2.0.5');
  assert.deepEqual(listArtifactFiles(artifactsDir), [
    'windows/OpenLess_2.0.5_x64-setup.exe',
    'windows/OpenLess_2.0.5_x64-setup.exe.sig',
    'windows/OpenLess_2.0.5_x64_en-US.msi',
    'windows/OpenLess_2.0.5_x64_en-US.msi.sig',
    'windows/ime/x64/OpenLessIme.dll',
    'windows/ime/x86/OpenLessIme.dll',
    'windows/openless.exe',
    'windows/openless.pdb',
    'windows/provenance/openless-provenance.json',
  ]);
  // Historical unrelated outputs in the source target remain untouched.
  assert.ok(existsSync(join(nsisDir, 'OpenLess_2.0.4_x64-setup.exe')));
  assert.ok(existsSync(join(nsisDir, 'Other.exe')));
  assert.ok(existsSync(join(msiDir, 'OpenLess_2.0.4_x64_en-US.msi')));

  // Beta builds (both text and numeric prerelease) never select stale MSIs or stale signatures.
  for (const betaVersion of ['2.0.6-Beta.1', '2.0.6-1']) {
    stage(betaVersion);
    assert.deepEqual(listArtifactFiles(artifactsDir), [
      `windows/OpenLess_${betaVersion}_x64-setup.exe`,
      'windows/ime/x64/OpenLessIme.dll',
      'windows/ime/x86/OpenLessIme.dll',
      'windows/openless.exe',
      'windows/openless.pdb',
      'windows/provenance/openless-provenance.json',
    ]);
  }

  // NSIS-only selection on stable excludes MSI even when it exists.
  stage('2.0.5', 'nsis');
  assert.ok(listArtifactFiles(artifactsDir).includes('windows/OpenLess_2.0.5_x64-setup.exe'));
  assert.ok(!listArtifactFiles(artifactsDir).some((f) => f.endsWith('.msi')));

  // Missing selected installer throws and does not fall back to older versions or leave stale staged output.
  assert.throws(
    () => stage('2.0.9'),
    /Missing requested NSIS installer: .*OpenLess_2\.0\.9_x64-setup\.exe/,
  );
  assert.deepEqual(listArtifactFiles(artifactsDir), []);

  // Missing MSI fails even when NSIS for the requested version and an older MSI exist.
  rmSync(join(msiDir, 'OpenLess_2.0.5_x64_en-US.msi'));
  assert.throws(
    () => stage('2.0.5'),
    /Missing requested MSI installer: .*OpenLess_2\.0\.5_x64_en-US\.msi/,
  );
  assert.deepEqual(listArtifactFiles(artifactsDir), []);

  // Direct smoke dry-run uses exact argv paths (spaces and single quotes safe) with zero HKLM policy mutation or wildcards.
  const installers = windowsInstallerPaths({ releaseRoot: releaseDir, version: '2.0.5' });
  const stableSmoke = captureDryRun(() => runWindowsInstallerSmoke({ installers, dryRun: true, env }));
  assert.equal((stableSmoke.match(/powershell\.exe -NoProfile -ExecutionPolicy Bypass -File /g) ?? []).length, 2);
  for (const { kind, path } of installers) {
    assert.ok(stableSmoke.includes(`-InstallerPath ${JSON.stringify(path)} -InstallerKind ${kind}`));
  }
  assert.doesNotMatch(stableSmoke, /HKLM:|DisableAutomaticApplicationShutdown|Get-ChildItem|Select-Object -First 1|\*\.exe|\*\.msi/);
  assert.throws(() => runWindowsInstallerSmoke({ installers, env }), /Missing requested MSI installer/);
  assert.throws(
    () => windowsInstallerPaths({ releaseRoot: releaseDir, version: '2.0.6-Beta.1', bundles: 'msi' }),
    /No Windows installer/,
  );
  const currentVersion = readVersionState().version;
  const currentPaths = windowsInstallerPaths({ releaseRoot: releaseDir, version: currentVersion });
  const buildSmokePlan = captureDryRun(() =>
    buildWindows({ toolchain: 'msvc', mode: 'release', smoke: true, dryRun: true, env: { ...env, CI: 'true' } }),
  );
  assert.ok(buildSmokePlan.includes(`-InstallerPath ${JSON.stringify(currentPaths.find(({ kind }) => kind === 'nsis').path)} -InstallerKind nsis`));
  assert.equal(
    buildSmokePlan.includes('-InstallerKind msi'),
    currentPaths.some(({ kind }) => kind === 'msi'),
  );
  assert.doesNotMatch(buildSmokePlan, /HKLM:|DisableAutomaticApplicationShutdown|Get-ChildItem|Select-Object -First 1/);
} finally {
  rmSync(stagingSandbox, { recursive: true, force: true });
}

// Verify windows-ime-install-smoke.ps1 enforces elevation, has no policy mutation, and disables Restart Manager per msiexec call.
const smokeScriptSource = readFileSync(join(WINDOWS_ROOT, 'scripts', 'windows-ime-install-smoke.ps1'), 'utf8');
assert.match(smokeScriptSource, /if \(-not \(Test-IsAdministrator\)\)/);
assert.match(smokeScriptSource, /Assert-OpenLessImeInstalled/);
assert.match(smokeScriptSource, /Assert-OpenLessImeUninstalled/);
assert.doesNotMatch(smokeScriptSource, /HKLM:\\SOFTWARE\\Policies|DisableAutomaticApplicationShutdown/);
const msiexecCalls = smokeScriptSource.match(/Invoke-CheckedProcess -FilePath "msiexec\.exe"[^\r\n]+/g) ?? [];
assert.equal(msiexecCalls.length, 2);
for (const flag of ['/x', '/i']) {
  const call = msiexecCalls.find((line) => line.includes(`"${flag}"`));
  assert.ok(call, `Missing msiexec ${flag} invocation`);
  assert.ok(call.includes('"MSIRESTARTMANAGERCONTROL=Disable"'), `Missing MSIRESTARTMANAGERCONTROL=Disable on ${flag}`);
}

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
