import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { LINUX_ROOT, REPO_ROOT, isCi, runCommand } from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { checkRuntime, desktopLayout, linuxPackageLayout } from './desktop.mjs';
import { readPackageRevision, readVersionState } from '../version.mjs';
import { stageExistingPlatformOutputs } from '../artifacts.mjs';

export function readLinuxPackageVersion() {
  const version = readVersionState().version;
  return `${version.split('+')[0]}-${readPackageRevision()}`;
}

export function buildLinux({
  mode = 'release',
  packageArtifacts = true,
  format = 'all',
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'linux' && !dryRun) {
    throw new Error('Linux builds require a Linux host runner.');
  }
  if (!['all', 'deb', 'rpm'].includes(format)) throw new Error(`Unknown Linux package format: ${format}`);

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'linux', mode });
  const packaging = packageArtifacts && mode !== 'debug';
  const layout = desktopLayout('linux', env);
  const packages = linuxPackageLayout(env);
  cargoEnv.CARGO_TARGET_DIR = packaging ? packages.targetDir : layout.targetDir;
  if (packaging) cargoEnv.OPENLESS_PACKAGE_OUTPUT = packages.outputDir;
  const ciFast = env.OPENLESS_LINUX_CI === '1';
  if (ciFast) {
    // CI packaging validates installers, ELF linkage and payload contents, not
    // runtime performance; keep published release builds fully optimized.
    cargoEnv.CARGO_PROFILE_RELEASE_OPT_LEVEL = '0';
    cargoEnv.CARGO_PROFILE_RELEASE_DEBUG = '0';
  }

  checkRuntime('linux', cargoEnv, dryRun);
  if (!packaging) {
    const { manifest } = layout;
    // Match openless-ui's startup probe in the same Cargo graph for debug CI builds.
    const buildArgs = mode === 'debug'
      ? [
          'build', '--locked', '--manifest-path', manifest,
          '--package', 'openless-linux-desktop', '--package', 'openless-ui',
          '--bin', 'openless', '--example', 'startup_failure',
        ]
      : ['build', '--locked', '--manifest-path', manifest, '--bin', 'openless', '--release'];
    runCommand('cargo', buildArgs, {
      cwd: REPO_ROOT,
      env: cargoEnv,
      dryRun,
      title: `Build Linux GPUI desktop (${mode})`,
    });
  }

  // The RPM always builds its own plugin inside Fedora.
  if (format !== 'rpm' || !packaging) {
    const pluginDir = join(LINUX_ROOT, 'fcitx5-plugin');
    const pluginBuildDir = join(pluginDir, 'build');
    const config = packaging ? ['-DCMAKE_BUILD_TYPE=Release'] : [];
    runCommand('cmake', ['-S', pluginDir, '-B', pluginBuildDir, ...config], {
      cwd: REPO_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Configure Linux Fcitx5 plugin (CMake)',
    });
    runCommand('cmake', ['--build', pluginBuildDir, '--parallel'], {
      cwd: REPO_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Build Linux Fcitx5 plugin',
    });
    runCommand('ctest', ['--test-dir', pluginBuildDir, '--output-on-failure'], {
      cwd: REPO_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run Linux Fcitx5 plugin contract tests',
    });
  }

  if (packaging) {
    const linuxVersion = readLinuxPackageVersion();
    const pkgEnv = {
      ...cargoEnv,
      OPENLESS_LINUX_VERSION: linuxVersion,
    };
    if (mode === 'fast' || ciFast) pkgEnv.OPENLESS_LINUX_FAST = '1';
    if (format !== 'rpm') pkgEnv.OPENLESS_SKIP_FCITX5_PLUGIN = '1';
    runCommand('bash', [join(LINUX_ROOT, 'scripts', 'build-linux-packages.sh'), format], {
      cwd: REPO_ROOT,
      env: pkgEnv,
      dryRun,
      title: `Build and verify Ubuntu deb and Fedora RPM (${linuxVersion})`,
    });
  }
  const shouldStage = !isCi(env) || env.OPENLESS_STAGE_ARTIFACTS === '1';
  if (shouldStage) {
    const staged = dryRun
      ? join(REPO_ROOT, 'artifacts', 'linux')
      : stageExistingPlatformOutputs('linux', { mode, clean: true, env: cargoEnv, format: packaging ? format : 'none' });
    if (!staged) throw new Error('No Linux outputs found for the selected build');
    process.stdout.write(`[artifacts] Linux outputs: ${staged}\n`);
  }
}

export function checkLinux({
  dryRun = false,
  packageArtifacts = true,
  env = process.env,
  contractsOnly = false,
  buildOnly = false,
  mode = 'release',
} = {}) {
  if (process.platform !== 'linux' && !dryRun) {
    throw new Error('Linux checks require a Linux host runner.');
  }
  if (contractsOnly && buildOnly) {
    throw new Error('--contracts-only and --build-only are mutually exclusive.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'linux', mode: 'test' });

  if (!buildOnly) {
    runCommand(
      'cargo',
      ['metadata', '--no-deps', '--locked', '--offline', '--format-version', '1'],
      { cwd: REPO_ROOT, env: cargoEnv, dryRun, capture: true, title: 'Validate root workspace metadata' },
    );
    runCommand(
      'cargo',
      [
        'test', '--locked', '--package', 'openless-desktop-host', '--package', 'openless-desktop-audio',
        '--package', 'openless-linux-native', '--package', 'openless-linux-host',
        '--package', 'openless-linux-runtime', '--all-targets',
      ],
      { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Test the shared desktop host, Linux host and runtime' },
    );
    runCommand(
      'cargo',
      ['clippy', '--locked', '-p', 'openless-linux-host', '--all-targets', '--', '-D', 'warnings'],
      { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Lint Linux host with clippy' },
    );
    runCommand(
      'cargo',
      ['check', '--locked', '-p', 'openless-linux-runtime', '--no-default-features'],
      { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Check Linux runtime without optional features' },
    );
    runCommand(
      'cargo',
      [
        'check',
        '--locked',
        '-p',
        'openless-linux-runtime',
        '--no-default-features',
        '--features',
        'x11-clipboard',
      ],
      { cwd: REPO_ROOT, env: cargoEnv, dryRun, title: 'Check Linux runtime with x11-clipboard only' },
    );
  }

  if (!contractsOnly) {
    buildLinux({
      mode: packageArtifacts ? mode : 'debug',
      packageArtifacts,
      dryRun,
      env: cargoEnv,
    });
  }
}
