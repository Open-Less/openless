import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import {
  REPO_ROOT,
  WINDOWS_ROOT,
  DESKTOP_ROOT,
  PACKAGING_ROOT,
  gitSha,
  isCi,
  resolvePythonCommand,
  resolveTauriCliInvocation,
  runCommand,
} from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { parseVersion, readVersionState } from '../version.mjs';
import { requireWindowsInstaller, stageExistingPlatformOutputs, windowsInstallerPaths } from '../artifacts.mjs';
import { ensureNodeModules } from '../installer.mjs';
import { checkNativeExecutable, checkRuntime, desktopCheckEnv, desktopLayout } from './desktop.mjs';

// The Rust sender and the TSF service must agree on every current wire tag.
// The older submit tag is accepted by the receiver only.
export function windowsImeRevision(
  sender = readFileSync(join(WINDOWS_ROOT, 'src/ime_protocol.rs'), 'utf8'),
  service = readFileSync(join(WINDOWS_ROOT, 'ime/src/tsf_session_state.h'), 'utf8'),
) {
  const replies = new Map();
  for (const [, field, hex] of service.matchAll(/^inline constexpr uint32_t k((?:CopyData|Status|MaxSubmit)\w+)\s*=\s*(0x[\da-f]+);/gmi)) {
    if (field === 'CopyDataSubmitLegacy') continue;
    replies.set(field.toUpperCase(), Number(hex));
  }
  let revision;
  for (const [, field, hex] of sender.matchAll(/^pub const IME_((?:COPYDATA|STATUS|MAX_SUBMIT)_\w+): (?:usize|u32)\s*=\s*(0x[\da-f_]+);/gmi)) {
    const key = field.replaceAll('_', '');
    const value = Number(hex.replaceAll('_', ''));
    if (replies.get(key) !== value) throw new Error('Windows IME protocol mismatch for ' + field);
    replies.delete(key);
    if (field === 'STATUS_PROTOCOL_VERSION') revision = value;
  }
  if (!revision || replies.size) throw new Error('Incomplete Windows IME protocol definition');
  return '0x' + revision.toString(16).toUpperCase().padStart(8, '0');
}

const WINDOWS_RESOURCES = {
  'target/native-licenses/LICENSE': 'licenses/LICENSE',
  'target/native-licenses/THIRD-PARTY.txt': 'licenses/THIRD-PARTY.txt',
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
  bundleRoot = DESKTOP_ROOT,
  windowsRoot = WINDOWS_ROOT,
  targetDir = '',
  imeDllX64,
  imeDllX86,
  imeSetupExe,
  version,
} = {}) {
  const confPath = join(bundleRoot, 'tauri.conf.json');
  const conf = JSON.parse(readFileSync(confPath, 'utf8'));
  const parsed = parseVersion(version ?? readVersionState().version);
  const resolvedTarget = targetDir ? resolve(targetDir) : resolve(bundleRoot, 'target');
  const isDefaultTarget = resolvedTarget === resolve(bundleRoot, 'target');
  const resources = isDefaultTarget
    ? WINDOWS_RESOURCES
    : {
        [join(resolvedTarget, 'native-licenses', 'LICENSE')]: 'licenses/LICENSE',
        [join(resolvedTarget, 'native-licenses', 'THIRD-PARTY.txt')]: 'licenses/THIRD-PARTY.txt',
      };

  const overlay = {
    bundle: {
      createUpdaterArtifacts: false,
      resources,
      windows: {
        wix: {
          version: parsed.wixVersion,
        },
      },
    },
  };
  const baseFragments = conf.bundle?.windows?.wix?.fragmentPaths ?? [];
  const fragmentIndex = baseFragments.findIndex(
    (entry) => entry.replace(/\\/g, '/').endsWith('/openless-ime.wxs') || entry === 'openless-ime.wxs',
  );
  const configuredFragment =
    fragmentIndex >= 0 ? resolve(bundleRoot, baseFragments[fragmentIndex]) : '';
  const fragmentSource =
    configuredFragment && existsSync(configuredFragment)
      ? configuredFragment
      : join(windowsRoot, 'wix', 'openless-ime.wxs');

  if (parsed.msiSupported && existsSync(fragmentSource) && imeDllX64 && imeDllX86 && imeSetupExe) {
    let xml = readFileSync(fragmentSource, 'utf8');
    xml = xml.split('$(env.OPENLESS_IME_DLL_X64)').join(escapeXml(imeDllX64));
    xml = xml.split('$(env.OPENLESS_IME_DLL_X86)').join(escapeXml(imeDllX86));
    xml = xml.split('$(env.OPENLESS_IME_SETUP_EXE)').join(escapeXml(imeSetupExe));
    xml = xml.split('{{version}}').join(escapeXml(parsed.version));

    const resolvedRel = isDefaultTarget
      ? 'target/openless-ime.wxs'
      : join(resolvedTarget, 'openless-ime.wxs');
    const resolvedPath = isDefaultTarget ? join(bundleRoot, resolvedRel) : resolvedRel;
    mkdirSync(dirname(resolvedPath), { recursive: true });
    writeFileSync(resolvedPath, xml, 'utf8');

    const nextFragments = baseFragments.map((entry, idx) =>
      idx === fragmentIndex ? resolvedRel : entry,
    );
    overlay.bundle.windows.wix.fragmentPaths =
      nextFragments.length > 0 ? nextFragments : [resolvedRel];
  }

  if (parsed.channel === 'beta' && process.env.OPENLESS_BETA_PACKAGE === '1') {
    overlay.bundle.windows.nsis = { compression: 'zlib' };
  }

  const overlayPath = join(resolvedTarget, 'tauri.native.json');
  mkdirSync(dirname(overlayPath), { recursive: true });
  const content = `${JSON.stringify(overlay, null, 2)}\n`;
  if (!existsSync(overlayPath) || readFileSync(overlayPath, 'utf8') !== content) {
    writeFileSync(overlayPath, content, 'utf8');
  }
  return { overlayPath, parsed };
}

export function buildWindowsImeDlls({
  dryRun = false,
  env = process.env,
  targetDir = desktopLayout('windows', env).targetDir,
} = {}) {
  const imeScript = join(WINDOWS_ROOT, 'scripts', 'windows-ime-build.ps1');
  const imeRoot = join(targetDir, 'windows-ime-msvc');
  const targets = [
    { platform: 'x64', folder: 'x64', key: 'OPENLESS_IME_DLL_X64' },
    { platform: 'Win32', folder: 'x86', key: 'OPENLESS_IME_DLL_X86' },
  ];
  const outputs = {};
  for (const t of targets) {
    const outDir = join(imeRoot, t.folder, 'Release');
    const objDir = join(imeRoot, 'obj', t.folder, 'Release');
    const dllPath = join(outDir, 'OpenLessIme.dll');
    const setupExePath = t.platform === 'x64' ? join(outDir, 'OpenLessImeSetup.exe') : '';
    outputs[t.key] = dllPath;
    if (setupExePath) {
      outputs.OPENLESS_IME_SETUP_EXE = setupExePath;
    }
    if (
      env.OPENLESS_PREBUILT_WINDOWS_IME === '1' &&
      existsSync(dllPath) &&
      (!setupExePath || existsSync(setupExePath))
    ) {
      continue;
    }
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
        cwd: REPO_ROOT,
        env,
        dryRun,
        title: `Build Windows TSF IME (${t.platform})`,
      },
    );
    if (!dryRun && !existsSync(dllPath)) {
      throw new Error(`Expected OpenLessIme.dll at ${dllPath}`);
    }
    if (!dryRun && setupExePath && !existsSync(setupExePath)) {
      throw new Error(`Expected OpenLessImeSetup.exe at ${setupExePath}`);
    }
  }
  return outputs;
}

function repairMsiWithLight({ version, env, dryRun, releaseRoot, targetDir, msiPath }) {
  const wixRoot = join(releaseRoot, 'wix', 'x64');
  const mainObj = join(wixRoot, 'main.wixobj');
  const imeObj = join(wixRoot, 'openless-ime.wixobj');
  const locale = join(wixRoot, 'locale.wxl');
  const msiDir = dirname(msiPath);

  if (dryRun) return msiPath;
  if (existsSync(msiPath)) return msiPath;

  if (!existsSync(mainObj) || !existsSync(locale)) {
    throw new Error(`Cannot repair MSI: missing WiX objects under ${wixRoot}`);
  }

  if (!existsSync(imeObj)) {
    const candle = findTauriWixTool('candle.exe', env);
    const wxsCandidate = existsSync(join(targetDir, 'openless-ime.wxs'))
      ? join(targetDir, 'openless-ime.wxs')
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

function writeWindowsProvenanceAndSymbols({ version, diagnostics, dryRun, env, releaseRoot }) {
  if (dryRun) return;
  const bundleRoot = join(releaseRoot, 'bundle');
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
    protocol_revision: windowsImeRevision(),
    issue_1266_diagnostics: Boolean(diagnostics),
  };
  writeFileSync(
    join(provDir, 'openless-provenance.json'),
    `${JSON.stringify(provenance)}\n`,
    'utf8',
  );

  const exePath = join(releaseRoot, 'openless.exe');
  const pdbPath = join(releaseRoot, 'openless.pdb');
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

export function runWindowsInstallerSmoke({ installers, dryRun = false, env = process.env }) {
  const smokeScript = join(WINDOWS_ROOT, 'scripts', 'windows-ime-install-smoke.ps1');
  // Check the complete selection before the first machine-wide install.
  if (!dryRun) installers.forEach(requireWindowsInstaller);
  for (const { kind, path } of installers) {
    const args = [
      '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', smokeScript,
      '-InstallerPath', path, '-InstallerKind', kind,
    ];
    if (kind === 'nsis') {
      args.push('-InstallerLogPath', join(env.RUNNER_TEMP || env.TEMP || tmpdir(), 'openless-nsis-install.log'));
    }
    runCommand('powershell.exe', args, {
      cwd: WINDOWS_ROOT, env, dryRun,
      title: `Verify Windows ${kind.toUpperCase()} installer and TSF IME registration`,
    });
  }
}

export function buildWindows({
  toolchain = 'msvc',
  mode = 'release',
  bundles = 'all',
  diagnostics = false,
  smoke = false,
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'win32' && !dryRun) {
    throw new Error('Windows builds require a Windows host runner.');
  }

  if (!['msvc', 'gnu'].includes(toolchain)) throw new Error('Unknown Windows toolchain');
  ensureNodeModules({ appRoot: PACKAGING_ROOT, dryRun, env });
  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'windows', mode });
  checkRuntime('windows', cargoEnv, dryRun);
  const target = `x86_64-pc-windows-${toolchain}`;
  const targetDir = desktopLayout('windows', cargoEnv).targetDir;
  const targetArgs = toolchain === 'gnu' ? ['--target', target] : [];
  const profile = mode === 'debug' ? 'debug' : 'release';
  const releaseRoot = join(targetDir, ...(targetArgs.length ? [target] : []), profile);
  const buildEnv = { ...cargoEnv, CARGO_TARGET_DIR: targetDir };
  const compile = { ...buildEnv };
  for (const key of Object.keys(compile)) if (key.startsWith('TAURI_SIGNING_')) delete compile[key];

  runCommand('cargo', [
    'build', '--locked', '--timings', '--bin', 'openless', ...targetArgs,
    ...(mode === 'debug' ? [] : ['--release']),
    ...(diagnostics ? ['--features', 'issue-1266-diagnostics'] : []),
  ], { cwd: DESKTOP_ROOT, env: compile, dryRun, title: 'Build Windows GPUI desktop' });
  runCommand(process.execPath, ['scripts/notices.mjs', join(targetDir, 'native-licenses'), target], {
    cwd: DESKTOP_ROOT, env: compile, dryRun, title: 'Collect locked Windows dependency notices',
  });

  const imeEnv = buildWindowsImeDlls({ dryRun, env: compile, targetDir });
  const { overlayPath, parsed } = dryRun
    ? {
        overlayPath: join(targetDir, 'tauri.native.json'),
        parsed: parseVersion(readVersionState().version),
      }
    : prepareWixOverlay({
        targetDir,
        imeDllX64: imeEnv.OPENLESS_IME_DLL_X64,
        imeDllX86: imeEnv.OPENLESS_IME_DLL_X86,
        imeSetupExe: imeEnv.OPENLESS_IME_SETUP_EXE,
      });
  const targetTriple = targetArgs.length ? target : '';
  const installers = windowsInstallerPaths({ releaseRoot, version: parsed.version, bundles });
  const cli = resolveTauriCliInvocation(PACKAGING_ROOT);
  const sign = buildEnv.TAURI_SIGNING_PRIVATE_KEY || buildEnv.TAURI_SIGNING_PRIVATE_KEY_PATH;
  for (const { kind, path: installerPath } of installers) {
    if (!dryRun) {
      rmSync(installerPath, { force: true });
      rmSync(`${installerPath}.sig`, { force: true });
    }
    runCommand(cli.command, [
      ...cli.prefixArgs, 'bundle', '--ci', '--no-binary-patching', ...targetArgs,
      ...(profile === 'debug' ? ['--debug'] : []),
      '--bundles', kind, '--config', overlayPath,
    ], {
      cwd: DESKTOP_ROOT, env: { ...compile, ...imeEnv }, dryRun,
      allowFailure: kind === 'msi', title: `Package the native Windows ${kind.toUpperCase()} installer`,
    });
    if (kind === 'msi') {
      repairMsiWithLight({
        version: parsed.version,
        targetDir,
        releaseRoot,
        msiPath: installerPath,
        env: { ...compile, ...imeEnv },
        dryRun,
      });
    }
    if (!dryRun) {
      requireWindowsInstaller({ kind, path: installerPath });
      if (sign && profile === 'release' && kind === 'nsis') {
        runCommand(process.execPath, ['scripts/sign-update.mjs', 'windows', 'x86_64', installerPath],
          { cwd: DESKTOP_ROOT, env: buildEnv, title: 'Sign GPUI update' });
      }
    }
  }
  writeWindowsProvenanceAndSymbols({ version: parsed.version, diagnostics, dryRun, env: compile, releaseRoot });
  if (smoke) runWindowsInstallerSmoke({ installers, dryRun, env: compile });
  const shouldStage = !isCi(env) || env.OPENLESS_STAGE_ARTIFACTS === '1';
  if (shouldStage) {
    const staged = dryRun
      ? join(REPO_ROOT, 'artifacts', 'windows')
      : stageExistingPlatformOutputs('windows', {
          mode,
          clean: true,
          env: buildEnv,
          targetTriple,
          version: parsed.version,
          bundles,
        });
    if (!staged) throw new Error('No Windows outputs found for the selected build');
    process.stdout.write(`[artifacts] Windows outputs: ${staged}\n`);
  }
}

export function checkWindows({
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'win32' && !dryRun) {
    throw new Error('Windows checks require a Windows host runner.');
  }

  const cargoEnv = desktopCheckEnv('windows', env);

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
    { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Check Windows build prerequisites' },
  );

  checkNativeExecutable('windows', cargoEnv, dryRun);
  runCommand('cargo', [
    'test', '--locked', '--package', 'openless-desktop', '--package', 'openless-desktop-host',
    '--package', 'openless-desktop-audio', '--lib', '--tests', '--timings',
  ], {
    cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Verify shared Windows host contracts',
  });

  runCommand('cargo', [
    'test', '--locked', '--package', 'openless-desktop', '--package', 'openless-windows', '--lib',
    '--package', 'openless-ui', '--test', 'desktop_documents',
  ], {
    cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Verify Windows platform primitives and the TSF wire protocol',
  });
  runCommand('cargo', [
    'test', '--locked', '--package', 'openless-desktop', '--bin', 'openless', '--', '--test-threads=1',
  ], {
    cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Verify the Windows desktop host on its native target',
  });

  const py = dryRun ? { command: 'python', prefixArgs: [] } : resolvePythonCommand(cargoEnv);

  runCommand(
    py.command,
    [...py.prefixArgs, join(WINDOWS_ROOT, 'scripts', 'test-windows-hang-diagnostics.py')],
    { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Run Windows hang diagnostics tests' },
  );
  runCommand(
    'pwsh',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      join(WINDOWS_ROOT, 'scripts', 'windows-ime-install-smoke.test.ps1'),
    ],
    { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Run Windows installer smoke helper tests' },
  );

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      'vendor/cpal/Cargo.toml',
      '--lib',
      '--test',
      'windows_lifecycle',
    ],
    { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Run Windows audio COM lifecycle tests' },
  );

  const { OPENLESS_IME_SETUP_EXE: setup } = buildWindowsImeDlls({ dryRun, env: cargoEnv });
  const root = join(env.ProgramW6432 || env.ProgramFiles || 'C:\\Program Files', 'OpenLess');
  runCommand(setup, [
    'preflight', root,
    join(root, 'windows-ime', 'x64', 'OpenLessIme-check.dll'),
    join(root, 'windows-ime', 'x86', 'OpenLessIme-check.dll'),
  ], {
    cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Check the machine IME path without registering a service',
  });
}
