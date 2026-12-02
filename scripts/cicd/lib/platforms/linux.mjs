import { join } from 'node:path';
import { APP_ROOT, LINUX_ROOT, runCommand } from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { readAllVersions, readPackageRevision } from '../version.mjs';

export function buildLinux({
  mode = 'release',
  packageArtifacts = true,
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'linux' && !dryRun) {
    throw new Error('Linux builds require a Linux host runner.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'linux', mode });

  runCommand(
    'cargo',
    ['build', '--locked', ...(mode === 'debug' ? [] : ['--release']), '-p', 'openless-linux-egui'],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: `Build openless-linux-egui (${mode})`,
    },
  );

  const pluginDir = join(LINUX_ROOT, 'fcitx5-plugin');
  const pluginBuildDir = join(pluginDir, 'build');
  runCommand('cmake', ['-S', pluginDir, '-B', pluginBuildDir], {
    cwd: APP_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Configure Linux Fcitx5 plugin (CMake)',
  });
  runCommand('cmake', ['--build', pluginBuildDir, '--parallel'], {
    cwd: APP_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Build Linux Fcitx5 plugin',
  });
  runCommand('ctest', ['--test-dir', pluginBuildDir, '--output-on-failure'], {
    cwd: APP_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Run Linux Fcitx5 plugin contract tests',
  });

  if (packageArtifacts && mode !== 'debug') {
    const appVersion = readAllVersions().packageJson;
    const revision = readPackageRevision();
    const linuxVersion = `${appVersion.split('+')[0]}-${revision}`;
    const pkgEnv = {
      ...cargoEnv,
      OPENLESS_LINUX_VERSION: linuxVersion,
    };
    runCommand('bash', [join(LINUX_ROOT, 'scripts', 'package-linux-egui.sh')], {
      cwd: APP_ROOT,
      env: pkgEnv,
      dryRun,
      title: `Package Linux .deb and .rpm (${linuxVersion})`,
    });
    runCommand('bash', [join(LINUX_ROOT, 'scripts', 'verify-linux-egui-packages.sh')], {
      cwd: APP_ROOT,
      env: pkgEnv,
      dryRun,
      title: 'Verify Linux .deb and .rpm packages',
    });
  }
}

export function checkLinux({ dryRun = false, env = process.env } = {}) {
  if (process.platform !== 'linux' && !dryRun) {
    throw new Error('Linux checks require a Linux host runner.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'linux', mode: 'test' });

  runCommand(
    'cargo',
    ['metadata', '--no-deps', '--locked', '--offline', '--format-version', '1', '--manifest-path', 'Cargo.toml'],
    { cwd: APP_ROOT, env: cargoEnv, dryRun, capture: true, title: 'Validate app workspace metadata' },
  );
  runCommand(
    'cargo',
    ['test', '--locked', '-p', 'openless-linux-egui'],
    { cwd: APP_ROOT, env: cargoEnv, dryRun, title: 'Run openless-linux-egui unit tests' },
  );
  runCommand(
    'cargo',
    ['clippy', '--locked', '-p', 'openless-linux-egui', '--all-targets', '--', '-D', 'warnings'],
    { cwd: APP_ROOT, env: cargoEnv, dryRun, title: 'Lint openless-linux-egui with clippy' },
  );

  buildLinux({ mode: 'release', packageArtifacts: true, dryRun, env: cargoEnv });
}
