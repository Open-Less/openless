import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import {
  APP_ROOT,
  REPO_ROOT,
  WINDOWS_ROOT,
  WINDOWS_TAURI_ROOT,
  gitSha,
  resolvePythonCommand,
  resolveTauriCliInvocation,
  runCommand,
} from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { parseVersion } from '../version.mjs';
import { ensureFrontendDist, ensureNodeModules, runFrontendChecks } from './frontend.mjs';

const PROTOCOL_REVISION = '0x4F4C0009';
const WINDOWS_CAPSULE_RESOURCE = {
  '../native-capsule/target/release/openless-native-capsule.exe': 'openless-native-capsule.exe',
};

function escapeXml(value) {
  return String(value)
    .replace(/&/g, '&amp;')
    .replace(/"/g, '&quot;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function findTauriWixTool(toolName, env = process.env) {
  const localAppData = env.LOCALAPPDATA || '';
  const tauriRoot = localAppData ? join(localAppData, 'tauri') : '';
  if (tauriRoot && existsSync(tauriRoot)) {
    const dirs = readdirSync(tauriRoot, { withFileTypes: true })
      .filter((d) => d.isDirectory() && d.name.startsWith('WixTools'))
      .map((d) => d.name)
      .sort()
      .reverse();
    for (const dir of dirs) {
      const candidate = join(tauriRoot, dir, toolName);
      if (existsSync(candidate)) return candidate;
    }
  }
  return toolName;
}

export function prepareWixOverlay({
  tauriRoot = WINDOWS_TAURI_ROOT,
  windowsRoot = WINDOWS_ROOT,
  imeDllX64,
  imeDllX86,
  createUpdaterArtifacts = false,
  skipBeforeBuild = false,
  includeCapsuleResource = true,
} = {}) {
  const confPath = join(tauriRoot, 'tauri.conf.json');
  const conf = JSON.parse(readFileSync(confPath, 'utf8'));
  const parsed = parseVersion(conf.version);

  const overlay = {
    bundle: {
      ...(includeCapsuleResource ? { resources: { ...WINDOWS_CAPSULE_RESOURCE } } : {}),
      windows: {
        wix: {
          version: parsed.wixVersion,
        },
      },
    },
  };
  if (createUpdaterArtifacts) {
    overlay.bundle.createUpdaterArtifacts = true;
  }
  if (skipBeforeBuild) {
    overlay.build = { beforeBuildCommand: '' };
  }

  const baseFragments = conf.bundle?.windows?.wix?.fragmentPaths ?? [];
  const fragmentIndex = baseFragments.findIndex(
    (entry) => entry.replace(/\\/g, '/').endsWith('/openless-ime.wxs') || entry === 'openless-ime.wxs',
  );
  const fragmentSource =
    fragmentIndex >= 0
      ? resolve(tauriRoot, baseFragments[fragmentIndex])
      : join(windowsRoot, 'wix', 'openless-ime.wxs');

  if (parsed.msiSupported && existsSync(fragmentSource) && imeDllX64 && imeDllX86) {
    let xml = readFileSync(fragmentSource, 'utf8');
    xml = xml.split('$(env.OPENLESS_IME_DLL_X64)').join(escapeXml(imeDllX64));
    xml = xml.split('$(env.OPENLESS_IME_DLL_X86)').join(escapeXml(imeDllX86));
    xml = xml.split('{{version}}').join(escapeXml(conf.version));

    const resolvedRel = 'target/openless-ime.wxs';
    const resolvedPath = join(tauriRoot, resolvedRel);
    mkdirSync(dirname(resolvedPath), { recursive: true });
    writeFileSync(resolvedPath, xml, 'utf8');

    const nextFragments = baseFragments.map((entry, idx) =>
      idx === fragmentIndex ? resolvedRel : entry,
    );
    overlay.bundle.windows.wix.fragmentPaths =
      nextFragments.length > 0 ? nextFragments : [resolvedRel];
  }

  const overlayPath = join(tauriRoot, 'tauri.msi-version.json');
  writeFileSync(overlayPath, `${JSON.stringify(overlay, null, 2)}\n`, 'utf8');
  return { overlayPath, parsed };
}

export function buildWindowsImeDlls({ dryRun = false, env = process.env } = {}) {
  const imeScript = join(WINDOWS_ROOT, 'scripts', 'windows-ime-build.ps1');
  const imeRoot = join(WINDOWS_TAURI_ROOT, 'target', 'windows-ime-msvc');
  const targets = [
    { platform: 'x64', folder: 'x64', key: 'OPENLESS_IME_DLL_X64' },
    { platform: 'Win32', folder: 'x86', key: 'OPENLESS_IME_DLL_X86' },
  ];
  const outputs = {};
  for (const t of targets) {
    const outDir = join(imeRoot, t.folder, 'Release');
    const objDir = join(imeRoot, 'obj', t.folder, 'Release');
    const dllPath = join(outDir, 'OpenLessIme.dll');
    outputs[t.key] = dllPath;
    if (env.OPENLESS_PREBUILT_WINDOWS_IME === '1' && existsSync(dllPath)) continue;
    runCommand(
      'pwsh',
      [
        '-NoProfile',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        imeScript,
        '-Configuration',
        'Release',
        '-Platform',
        t.platform,
        '-OutputDirectory',
        outDir,
        '-IntermediateDirectory',
        objDir,
      ],
      {
        cwd: APP_ROOT,
        env,
        dryRun,
        title: `Build Windows TSF IME (${t.platform})`,
      },
    );
    if (!dryRun && !existsSync(dllPath)) {
      throw new Error(`Expected OpenLessIme.dll at ${dllPath}`);
    }
  }
  return outputs;
}

function buildWindowsNativeCapsule({ dryRun = false, env = process.env } = {}) {
  runCommand(
    'cargo',
    [
      'build',
      '--locked',
      '--release',
      '--manifest-path',
      'native-capsule/Cargo.toml',
      '--target-dir',
      'native-capsule/target',
    ],
    {
      cwd: WINDOWS_ROOT,
      env,
      dryRun,
      title: 'Build Windows native capsule helper',
    },
  );
}

function repairMsiWithLight({ version, env, dryRun }) {
  const releaseRoot = join(WINDOWS_TAURI_ROOT, 'target', 'release');
  const wixRoot = join(releaseRoot, 'wix', 'x64');
  const mainObj = join(wixRoot, 'main.wixobj');
  const imeObj = join(wixRoot, 'openless-ime.wixobj');
  const locale = join(wixRoot, 'locale.wxl');
  const msiDir = join(releaseRoot, 'bundle', 'msi');
  const msiPath = join(msiDir, `OpenLess_${version}_x64_en-US.msi`);

  if (dryRun) return msiPath;
  if (existsSync(msiPath)) return msiPath;

  if (!existsSync(mainObj) || !existsSync(locale)) {
    throw new Error(`Cannot repair MSI: missing WiX objects under ${wixRoot}`);
  }

  if (!existsSync(imeObj)) {
    const candle = findTauriWixTool('candle.exe', env);
    const wxsCandidate = existsSync(join(WINDOWS_TAURI_ROOT, 'target', 'openless-ime.wxs'))
      ? join(WINDOWS_TAURI_ROOT, 'target', 'openless-ime.wxs')
      : join(WINDOWS_ROOT, 'wix', 'openless-ime.wxs');
    const renderedWxs = join(wixRoot, 'openless-ime.rendered.wxs');
    const content = readFileSync(wxsCandidate, 'utf8').replaceAll('{{version}}', version);
    writeFileSync(renderedWxs, content, 'utf8');
    runCommand(
      candle,
      ['-nologo', '-arch', 'x64', '-ext', 'WixUIExtension', '-ext', 'WixUtilExtension', '-out', imeObj, renderedWxs],
      { cwd: WINDOWS_ROOT, env, title: 'Compile WiX IME fragment (candle.exe)' },
    );
  }

  mkdirSync(msiDir, { recursive: true });
  const light = findTauriWixTool('light.exe', env);
  runCommand(
    light,
    [
      '-nologo',
      '-sice:ICE80',
      '-ext',
      'WixUIExtension',
      '-ext',
      'WixUtilExtension',
      '-loc',
      locale,
      '-out',
      msiPath,
      mainObj,
      imeObj,
    ],
    { cwd: WINDOWS_ROOT, env, title: 'Link Windows MSI with ICE80 suppression (light.exe)' },
  );

  if (!existsSync(msiPath)) {
    throw new Error(`MSI relink finished but ${msiPath} was not created.`);
  }
  return msiPath;
}

function writeWindowsProvenanceAndSymbols({ version, diagnostics, dryRun, env }) {
  if (dryRun) return;
  const bundleRoot = join(WINDOWS_TAURI_ROOT, 'target', 'release', 'bundle');
  const provDir = join(bundleRoot, 'provenance');
  mkdirSync(provDir, { recursive: true });

  const sourceSha = env.OPENLESS_BUILD_ID || gitSha();
  const provenance = {
    schema: 'openless.artifact-provenance.v1',
    source_sha: sourceSha,
    workflow_sha: env.GITHUB_WORKFLOW_SHA || sourceSha,
    run_id: env.GITHUB_RUN_ID || 'local',
    ref: env.GITHUB_REF || 'local',
    app_version: version,
    platform: 'windows',
    protocol_revision: PROTOCOL_REVISION,
    issue_1266_diagnostics: Boolean(diagnostics),
  };
  writeFileSync(
    join(provDir, 'openless-provenance.json'),
    `${JSON.stringify(provenance)}\n`,
    'utf8',
  );

  const exePath = join(WINDOWS_TAURI_ROOT, 'target', 'release', 'openless.exe');
  const pdbPath = join(WINDOWS_TAURI_ROOT, 'target', 'release', 'openless.pdb');
  if (existsSync(exePath) && existsSync(pdbPath)) {
    const py = resolvePythonCommand(env);
    const symbolScript = join(
      REPO_ROOT,
      'scripts',
      'cicd',
      'lib',
      'acceptance',
      'windows-symbol-pair.py',
    );
    const runUrl =
      env.GITHUB_SERVER_URL && env.GITHUB_REPOSITORY && env.GITHUB_RUN_ID
        ? `${env.GITHUB_SERVER_URL}/${env.GITHUB_REPOSITORY}/actions/runs/${env.GITHUB_RUN_ID}`
        : 'local';
    runCommand(
      py.command,
      [
        ...py.prefixArgs,
        symbolScript,
        exePath,
        pdbPath,
        join(provDir, 'openless-symbol-pair.json'),
        '--revision',
        sourceSha || 'unknown',
        '--run-url',
        runUrl,
      ],
      { cwd: REPO_ROOT, env, title: 'Verify Windows EXE/PDB debug identity pair' },
    );
  }
}

export function runWindowsInstallerSmoke({ includeMsi = true, dryRun = false, env = process.env } = {}) {
  const smokeScript = join(WINDOWS_ROOT, 'scripts', 'windows-ime-install-smoke.ps1');
  const pwshCmd = `
$ErrorActionPreference = 'Stop'
$smokeScript = '${smokeScript.replace(/'/g, "''")}'
$policy = 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Installer'
$policyName = 'DisableAutomaticApplicationShutdown'
$previous = (Get-ItemProperty -LiteralPath $policy -Name $policyName -ErrorAction SilentlyContinue).$policyName
try {
  New-Item -Path $policy -Force | Out-Null
  New-ItemProperty -LiteralPath $policy -Name $policyName -PropertyType DWord -Value 1 -Force | Out-Null
  $nsis = Get-ChildItem "src-tauri\\target\\release\\bundle\\nsis\\*.exe" -ErrorAction Stop | Select-Object -First 1
  if (-not $nsis) { throw "NSIS installer not found." }
  $nsisLog = Join-Path ($env:RUNNER_TEMP ?? $env:TEMP) 'openless-nsis-install.log'
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File $smokeScript -InstallerPath $nsis.FullName -InstallerKind nsis -InstallerLogPath $nsisLog
  if ($LASTEXITCODE -ne 0) { throw "NSIS installer smoke failed with exit $LASTEXITCODE" }
  if ('${includeMsi ? '1' : '0'}' -eq '1') {
    $msi = Get-ChildItem "src-tauri\\target\\release\\bundle\\msi\\*.msi" -ErrorAction Stop | Select-Object -First 1
    if (-not $msi) { throw "MSI installer not found." }
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File $smokeScript -InstallerPath $msi.FullName -InstallerKind msi
    if ($LASTEXITCODE -ne 0) { throw "MSI installer smoke failed with exit $LASTEXITCODE" }
  }
} finally {
  if ($null -ne $previous) {
    New-ItemProperty -LiteralPath $policy -Name $policyName -PropertyType DWord -Value $previous -Force | Out-Null
  } else {
    Remove-ItemProperty -LiteralPath $policy -Name $policyName -ErrorAction SilentlyContinue
  }
}
`;
  runCommand('pwsh', ['-NoProfile', '-Command', pwshCmd], {
    cwd: WINDOWS_ROOT,
    env,
    dryRun,
    title: 'Verify Windows NSIS/MSI installers & TSF IME registration',
  });
}

export function buildWindows({
  toolchain = 'msvc',
  mode = 'release',
  bundles = 'all',
  diagnostics = false,
  smoke = false,
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'win32' && !dryRun) {
    throw new Error('Windows builds require a Windows host runner.');
  }

  if (toolchain === 'gnu') {
    runCommand(
      'pwsh',
      [
        '-NoProfile',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        join(WINDOWS_ROOT, 'scripts', 'windows-build-gnu.ps1'),
      ],
      { cwd: WINDOWS_ROOT, env, dryRun, title: 'Build Windows package (GNU toolchain)' },
    );
    return;
  }

  ensureNodeModules({ appRoot: APP_ROOT, dryRun, env });
  const distState = ensureFrontendDist({ appRoot: APP_ROOT, prebuiltDist, dryRun, env });

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'windows', mode });
  if (cargoEnv.OPENLESS_PREBUILT_CAPSULE !== 'x86_64-pc-windows-msvc') {
    buildWindowsNativeCapsule({ dryRun, env: cargoEnv });
  }
  const imeEnv = buildWindowsImeDlls({ dryRun, env: cargoEnv });
  const buildEnv = { ...cargoEnv, ...imeEnv };

  const hasSigningKey = Boolean(buildEnv.TAURI_SIGNING_PRIVATE_KEY);
  const parsed = parseVersion(JSON.parse(readFileSync(join(WINDOWS_TAURI_ROOT, 'tauri.conf.json'), 'utf8')).version);

  const tauriCli = resolveTauriCliInvocation(APP_ROOT);
  const featureArgs = diagnostics ? ['--features', 'issue-1266-diagnostics'] : [];
  const wantNsis = bundles === 'all' || bundles.includes('nsis');
  const wantMsi =
    (bundles === 'all' || bundles.includes('msi')) &&
    parsed.msiSupported &&
    parsed.channel !== 'beta';

  if (wantNsis) {
    const nsisOverlayPath = join(WINDOWS_TAURI_ROOT, 'target', 'tauri.nsis-override.json');
    const nsisOverlay = {
      ...(distState.distDir ? { build: { beforeBuildCommand: '' } } : {}),
      bundle: {
        resources: { ...WINDOWS_CAPSULE_RESOURCE },
        ...(parsed.channel === 'beta' && buildEnv.OPENLESS_BETA_PACKAGE === '1'
          ? { windows: { nsis: { compression: 'zlib' } } } : {}),
        ...(hasSigningKey ? { createUpdaterArtifacts: true } : {}),
      },
    };
    if (!dryRun) {
      mkdirSync(dirname(nsisOverlayPath), { recursive: true });
      const content = `${JSON.stringify(nsisOverlay, null, 2)}\n`;
      if (!existsSync(nsisOverlayPath) || readFileSync(nsisOverlayPath, 'utf8') !== content) {
        writeFileSync(nsisOverlayPath, content, 'utf8');
      }
    }
    runCommand(
      tauriCli.command,
      [
        ...tauriCli.prefixArgs,
        'build',
        '--ci',
        ...featureArgs,
        '--bundles',
        'nsis',
        '--config',
        nsisOverlayPath,
        '--',
        '--locked',
        '--timings',
      ],
      {
        cwd: WINDOWS_ROOT,
        env: buildEnv,
        dryRun,
        title: `Build Windows NSIS installer (mode=${mode})`,
      },
    );
  }

  if (wantMsi) {
    const overlayPath = dryRun ? join(WINDOWS_TAURI_ROOT, 'tauri.msi-version.json') : prepareWixOverlay({
      imeDllX64: imeEnv.OPENLESS_IME_DLL_X64,
      imeDllX86: imeEnv.OPENLESS_IME_DLL_X86,
      createUpdaterArtifacts: hasSigningKey,
      skipBeforeBuild: true,
    }).overlayPath;
    if (!wantNsis) {
      runCommand(
        tauriCli.command,
        [
          ...tauriCli.prefixArgs,
          'build',
          '--ci',
          ...featureArgs,
          '--bundles',
          'msi',
          '--config',
          overlayPath,
          '--',
          '--locked',
          '--timings',
        ],
        {
          cwd: WINDOWS_ROOT,
          env: buildEnv,
          dryRun,
          allowFailure: true,
          title: 'Build Windows MSI installer',
        },
      );
    } else {
      runCommand(
        tauriCli.command,
        [...tauriCli.prefixArgs, 'bundle', ...featureArgs, '--bundles', 'msi', '--config', overlayPath],
        {
          cwd: WINDOWS_ROOT,
          env: buildEnv,
          dryRun,
          allowFailure: true,
          title: 'Bundle Windows MSI from compiled binary',
        },
      );
    }
    repairMsiWithLight({ version: parsed.version, env: buildEnv, dryRun });
  }

  writeWindowsProvenanceAndSymbols({
    version: parsed.version,
    diagnostics,
    dryRun,
    env: buildEnv,
  });

  if (smoke) {
    runWindowsInstallerSmoke({ includeMsi: wantMsi, dryRun, env: buildEnv });
  }
}

export function checkWindows({
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  runPlatformContracts = true,
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'win32' && !dryRun) {
    throw new Error('Windows checks require a Windows host runner.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'windows', mode: 'test' });
  const targetDir = join(WINDOWS_TAURI_ROOT, 'target');

  runCommand(
    'pwsh',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      join(WINDOWS_ROOT, 'scripts', 'windows-preflight.ps1'),
      '-Toolchain',
      'msvc',
    ],
    { cwd: APP_ROOT, env: cargoEnv, dryRun, title: 'Check Windows build prerequisites' },
  );

  if (runPlatformContracts) {
    runFrontendChecks({
      appRoot: APP_ROOT,
      platformOnly: 'windows',
      prebuiltDist,
      dryRun,
      env: cargoEnv,
    });
  } else {
    ensureFrontendDist({ appRoot: APP_ROOT, prebuiltDist, dryRun, env: cargoEnv });
  }

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      '../windows/src-tauri/Cargo.toml',
      '--lib',
      '--bins',
      '--tests',
      '--no-run',
      '--timings',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Compile Windows Tauri backend unit & host integration tests',
    },
  );

  runCommand(
    'cargo',
    [
      'build',
      '--locked',
      '--manifest-path',
      '../windows/src-tauri/Cargo.toml',
      '--profile',
      'test',
      '--lib',
      '--bins',
      '--features',
      'issue-1266-diagnostics',
      '--timings',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Compile Windows hang diagnostics feature configuration',
    },
  );

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      'crates/openless-tauri-shared/Cargo.toml',
      '--target-dir',
      '../windows/src-tauri/target',
      '--timings',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run shared Windows Tauri backend contract tests',
    },
  );

  const py = dryRun ? { command: 'python', prefixArgs: [] } : resolvePythonCommand(cargoEnv);
  const pyEnv = { ...cargoEnv, CARGO_TARGET_DIR: targetDir };

  runCommand(
    py.command,
    [...py.prefixArgs, join(WINDOWS_ROOT, 'scripts', 'test-windows-hang-diagnostics.py')],
    { cwd: APP_ROOT, env: pyEnv, dryRun, title: 'Run Windows hang diagnostics tests' },
  );
  runCommand(
    py.command,
    [...py.prefixArgs, join(WINDOWS_ROOT, 'scripts', 'test-windows-runtime-target.py'), '--runtime'],
    { cwd: APP_ROOT, env: pyEnv, dryRun, title: 'Run Windows runtime target ownership tests' },
  );
  runCommand(
    py.command,
    [...py.prefixArgs, join(APP_ROOT, 'scripts', 'test-recorder-module.py')],
    { cwd: APP_ROOT, env: pyEnv, dryRun, title: 'Run Windows native recorder module tests' },
  );

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      'vendor/cpal/Cargo.toml',
      '--target-dir',
      '../windows/src-tauri/target',
      '--lib',
      '--test',
      'windows_lifecycle',
    ],
    { cwd: APP_ROOT, env: cargoEnv, dryRun, title: 'Run Windows audio COM lifecycle tests' },
  );

  buildWindowsImeDlls({ dryRun, env: cargoEnv });
}
