import { existsSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  MACOS_ROOT,
  DESKTOP_ROOT,
  PACKAGING_ROOT,
  REPO_ROOT,
  detectHostArch,
  ensureScratchDir,
  isCi,
  runCommand,
} from '../context.mjs';
import { buildCargoEnv, sanitizeSigningEnv } from '../toolchain.mjs';
import { readVersionState } from '../version.mjs';
import { stageExistingPlatformOutputs } from '../artifacts.mjs';
import { ensureNodeModules } from '../installer.mjs';
import { checkNativeExecutable, checkRuntime, desktopCheckEnv, desktopLayout, resolveMacosProductName } from './desktop.mjs';

export function setupAppleSigningKeychain(env, dryRun) {
  const sanitized = sanitizeSigningEnv(env);
  const certBase64 = sanitized.APPLE_CERTIFICATE || '';
  const certPassword = sanitized.APPLE_CERTIFICATE_PASSWORD || '';
  const childEnv = { ...sanitized };
  delete childEnv.APPLE_CERTIFICATE;
  delete childEnv.APPLE_CERTIFICATE_PASSWORD;

  if (!certBase64 || !certPassword) {
    delete childEnv.APPLE_ID;
    delete childEnv.APPLE_PASSWORD;
    delete childEnv.APPLE_TEAM_ID;
    delete childEnv.APPLE_PROVIDER_SHORT_NAME;
    delete childEnv.APPLE_API_KEY;
    delete childEnv.APPLE_API_ISSUER;
    delete childEnv.APPLE_API_KEY_PATH;
    return {
      env: { ...childEnv, APPLE_SIGNING_IDENTITY: childEnv.APPLE_SIGNING_IDENTITY || '-' },
      cleanup: () => {},
    };
  }

  const scratch = ensureScratchDir('openless-apple-keychain-');
  const certPath = join(scratch, 'certificate.p12');
  const keychainPath = join(scratch, 'openless-build.keychain-db');
  const keychainPassword =
    env.KEYCHAIN_PASSWORD || `${Math.random().toString(36).slice(2)}${Date.now()}`;

  let previousDefaultKeychain = '';
  if (!dryRun) {
    const prev = runCommand('security', ['default-keychain', '-d', 'user'], {
      allowFailure: true,
      capture: true,
    });
    if (prev.status === 0) {
      previousDefaultKeychain = prev.stdout.trim().replace(/^"|"$/g, '');
    }
  }

  const cleanup = () => {
    if (!dryRun) {
      if (previousDefaultKeychain && existsSync(previousDefaultKeychain)) {
        runCommand('security', ['default-keychain', '-d', 'user', '-s', previousDefaultKeychain], {
          allowFailure: true,
          capture: true,
        });
      }
      runCommand('security', ['delete-keychain', keychainPath], {
        allowFailure: true,
        capture: true,
      });
      rmSync(scratch, { recursive: true, force: true });
    }
  };

  try {
    if (!dryRun) {
      writeFileSync(certPath, Buffer.from(certBase64, 'base64'), { mode: 0o600 });
    }
    runCommand('security', ['create-keychain', '-p', keychainPassword, keychainPath], { dryRun });
    runCommand('security', ['default-keychain', '-s', keychainPath], { dryRun });
    runCommand('security', ['unlock-keychain', '-p', keychainPassword, keychainPath], { dryRun });
    runCommand('security', ['set-keychain-settings', '-t', '3600', '-u', keychainPath], { dryRun });
    runCommand(
      'security',
      ['import', certPath, '-k', keychainPath, '-P', certPassword, '-T', '/usr/bin/codesign'],
      { dryRun },
    );
    runCommand(
      'security',
      ['set-key-partition-list', '-S', 'apple-tool:,apple:,codesign:', '-s', '-k', keychainPassword, keychainPath],
      { dryRun },
    );

    let identity = '-';
    if (!dryRun) {
      const found = runCommand(
        'security',
        ['find-identity', '-v', '-p', 'codesigning', keychainPath],
        { capture: true },
      );
      const devIdLine =
        found.stdout
          .split('\n')
          .find((line) => line.includes('Developer ID Application')) ||
        found.stdout
          .split('\n')
          .find((line) => /Apple (Distribution|Development)/.test(line));
      const match = /"([^"]+)"/.exec(devIdLine || '');
      if (!match) {
        throw new Error('Apple certificate imported, but no valid code-signing identity found.');
      }
      identity = match[1];
    }
    return { env: { ...childEnv, APPLE_SIGNING_IDENTITY: identity }, cleanup };
  } catch (err) {
    cleanup();
    throw err;
  }
}

export function runMacosBundleSmoke({ appPath, expectedVersion, arch, dryRun = false }) {
  const machoArch = arch === 'x86_64' ? 'x86_64' : 'arm64';
  const binaryPath = join(appPath, 'Contents', 'MacOS', 'openless');
  const infoPlist = join(appPath, 'Contents', 'Info.plist');

  runCommand('lipo', [binaryPath, '-verify_arch', machoArch], {
    dryRun,
    title: `Verify macOS Mach-O architecture (${machoArch})`,
  });
  runCommand('codesign', ['--verify', '--deep', '--strict', '--verbose=2', appPath], {
    dryRun,
    title: 'Verify macOS bundle signature integrity',
  });
  if (!dryRun) {
    const verOut = runCommand(
      '/usr/libexec/PlistBuddy',
      ['-c', 'Print :CFBundleShortVersionString', infoPlist],
      { capture: true },
    );
    const actualVer = verOut.stdout.trim();
    if (expectedVersion && actualVer !== expectedVersion) {
      throw new Error(
        `macOS Info.plist CFBundleShortVersionString mismatch: expected "${expectedVersion}", got "${actualVer}"`,
      );
    }
    const quarantine = runCommand('xattr', ['-pr', 'com.apple.quarantine', appPath], {
      capture: true,
      allowFailure: true,
    });
    if (quarantine.status === 0 && quarantine.stdout.trim()) {
      throw new Error(`${appPath} still carries com.apple.quarantine extended attribute`);
    }
  }
}

export function buildMacos({
  arch = detectHostArch(),
  mode = 'release',
  install = false,
  smoke = false,
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'darwin' && !dryRun) {
    throw new Error('macOS builds require a macOS host runner.');
  }

  ensureNodeModules({ appRoot: PACKAGING_ROOT, dryRun, env });
  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'macos', mode });
  checkRuntime('macos', cargoEnv, dryRun);
  const signing = setupAppleSigningKeychain(cargoEnv, dryRun);

  try {
    const targetDir = desktopLayout('macos', signing.env).targetDir;
    const product = resolveMacosProductName(signing.env);
    const buildEnv = {
      ...signing.env,
      CARGO_TARGET_DIR: targetDir,
      OPENLESS_APP_DIR_NAME: product,
      INSTALL: install && !isCi(env) ? '1' : '0',
      OPENLESS_BUILD_MODE: mode,
      OPENLESS_TARGET_ARCH: arch === 'x86_64' || arch === 'x64' ? 'x86_64' : 'aarch64',
    };

    runCommand('bash', [join(MACOS_ROOT, 'scripts', 'build-mac.sh')], {
      cwd: MACOS_ROOT,
      env: buildEnv,
      dryRun,
      title: `Build & package macOS (${arch}, mode=${mode})`,
    });

    const profile = mode === 'debug' ? 'debug' : 'release';
    const { version } = readVersionState();
    if (smoke) {
      const updaterArch = buildEnv.OPENLESS_TARGET_ARCH;
      const appPath = join(targetDir, profile, 'bundle', 'macos', `${product}.app`);
      runMacosBundleSmoke({
        appPath,
        expectedVersion: version,
        arch: updaterArch,
        dryRun,
      });
    }

    const shouldStage = !isCi(env) || env.OPENLESS_STAGE_ARTIFACTS === '1';
    if (shouldStage) {
      const staged = dryRun
        ? join(REPO_ROOT, 'artifacts', 'macos')
        : stageExistingPlatformOutputs('macos', { mode, clean: true, env: buildEnv, version });
      if (!dryRun && !staged) {
        throw new Error(`No macOS build outputs found under ${join(targetDir, profile)}`);
      }
      process.stdout.write(`[artifacts] macOS outputs: ${staged}\n`);
    }
  } finally {
    signing.cleanup();
  }
}

export function checkMacos({
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'darwin' && !dryRun) {
    throw new Error('macOS checks require a macOS host runner.');
  }

  const cargoEnv = desktopCheckEnv('macos', env);
  checkNativeExecutable('macos', cargoEnv, dryRun);

  const scratch = dryRun ? '' : ensureScratchDir('openless-selection-contract-');
  try {
    const contracts = ['prompt_contract', 'dictation_target_capture', 'settings_field_updates', 'selection_contract'];
    runCommand('cargo', [
      'test', '--locked', '--package', 'openless-desktop', '--package', 'openless-core',
      ...contracts.flatMap((name) => ['--test', name]),
      '--', '--test-threads=1',
    ], {
      cwd: REPO_ROOT, env: { ...cargoEnv, TMPDIR: scratch }, dryRun,
      title: 'Verify Core settings, selection and dictation contracts',
    });
  } finally {
    if (scratch) rmSync(scratch, { recursive: true, force: true });
  }

  runCommand('cargo', ['test', '--locked', '--bin', 'openless', '--', '--test-threads=1'], {
    cwd: DESKTOP_ROOT, env: cargoEnv, dryRun,
    title: 'Verify macOS desktop binary unit tests',
  });

  const delivery = [
    'clipboard_delivery', 'material_delivery', 'selection_bound_native',
    'selection_direct_delivery', 'selection_recovery_notice', 'selection_value_outcome',
    'vocab_card_anchor', 'desktop_documents', 'overlay_reentrancy',
  ];
  runCommand('cargo', [
    'test', '--locked', '--package', 'openless-desktop', '--package', 'openless-macos', '--package', 'openless-ui', '--package', 'openless-desktop-host',
    '--package', 'openless-desktop-audio', '--lib',
    ...delivery.flatMap((name) => ['--test', name]),
    '--', '--test-threads=1',
  ], {
    cwd: REPO_ROOT, env: cargoEnv, dryRun,
    title: 'Verify host delivery, selection and suggestion positioning',
  });
}
