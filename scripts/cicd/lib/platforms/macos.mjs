import { existsSync, mkdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import {
  APP_ROOT,
  MACOS_ROOT,
  MACOS_TAURI_ROOT,
  WINDOWS_ROOT,
  detectHostArch,
  ensureScratchDir,
  isCi,
  runCommand,
  writeGithubOutput,
} from '../context.mjs';
import { buildCargoEnv, sanitizeSigningEnv } from '../toolchain.mjs';
import { readAllVersions } from '../version.mjs';
import { ensureFrontendDist, ensureNodeModules, runFrontendChecks } from './frontend.mjs';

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
  runCommand('lipo', [join(appPath, 'Contents', 'MacOS', 'openless-native-capsule'), '-verify_arch', machoArch], {
    dryRun,
    title: `Verify macOS capsule architecture (${machoArch})`,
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
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'darwin' && !dryRun) {
    throw new Error('macOS builds require a macOS host runner.');
  }
  const updaterArch = { x64: 'x86_64', arm64: 'aarch64' }[arch] ?? arch;
  if (!['x86_64', 'aarch64'].includes(updaterArch)) throw new Error(`Unsupported macOS architecture: ${arch}`);
  const crossTarget = updaterArch === detectHostArch() ? '' : `${updaterArch}-apple-darwin`;
  const bundleDir = join(MACOS_TAURI_ROOT, 'target', crossTarget, 'release', 'bundle');

  ensureNodeModules({ appRoot: APP_ROOT, dryRun, env });
  const distState = prebuiltDist
    ? ensureFrontendDist({ appRoot: APP_ROOT, prebuiltDist, dryRun, env })
    : { reusedPrebuilt: false };

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'macos', mode });
  const signing = setupAppleSigningKeychain(cargoEnv, dryRun);

  try {
    const buildEnv = {
      ...signing.env,
      OPENLESS_MACOS_CROSS_TARGET: crossTarget,
      INSTALL: install && !isCi(env) ? '1' : '0',
      ...(distState.reusedPrebuilt ? { OPENLESS_SKIP_BEFORE_BUILD: '1' } : {}),
    };

    runCommand('bash', [join(MACOS_ROOT, 'scripts', 'build-mac.sh')], {
      cwd: MACOS_ROOT,
      env: buildEnv,
      dryRun,
      title: `Build & package macOS (${arch}, mode=${mode})`,
    });

    const macBundleDir = join(bundleDir, 'macos');
    const plainTar = join(macBundleDir, 'OpenLess.app.tar.gz');
    const archTar = join(macBundleDir, `OpenLess_${updaterArch}.app.tar.gz`);
    if (!dryRun && existsSync(plainTar)) {
      renameSync(plainTar, archTar);
      if (existsSync(`${plainTar}.sig`)) {
        renameSync(`${plainTar}.sig`, `${archTar}.sig`);
      }
    }

    if (smoke) {
      const appPath = join(macBundleDir, 'OpenLess.app');
      runMacosBundleSmoke({
        appPath,
        expectedVersion: readAllVersions().macosTauriConf,
        arch: updaterArch,
        dryRun,
      });
    }
    if (!dryRun) writeGithubOutput({ bundle_dir: bundleDir }, env);
  } finally {
    signing.cleanup();
  }
}

export function checkMacos({
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  runFrontend = false,
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'darwin' && !dryRun) {
    throw new Error('macOS checks require a macOS host runner.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'macos', mode: 'test' });
  if (runFrontend) {
    runFrontendChecks({ appRoot: APP_ROOT, prebuiltDist, dryRun, env: cargoEnv });
  } else {
    ensureFrontendDist({ appRoot: APP_ROOT, prebuiltDist, dryRun, env: cargoEnv });
  }

  runCommand('bash', [join(MACOS_ROOT, 'scripts', 'bundle-native-capsule.sh')], {
    cwd: APP_ROOT,
    env: { ...cargoEnv, TAURI_ENV_DEBUG: 'true' },
    dryRun,
    title: 'Stage macOS native capsule for Cargo tests',
  });

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      '../macos/src-tauri/Cargo.toml',
      '--lib',
      '--bins',
      '--tests',
      '--timings',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run macOS Tauri Rust unit & host integration tests',
    },
  );

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      '../macos/src-tauri/Cargo.toml',
      '--lib',
      '--features',
      'issue-1266-diagnostics',
      'issue1266_debug::',
    ],
    {
      cwd: APP_ROOT,
      env: { ...cargoEnv, CARGO_TARGET_DIR: join(MACOS_TAURI_ROOT, 'target') },
      dryRun,
      title: 'Run macOS hang diagnostics tests (issue-1266-diagnostics)',
    },
  );

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '-p',
      'openless-core',
      '--target-dir',
      '../macos/src-tauri/target',
      '--test',
      'prompt_contract',
      '--test',
      'dictation_target_capture',
      '--test',
      'settings_field_updates',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run openless-core integration contracts',
    },
  );

  const selectionScratch = ensureScratchDir('openless-selection-contract-');
  try {
    runCommand(
      'cargo',
      [
        'test',
        '--locked',
        '-p',
        'openless-core',
        '--target-dir',
        '../macos/src-tauri/target',
        '--test',
        'selection_contract',
        '--',
        '--test-threads=1',
      ],
      {
        cwd: APP_ROOT,
        env: { ...cargoEnv, TMPDIR: selectionScratch },
        dryRun,
        title: 'Run isolated selection contract tests',
      },
    );
  } finally {
    if (!dryRun) {
      rmSync(selectionScratch, { recursive: true, force: true });
    }
  }

  runCommand(
    'cargo',
    [
      'test',
      '--locked',
      '--manifest-path',
      'crates/openless-tauri-shared/Cargo.toml',
      '--target-dir',
      '../macos/src-tauri/target',
      '--test',
      'clipboard_delivery',
      '--test',
      'material_delivery',
      '--test',
      'selection_bound_native',
      '--test',
      'selection_direct_delivery',
      '--test',
      'selection_recovery_notice',
      '--',
      '--test-threads=1',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run shared Tauri backend delivery & selection regressions',
    },
  );
}

export function checkCapsule({ dryRun = false, env = process.env } = {}) {
  const isWindows = process.platform === 'win32';
  const cargoEnv = buildCargoEnv({
    baseEnv: env,
    platform: isWindows ? 'windows' : 'macos',
    mode: 'test',
  });
  const nativeManifest = join(
    isWindows ? WINDOWS_ROOT : MACOS_ROOT,
    'native-capsule',
    'Cargo.toml',
  );
  runCommand('cargo', ['build', '--locked', '--manifest-path', nativeManifest], {
    cwd: APP_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Build platform openless-native-capsule',
  });
  runCommand(
    'cargo',
    ['test', '--locked', '-p', 'openless-capsule', '--features', 'ui,host'],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Test openless-capsule (ui,host)',
    },
  );
  runCommand(
    'cargo',
    ['clippy', '--locked', '--manifest-path', nativeManifest, '--', '-D', 'warnings'],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Lint platform openless-native-capsule with clippy',
    },
  );
  runCommand(
    'cargo',
    [
      'clippy',
      '--locked',
      '-p',
      'openless-capsule',
      '--features',
      'ui,host',
      '--',
      '-D',
      'warnings',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Lint shared openless-capsule crate with clippy',
    },
  );
}
