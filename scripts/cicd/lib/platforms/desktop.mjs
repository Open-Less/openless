import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { DESKTOP_ROOT, REPO_ROOT, detectHostPlatform, runCommand } from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';

function trimmedPath(value) {
  return typeof value === 'string' && value.trim() ? resolve(value.trim()) : '';
}

export function desktopLayout(platform, env = process.env) {
  if (!['linux', 'windows', 'macos'].includes(platform)) {
    throw new Error('Unsupported local build platform "' + platform + '". Expected macos, windows, linux, or ios.');
  }
  const workspace = platform === 'linux' ? join(DESKTOP_ROOT, 'linux') : DESKTOP_ROOT;
  return {
    workspace,
    manifest: join(workspace, 'Cargo.toml'),
    targetDir: trimmedPath(env.CARGO_TARGET_DIR) || join(workspace, 'target'),
    binaryName: platform === 'windows' ? 'openless.exe' : 'openless',
  };
}

// The native package scripts build from the repository root. Cargo-only
// desktop builds retain their workspace target when no override is supplied.
export function linuxPackageLayout(env = process.env) {
  const targetDir = trimmedPath(env.CARGO_TARGET_DIR) || join(REPO_ROOT, 'target');
  return {
    targetDir,
    outputDir: trimmedPath(env.OPENLESS_PACKAGE_OUTPUT) || join(targetDir, 'linux-host-packages'),
  };
}

export function resolveMacosProductName(env = process.env) {
  const name = env.OPENLESS_APP_DIR_NAME?.trim() || 'OpenLess';
  if (name === '.' || name === '..' || /[\\/\0:*]/.test(name)) {
    throw new Error(`Invalid macOS product name "${name}": must be a single path-safe filename.`);
  }
  return name;
}

export function desktopCheckEnv(platform, env) {
  const result = buildCargoEnv({ baseEnv: env, platform, mode: 'test' });
  result.CARGO_TARGET_DIR = desktopLayout(platform, env).targetDir;
  if (platform === 'macos') result.MACOSX_DEPLOYMENT_TARGET ||= '14.0';
  return result;
}

function lockfileRuntimeIsClean() {
  const lockPath = join(REPO_ROOT, 'Cargo.lock');
  if (!existsSync(lockPath)) return false;
  const lock = readFileSync(lockPath, 'utf8');
  // A clean lockfile containing GPUI proves the locked normal graph is clean
  // without resolving the full dependency tree. Any suspicious or missing
  // package falls back to cargo tree for the exact edge-filtered answer.
  if (!/^name = "gpui"\s*$/m.test(lock)) return false;
  return !/^name = "(?:wry|tauri|webview2-com|webkit2gtk|egui)"\s*$/m.test(lock);
}

export function checkRuntime(platform, env, dryRun) {
  const cwd = desktopLayout(platform, env).workspace;
  if (!dryRun && lockfileRuntimeIsClean()) {
    process.stdout.write('[runtime] Cargo.lock includes GPUI and excludes legacy renderers\n');
    return;
  }
  const tree = runCommand('cargo', ['tree', '--locked', '--edges', 'normal', '--prefix', 'none'], {
    cwd,
    env: { ...env, CARGO_TERM_COLOR: 'never' },
    dryRun,
    capture: true,
    title: 'Verify native desktop dependencies',
  });
  if (dryRun) return;
  if (!/^gpui v/m.test(tree.stdout)) throw new Error('The desktop target must include GPUI.');
  const unexpected = /^(wry|tauri|webview2-com|webkit2gtk|egui) v/m.exec(tree.stdout);
  if (unexpected) throw new Error(`Unexpected desktop runtime dependency: ${unexpected[1]}`);
}

export function checkNativeExecutable(platform, env, dryRun) {
  checkRuntime(platform, env, dryRun);
  const desktopPackage = platform === 'linux' ? 'openless-linux-desktop' : 'openless-desktop';
  // Build the desktop binary and openless-ui's startup probe together so Cargo
  // resolves one feature graph instead of recompiling shared crates in smoke-desktop.
  runCommand(
    'cargo',
    [
      'build',
      '--locked',
      '--package',
      desktopPackage,
      '--package',
      'openless-ui',
      '--bin',
      'openless',
      '--example',
      'startup_failure',
      '--timings',
    ],
    {
      cwd: desktopLayout(platform, env).workspace,
      env,
      dryRun,
      title: `Build the ${platform} GPUI executable`,
    },
  );
}

export function checkCapsule({ dryRun = false, sharedOnly = false, env = process.env } = {}) {
  const platform = detectHostPlatform();
  const cargoEnv = desktopCheckEnv(platform, env);
  if (!sharedOnly) {
    checkRuntime(platform, cargoEnv, dryRun);
    runCommand('cargo', ['check', '--locked', '-p', 'openless-ui', '--lib'], {
      cwd: desktopLayout(platform, env).workspace,
      env: cargoEnv,
      dryRun,
      title: 'Check the in-process GPUI renderer',
    });
  }
  const args = ['--locked', '--package', 'openless-capsule'];
  const options = { cwd: REPO_ROOT, env: cargoEnv, dryRun };
  runCommand('cargo', ['test', ...args], { ...options, title: 'Check the standalone capsule' });
  args.push('--features', 'picker');
  runCommand('cargo', ['test', ...args], { ...options, title: 'Check capsule behavior with the picker' });
  runCommand('cargo', ['clippy', ...args, '--no-deps', '--', '-D', 'warnings'], {
    ...options,
    title: 'Lint the shared capsule library',
  });
}
