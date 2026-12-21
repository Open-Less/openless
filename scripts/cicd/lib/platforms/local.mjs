import { existsSync } from 'node:fs';
import { join, resolve } from 'node:path';
import {
  DESKTOP_ROOT,
  REPO_ROOT,
  detectHostPlatform,
  formatDuration,
  runCommand,
} from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { checkRuntime } from './desktop.mjs';
import { buildIos } from './ios.mjs';

const LOCAL_MODES = new Set(['debug', 'fast', 'release']);
const DESKTOP_PLATFORMS = new Set(['macos', 'windows', 'linux']);

function localWorkspace(platform) {
  if (platform === 'linux') {
    return {
      workspace: join(DESKTOP_ROOT, 'linux'),
      manifest: join(DESKTOP_ROOT, 'linux', 'Cargo.toml'),
      targetDir: join(DESKTOP_ROOT, 'linux', 'target'),
      binaryName: 'openless',
    };
  }
  if (platform === 'macos' || platform === 'windows') {
    return {
      workspace: DESKTOP_ROOT,
      manifest: join(DESKTOP_ROOT, 'Cargo.toml'),
      targetDir: join(DESKTOP_ROOT, 'target'),
      binaryName: platform === 'windows' ? 'openless.exe' : 'openless',
    };
  }
  throw new Error(
    `Unsupported local build platform "${platform}". Expected macos, windows, linux, or ios.`,
  );
}

/**
 * Resolve the fast local desktop build without executing anything.
 * Local builds reuse Cargo's incremental dev profile and skip every packaging
 * step (frontend bundle, Tauri CLI, notices, signing, IME, installers).
 */
export function resolveLocalBuild({
  platform = detectHostPlatform(),
  mode = 'debug',
  env = process.env,
} = {}) {
  if (!LOCAL_MODES.has(mode)) {
    throw new Error(
      `Unsupported local build mode "${mode}". Expected debug, fast, or release.`,
    );
  }
  if (!DESKTOP_PLATFORMS.has(platform)) {
    throw new Error(`Local build resolution requires a desktop platform, got "${platform}".`);
  }

  const workspace = localWorkspace(platform);
  const cargoEnv = buildCargoEnv({
    baseEnv: env,
    platform,
    mode: mode === 'debug' ? 'test' : mode,
  });
  cargoEnv.CARGO_TARGET_DIR = resolve(env.CARGO_TARGET_DIR || workspace.targetDir);

  if (platform === 'macos') {
    cargoEnv.MACOSX_DEPLOYMENT_TARGET ||= '14.0';
  }
  if (mode === 'debug') {
    cargoEnv.CARGO_PROFILE_DEV_DEBUG ??= '0';
    cargoEnv.CARGO_INCREMENTAL ??= '1';
  }

  const bundleId =
    typeof env.OPENLESS_BUNDLE_ID === 'string' ? env.OPENLESS_BUNDLE_ID.trim() : '';
  const appDirName =
    typeof env.OPENLESS_APP_DIR_NAME === 'string' ? env.OPENLESS_APP_DIR_NAME.trim() : '';
  if (Boolean(bundleId) !== Boolean(appDirName)) {
    throw new Error(
      'Set both OPENLESS_BUNDLE_ID and OPENLESS_APP_DIR_NAME (or neither) for a local build.',
    );
  }
  if (!bundleId && !appDirName) {
    // Keep local runs out of the installed app's identity, TCC grants and
    // keychain/credential namespace. Both values must be embedded together.
    cargoEnv.OPENLESS_BUNDLE_ID =
      platform === 'linux' ? 'top.openless.linux.local' : 'com.openless.app.local';
    cargoEnv.OPENLESS_APP_DIR_NAME = 'OpenLess Local';
  }

  const release = mode !== 'debug';
  const profileDir = release ? 'release' : 'debug';
  const binaryPath = join(cargoEnv.CARGO_TARGET_DIR, profileDir, workspace.binaryName);
  const cargoArgs = ['build', '--locked', '--bin', 'openless'];
  if (release) cargoArgs.push('--release');

  // Keep the user's runtime environment; the embedded local identity already
  // isolates data from an installed app. On Linux OPENLESS_DATA_DIR remains
  // available as an explicit override.
  const launchEnv = { ...cargoEnv };

  return {
    platform,
    mode,
    profileDir,
    workspace: workspace.workspace,
    manifest: workspace.manifest,
    targetDir: cargoEnv.CARGO_TARGET_DIR,
    binaryPath,
    cargoArgs,
    env: cargoEnv,
    launchEnv,
  };
}

export function buildLocal({
  platform = detectHostPlatform(),
  mode = 'debug',
  run = false,
  dryRun = false,
  env = process.env,
} = {}) {
  if (platform === 'ios') {
    if (detectHostPlatform() !== 'macos' && !dryRun) {
      throw new Error('iOS local builds require a macOS host with Xcode.');
    }
    if (run) {
      throw new Error(
        '--run is only supported for desktop local builds; open the simulator app from Xcode.',
      );
    }
    process.stdout.write('[local] Fast iOS Simulator build (unsigned, no IPA)\n');
    const result = buildIos({
      target: 'simulator',
      mode: mode === 'debug' ? 'debug' : mode === 'fast' ? 'fast' : 'release',
      signing: 'unsigned',
      packageIpa: false,
      dryRun,
      env,
    });
    if (result?.appPath) {
      process.stdout.write(`[local] iOS Simulator app: ${result.appPath}\n`);
    }
    return result;
  }

  if (!DESKTOP_PLATFORMS.has(platform)) {
    throw new Error(
      `Unsupported local build platform "${platform}". Expected macos, windows, linux, or ios.`,
    );
  }
  const host = detectHostPlatform();
  if (platform !== host && !dryRun) {
    throw new Error(
      `Local ${platform} builds require a matching host (current host: ${host}).`,
    );
  }

  const plan = resolveLocalBuild({ platform, mode, env });
  process.stdout.write(`[local] Fast ${platform} build (${mode}, no packaging or signing)\n`);
  checkRuntime(platform, plan.env, dryRun);
  const result = runCommand('cargo', plan.cargoArgs, {
    cwd: plan.workspace,
    env: plan.env,
    dryRun,
    title: `Build ${platform} desktop (${mode}, local)`,
  });

  const launchPrefix =
    platform === 'linux' && plan.launchEnv.OPENLESS_DATA_DIR
      ? `OPENLESS_DATA_DIR=${JSON.stringify(plan.launchEnv.OPENLESS_DATA_DIR)} `
      : '';
  process.stdout.write(`[local] Binary: ${plan.binaryPath}\n`);
  if (dryRun) {
    process.stdout.write(`[local] Run: ${launchPrefix}${plan.binaryPath}\n`);
  } else {
    process.stdout.write(
      `[local] Built in ${formatDuration(result.durationMs)}; run: ${launchPrefix}${plan.binaryPath}\n`,
    );
  }

  if (run && !dryRun) {
    if (!existsSync(plan.binaryPath)) {
      throw new Error(`Expected local desktop binary at ${plan.binaryPath}`);
    }
    runCommand(plan.binaryPath, [], {
      cwd: REPO_ROOT,
      env: plan.launchEnv,
      title: `Run ${platform} desktop (local)`,
    });
  }

  return { ...plan, durationMs: result.durationMs };
}
