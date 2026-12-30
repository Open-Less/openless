import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import {
  IOS_ROOT,
  REPO_ROOT,
  commandExists,
  ensureScratchDir,
  gitSha,
  isCi,
  resolvePythonCommand,
  runCommand,
  writeGithubOutput,
} from '../context.mjs';
import { buildCargoEnv } from '../toolchain.mjs';
import { readVersionState } from '../version.mjs';
import { stageDirectoryIntoPlatform } from '../artifacts.mjs';

export function hasCachedIosRime(target = 'device', iosRoot = IOS_ROOT) {
  return (
    existsSync(join(iosRoot, 'Frameworks', target, 'libOpenLessRime.a')) &&
    existsSync(join(iosRoot, '.vendor', 'librime', 'src', 'rime_api.h')) &&
    existsSync(join(iosRoot, 'Resources', 'Rime', 'build', 'pinyin_simp.table.bin')) &&
    existsSync(join(iosRoot, 'Resources', 'Licenses', 'librime-LICENSE.txt')) &&
    existsSync(join(iosRoot, 'Resources', 'Licenses', 'boost-LICENSE.txt'))
  );
}

export function hasCachedXcodeGen(iosRoot = IOS_ROOT, env = process.env) {
  const localBin = join(iosRoot, '.build-tools', 'XcodeGen', '.build', 'release', 'xcodegen');
  const localPresets = join(iosRoot, '.build-tools', 'XcodeGen', 'SettingPresets', 'base.yml');
  if (existsSync(localBin)) {
    return existsSync(localPresets);
  }
  return commandExists('xcodegen', env);
}

function hasInstalledIosRimeHost() {
  return (
    existsSync(join(IOS_ROOT, '.build/rime-host/install/lib/librime.dylib')) &&
    existsSync(join(IOS_ROOT, '.vendor/librime/src/rime_api.h')) &&
    existsSync(join(IOS_ROOT, 'Resources/Rime/build/pinyin_simp.table.bin'))
  );
}

function ensureCmake({ env, dryRun }) {
  if (dryRun || !commandExists('cmake', env)) {
    runCommand('brew', ['install', 'cmake'], {
      cwd: IOS_ROOT,
      env,
      dryRun,
      title: 'Install CMake via Homebrew if absent',
    });
  }
}

function buildIosRimeHost({ env, dryRun, nativeSourcesReady = false }) {
  if (!nativeSourcesReady) {
    runCommand('bash', ['scripts/bootstrap.sh', '--rime-only'], {
      cwd: IOS_ROOT,
      env,
      dryRun,
      title: 'Prepare pinned librime and Boost sources for host verification',
    });
  }
  runCommand('bash', ['scripts/build-rime.sh', 'host'], {
    cwd: IOS_ROOT,
    env: { ...env, OPENLESS_PREDICTIONS_READY: '1' },
    dryRun,
    title: 'Build Rime host deployer and table assets',
  });
}

function sha256File(filePath) {
  return createHash('sha256').update(readFileSync(filePath)).digest('hex');
}

export function buildIos({
  target = 'device',
  mode = 'release',
  signing = 'unsigned',
  packageIpa = true,
  outputDir = '',
  dryRun = false,
  env = process.env,
} = {}) {
  if (process.platform !== 'darwin' && !dryRun) {
    throw new Error('iOS builds require a macOS host with Xcode.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'ios', mode });
  const py = dryRun ? { command: 'python3', prefixArgs: [] } : resolvePythonCommand(cargoEnv);

  const rimeReady = !dryRun && hasCachedIosRime(target);
  const rimeHostReady = !dryRun && hasInstalledIosRimeHost();
  const xcodegenReady = !dryRun && hasCachedXcodeGen(IOS_ROOT, cargoEnv);
  const nativeSourcesReady = !rimeReady || !xcodegenReady;

  if (!nativeSourcesReady) {
    process.stdout.write(
      `[ios] Reusing cached XcodeGen and prebuilt Rime (${target})\n`,
    );
    runCommand(py.command, [...py.prefixArgs, 'scripts/prepare-core.py'], {
      cwd: IOS_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Prepare isolated iOS mobile Core',
    });
  } else {
    runCommand('bash', ['scripts/bootstrap.sh'], {
      cwd: IOS_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Bootstrap iOS native dependencies (XcodeGen, librime, Boost)',
    });
  }

  runCommand('bash', ['scripts/bootstrap-local-speech.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Prepare local speech xcframeworks',
  });

  runCommand(py.command, [...py.prefixArgs, 'scripts/build-predictions.py'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Build offline prediction lexicon',
  });

  if (!rimeHostReady || !rimeReady) ensureCmake({ env: cargoEnv, dryRun });
  if (!rimeHostReady) buildIosRimeHost({ env: cargoEnv, dryRun, nativeSourcesReady });
  runCommand('bash', ['scripts/test-rime.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Verify Rime composition',
  });
  if (!rimeReady) {
    runCommand('bash', ['scripts/build-rime.sh', target], {
      cwd: IOS_ROOT,
      env: { ...cargoEnv, OPENLESS_PREDICTIONS_READY: '1', OPENLESS_RIME_TABLES_READY: '1' },
      dryRun,
      title: `Build libOpenLessRime.a (${target})`,
    });
  }

  const cachedCore = target === 'device' && env.OPENLESS_IOS_CACHED_DEVICE_CORE === 'true' &&
    existsSync(join(IOS_ROOT, 'Frameworks/device/libOpenLessCore.a')) &&
    existsSync(join(IOS_ROOT, 'Resources/Licenses/Rust/manifest.json'));
  if (cachedCore) {
    process.stdout.write('[ios] Reusing the device Core archive and Rust licenses for matching inputs\n');
  } else {
    runCommand('bash', ['scripts/build-core.sh', target], {
      cwd: IOS_ROOT,
      env: cargoEnv,
      dryRun,
      title: `Build libOpenLessCore.a (${target})`,
    });
    runCommand(py.command, [...py.prefixArgs, 'scripts/collect-rust-licenses.py'], {
      cwd: IOS_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Collect iOS Rust license attributions',
    });
  }

  runCommand(py.command, [...py.prefixArgs, 'scripts/validate-project.py'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Validate iOS Xcode project & deployment floors',
  });

  const xcodeConfig = mode === 'debug' ? 'Debug' : 'Release';
  const ci = isCi(cargoEnv);
  const localDerivedData = join(IOS_ROOT, '.build', 'DerivedData');
  const derivedData =
    cargoEnv.OPENLESS_DERIVED_DATA ||
    (ci ? ensureScratchDir('openless-ios-derived-') : localDerivedData);
  const shouldCleanDerived = !cargoEnv.OPENLESS_DERIVED_DATA && ci;
  if (!cargoEnv.OPENLESS_DERIVED_DATA && !ci) {
    if (!dryRun) mkdirSync(localDerivedData, { recursive: true });
    process.stdout.write(`[ios] Reusing persistent local DerivedData at ${localDerivedData}\n`);
  }

  try {
    runCommand('bash', ['scripts/build.sh', target, xcodeConfig, signing], {
      cwd: IOS_ROOT,
      env: { ...cargoEnv, OPENLESS_DERIVED_DATA: derivedData },
      dryRun,
      title: `Build iOS app (${target}, ${xcodeConfig}, ${signing})`,
    });

    const sdk = target === 'simulator' ? 'iphonesimulator' : 'iphoneos';
    const builtApp = join(derivedData, 'Build', 'Products', `${xcodeConfig}-${sdk}`, 'OpenLess.app');
    const finalOutDir = resolve(outputDir || join(IOS_ROOT, '.build', 'artifacts'));

    if (packageIpa && target === 'device' && signing === 'unsigned') {
      const version = readVersionState().parsed.baseVersion;
      if (!version || !/^\d+\.\d+\.\d+$/.test(version)) {
        throw new Error('Invalid MARKETING_VERSION in the iOS Version.xcconfig.');
      }
      const shortSha = gitSha().slice(0, 8) || 'local';
      const ipaName = `OpenLess_${version}_ios_arm64-${shortSha}-unsigned.ipa`;
      const ipaPath = join(finalOutDir, ipaName);
      if (!dryRun) {
        mkdirSync(finalOutDir, { recursive: true });
        rmSync(ipaPath, { force: true });
      }
      runCommand(py.command, [...py.prefixArgs, 'scripts/package-ipa.py', builtApp, ipaPath], {
        cwd: IOS_ROOT,
        env: cargoEnv,
        dryRun,
        title: `Package & verify unsigned iOS IPA (${ipaName})`,
      });
      const shouldStage = !isCi(env) || env.OPENLESS_STAGE_ARTIFACTS === '1';
      if (!dryRun) {
        const digest = sha256File(ipaPath);
        writeFileSync(join(finalOutDir, 'SHA256SUMS'), `${digest}  ${ipaName}\n`, 'utf8');
        if (shouldStage) stageDirectoryIntoPlatform('ios', finalOutDir, { clean: true });
        writeGithubOutput({ ipa_path: ipaPath, ipa_dir: finalOutDir }, env);
      }
      if (shouldStage) {
        process.stdout.write(`[artifacts] iOS outputs: ${join(REPO_ROOT, 'artifacts', 'ios')}\n`);
      }
      return { outDir: finalOutDir, ipaPath };
    }
    const savedAppPath = join(finalOutDir, 'OpenLess.app');
    const shouldStage = !isCi(env) || env.OPENLESS_STAGE_ARTIFACTS === '1';
    if (!dryRun && shouldCleanDerived && existsSync(builtApp)) {
      mkdirSync(finalOutDir, { recursive: true });
      rmSync(savedAppPath, { recursive: true, force: true });
      cpSync(builtApp, savedAppPath, { recursive: true });
      if (shouldStage) stageDirectoryIntoPlatform('ios', finalOutDir, { clean: true });
      return { outDir: finalOutDir, appPath: savedAppPath };
    }
    if (!dryRun && shouldStage && existsSync(finalOutDir)) {
      stageDirectoryIntoPlatform('ios', finalOutDir, { clean: true });
    }
    return { outDir: finalOutDir, appPath: builtApp };
  } finally {
    if (!dryRun && shouldCleanDerived && existsSync(derivedData)) {
      rmSync(derivedData, { recursive: true, force: true });
    }
  }
}

export function checkIos({ dryRun = false, env = process.env, mode = 'test', skipCoreTests = false } = {}) {
  if (process.platform !== 'darwin' && !dryRun) {
    throw new Error('iOS checks require a macOS host with Xcode.');
  }

  const cargoEnv = buildCargoEnv({ baseEnv: env, platform: 'ios', mode });
  const py = dryRun ? { command: 'python3', prefixArgs: [] } : resolvePythonCommand(cargoEnv);

  runCommand(py.command, [...py.prefixArgs, 'scripts/test-interface-resources.py'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Verify iOS interface localization & resource contracts',
  });

  runCommand(py.command, [...py.prefixArgs, 'apps/ios/scripts/prepare-core.py'], {
    cwd: REPO_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Prepare isolated iOS mobile Core',
  });

  runCommand('bash', ['scripts/bootstrap-local-speech.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Prepare local speech xcframeworks',
  });
  runCommand('bash', ['scripts/check-catalyst-types.sh', '--device'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Type-check the app, keyboard and tests with the iOS device SDK',
  });
  runCommand('swift', ['test', '--package-path', 'apps/ios/Packages/LocalSpeech'], {
    cwd: REPO_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Run LocalSpeech SwiftPM tests',
  });

  // The Darwin probes assert wall-clock deadlines. Keep them independent of the mailbox stress suite.
  runCommand('swift', ['test', '--package-path', 'apps/ios/Packages/OpenLessShared', '--no-parallel'], {
    cwd: REPO_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Run OpenLessShared SwiftPM tests',
  });

  runCommand(
    'cargo',
    [
      'test',
      '--manifest-path',
      'platforms/ios-host/Cargo.toml',
      '--lib',
      '--locked',
      '--timings',
    ],
    {
      cwd: REPO_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run iOS CoreHost Rust unit tests',
    },
  );

  runCommand(
    'cargo',
    [
      'clippy',
      '--manifest-path',
      'platforms/ios-host/Cargo.toml',
      '-p',
      'openless-ios-host',
      '--all-targets',
      '--locked',
      '--',
      '-D',
      'warnings',
    ],
    {
      cwd: REPO_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Lint iOS CoreHost with clippy',
    },
  );

  if (!skipCoreTests) {
    runCommand(
      'cargo',
      [
        'test',
        '--manifest-path',
        'Cargo.toml',
        '-p',
        'openless-core',
        '--lib',
        '--locked',
      ],
      {
        cwd: REPO_ROOT,
        env: cargoEnv,
        dryRun,
        title: 'Run shared openless-core Rust unit tests',
      },
    );

    runCommand(
      'cargo',
      [
        'clippy',
        '--manifest-path',
        'Cargo.toml',
        '-p',
        'openless-core',
        '--all-targets',
        '--locked',
        '--',
        '-D',
        'warnings',
      ],
      {
        cwd: REPO_ROOT,
        env: cargoEnv,
        dryRun,
        title: 'Lint shared openless-core with clippy',
      },
    );
  }

  runCommand(py.command, [...py.prefixArgs, 'scripts/build-predictions.py'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Build iOS prediction lexicon',
  });
  if (dryRun || !hasInstalledIosRimeHost()) {
    ensureCmake({ env: cargoEnv, dryRun });
    buildIosRimeHost({ env: cargoEnv, dryRun });
  }
  runCommand('bash', ['scripts/test-rime.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Test Rime composition',
  });
  runCommand('bash', ['scripts/test-rime-vocabulary.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Test the Rime vocabulary bridge',
  });
  runCommand('bash', ['scripts/test-predictions.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Test iOS prediction engine',
  });
  runCommand('bash', ['scripts/test-audio.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Test iOS native audio pipeline',
  });
  runCommand('bash', ['scripts/test-voice-runtime.sh'], {
    cwd: IOS_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Test native speech event ordering, cancellation and model lifetime',
  });
}
