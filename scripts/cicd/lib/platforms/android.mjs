import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { join, relative, resolve } from 'node:path';
import {
  ANDROID_ABI_MATRIX,
  entryForGradleAbi,
  parseAndroidAbis,
} from '../../../../openless-all/android/scripts/android-abi-matrix.mjs';
import {
  ensureSherpaOnnxAndroidLibs,
  SHERPA_ONNX_ANDROID_ABI,
  SHERPA_ONNX_ANDROID_LIBS,
} from '../../../../openless-all/android/scripts/sherpa-onnx-android.mjs';
import {
  ANDROID_ROOT,
  ANDROID_RUST_ROOT,
  APP_ROOT,
  ensureScratchDir,
  resolvePythonCommand,
  resolveTauriCliInvocation,
  runCommand,
  writeGithubOutput,
} from '../context.mjs';
import { buildCargoEnv, resolveAndroidNdkEnv } from '../toolchain.mjs';
import { readAllVersions } from '../version.mjs';

const KNOWN_GRADLE_ABIS = new Set(['arm64-v8a', 'armeabi-v7a', 'x86_64', 'x86']);

function hasAndroidKeystoreSecrets(env = process.env) {
  return [
    'ANDROID_KEYSTORE_BASE64',
    'ANDROID_KEYSTORE_PASSWORD',
    'ANDROID_KEY_ALIAS',
    'ANDROID_KEY_PASSWORD',
  ].every((k) => Boolean(env[k]?.trim()));
}

function resolveGradlew() {
  const gradlew = join(
    ANDROID_ROOT,
    process.platform === 'win32' ? 'gradlew.bat' : 'gradlew',
  );
  if (process.platform !== 'win32' && existsSync(gradlew)) {
    try {
      chmodSync(gradlew, 0o755);
    } catch {
      // ignore if read-only
    }
  }
  return gradlew;
}

function runGradleWithRetry(args, { env, dryRun = false, title = '', maxAttempts = 3 } = {}) {
  const gradlew = resolveGradlew();
  if (dryRun) {
    return runCommand(gradlew, args, { cwd: ANDROID_ROOT, env, dryRun: true, title });
  }
  let lastError;
  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    try {
      return runCommand(gradlew, args, {
        cwd: ANDROID_ROOT,
        env,
        dryRun: false,
        title: attempt === 1 ? title : `${title} (retry ${attempt}/${maxAttempts})`,
      });
    } catch (error) {
      lastError = error;
      if (attempt < maxAttempts) {
        process.stderr.write(
          `[android] Gradle attempt ${attempt}/${maxAttempts} failed (${error.message}); retrying in ${attempt * 10}s...\n`,
        );
        const sleepUntil = Date.now() + attempt * 10_000;
        while (Date.now() < sleepUntil) {
          Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, Math.min(1000, sleepUntil - Date.now()));
        }
      }
    }
  }
  throw lastError;
}

function walkApks(root) {
  const out = [];
  if (!existsSync(root)) return out;
  const stack = [root];
  while (stack.length > 0) {
    const dir = stack.pop();
    for (const name of readdirSync(dir)) {
      const full = join(dir, name);
      const st = statSync(full);
      if (st.isDirectory()) {
        stack.push(full);
      } else if (name.endsWith('.apk')) {
        out.push(full);
      }
    }
  }
  return out.sort();
}

function inspectApkAbis(apkPath, env = process.env) {
  const py = resolvePythonCommand(env);
  const pyCode = [
    'import json, sys, zipfile',
    'with zipfile.ZipFile(sys.argv[1]) as apk:',
    '    bad = apk.testzip()',
    '    if bad is not None: raise ValueError("CRC failure in " + bad)',
    "    print(json.dumps(sorted({n.split('/')[1] for n in apk.namelist() if n.startswith('lib/') and len(n.split('/')) >= 3})))",
  ].join('\n');
  const res = runCommand(py.command, [...py.prefixArgs, '-c', pyCode, apkPath], {
    capture: true,
    env,
  });
  const abis = JSON.parse(res.stdout.trim());
  for (const abi of abis) {
    if (!KNOWN_GRADLE_ABIS.has(abi)) {
      throw new Error(`Unexpected ABI "${abi}" in ${apkPath}`);
    }
  }
  return abis;
}

export function collectSplitApks({
  mode,
  label,
  expectedGradleAbis,
  androidRoot,
  outDir,
  version,
  env = process.env,
}) {
  const searchRoot = androidRoot || join(ANDROID_ROOT, 'app', 'build');
  mkdirSync(outDir, { recursive: true });
  const candidates = walkApks(searchRoot).filter((p) =>
    p.replace(/\\/g, '/').includes('/outputs/'),
  );
  if (candidates.length === 0) {
    const others = walkApks(searchRoot).map((p) => relative(searchRoot, p)).join('\n') || '(none)';
    throw new Error(`No APK found under ${searchRoot}/**/outputs/. Found:\n${others}`);
  }

  const expectedSet = new Set(expectedGradleAbis);
  const collected = new Map();
  for (const apk of candidates) {
    const abis = inspectApkAbis(apk, env);
    if (abis.length !== 1) {
      throw new Error(`Expected single-ABI split APK, got [${abis.join(', ')}] in ${apk}`);
    }
    const abi = abis[0];
    if (!expectedSet.has(abi)) continue;
    if (collected.has(abi)) {
      throw new Error(`Duplicate split APKs for ${abi}: ${collected.get(abi)} and ${apk}`);
    }
    const destName =
      mode === 'release'
        ? `OpenLess_${version}_${abi}.apk`
        : `OpenLess-android-debug-${abi}-${label}.apk`;
    const destPath = join(outDir, destName);
    copyFileSync(apk, destPath);
    collected.set(abi, destPath);
    process.stdout.write(`[android] collected ${abi}: ${destPath}\n`);
  }

  const missing = [...expectedSet].filter((abi) => !collected.has(abi));
  if (missing.length > 0) {
    throw new Error(`Missing split APKs for ABI(s): ${missing.join(', ')}`);
  }

  return collected;
}

export function signAndroidApks(apkPaths, { dryRun = false, env = process.env } = {}) {
  if (!env.TAURI_SIGNING_PRIVATE_KEY) {
    throw new Error('TAURI_SIGNING_PRIVATE_KEY is required to minisign Android APKs.');
  }
  const tauriCli = resolveTauriCliInvocation(APP_ROOT);

  for (const apkPath of apkPaths) {
    const sigPath = `${apkPath}.sig`;
    if (existsSync(sigPath)) continue;
    runCommand(tauriCli.command, [...tauriCli.prefixArgs, 'signer', 'sign', apkPath], {
      cwd: APP_ROOT,
      env,
      dryRun,
      title: `Sign Android APK (${apkPath})`,
    });
    if (!dryRun && !existsSync(sigPath)) {
      throw new Error(`Expected signature file ${sigPath} was not generated.`);
    }
  }
}

export async function buildAndroid({
  abis = 'aarch64',
  mode = 'auto',
  signMode = 'auto',
  outputDir = '',
  label = 'local',
  dryRun = false,
  env = process.env,
} = {}) {
  const entries = parseAndroidAbis(abis, {
    defaultAbis: ['aarch64'],
  });
  const gradleAbis = entries.map((e) => e.gradleAbi);

  const hasKeystore = hasAndroidKeystoreSecrets(env);
  if (signMode === 'release' && !hasKeystore && !dryRun) {
    throw new Error(
      'Android release signing requires ANDROID_KEYSTORE_BASE64, ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS, and ANDROID_KEY_PASSWORD.',
    );
  }

  let gradleMode = mode === 'fast' ? 'release' : mode;
  if (gradleMode === 'auto') {
    gradleMode = hasKeystore ? 'release' : 'debug';
  }
  if (gradleMode === 'release' && !hasKeystore && signMode === 'auto') {
    process.stdout.write(
      '[android] ANDROID_KEYSTORE_* not set; falling back to unsigned debug APK.\n',
    );
    gradleMode = 'debug';
  }
  const useReleaseKeystore =
    hasKeystore && (gradleMode === 'release' || signMode === 'signed-debug');

  const ndkEnv = dryRun ? env : resolveAndroidNdkEnv(env);
  const cargoEnv = buildCargoEnv({
    baseEnv: ndkEnv,
    platform: 'android',
    mode: mode === 'fast' ? 'fast' : gradleMode,
  });

  const cacheRoot =
    cargoEnv.OPENLESS_CACHE_ROOT || ensureScratchDir('openless-android-cache-');
  const stageDir = resolve(ensureScratchDir('openless-android-stage-'));
  const buildRoot = resolve(ensureScratchDir('openless-android-gradle-build-'));
  const keystoreFile = join(stageDir, 'openless-release.keystore');
  const py = dryRun ? { command: 'python3', prefixArgs: [] } : resolvePythonCommand(cargoEnv);

  try {
    const buildEnv = {
      ...cargoEnv,
      OPENLESS_CACHE_ROOT: cacheRoot,
    };

    if (useReleaseKeystore && !dryRun) {
      writeFileSync(keystoreFile, Buffer.from(env.ANDROID_KEYSTORE_BASE64, 'base64'));
      buildEnv.ANDROID_KEYSTORE_PATH = keystoreFile;
    }

    if (!dryRun && gradleAbis.includes(SHERPA_ONNX_ANDROID_ABI)) {
      const sherpaLibDir = await ensureSherpaOnnxAndroidLibs();
      buildEnv.SHERPA_ONNX_LIB_DIR = sherpaLibDir;
      const destDir = join(stageDir, 'jniLibs', SHERPA_ONNX_ANDROID_ABI);
      mkdirSync(destDir, { recursive: true });
      for (const lib of SHERPA_ONNX_ANDROID_LIBS) {
        copyFileSync(join(sherpaLibDir, lib), join(destDir, lib));
      }
    }

    const cargoProfileDir = gradleMode === 'release' ? 'release' : 'debug';
    for (const entry of entries) {
      const cargoArgs = [
        'build',
        '--locked',
        '--manifest-path',
        join(ANDROID_RUST_ROOT, 'Cargo.toml'),
        '--target',
        entry.rustTarget,
        ...(gradleMode === 'release' ? ['--release'] : []),
      ];
      runCommand('cargo', cargoArgs, {
        cwd: ANDROID_ROOT,
        env: buildEnv,
        dryRun,
        title: `Build Android native Rust host (${entry.rustTarget}, ${gradleMode})`,
      });
      if (!dryRun) {
        const builtSo = join(
          ANDROID_RUST_ROOT,
          'target',
          entry.rustTarget,
          cargoProfileDir,
          'libopenless_lib.so',
        );
        const destDir = join(stageDir, 'jniLibs', entry.gradleAbi);
        mkdirSync(destDir, { recursive: true });
        copyFileSync(builtSo, join(destDir, 'libopenless_lib.so'));
      }

      runCommand(
        py.command,
        [
          ...py.prefixArgs,
          join(APP_ROOT, 'scripts', 'build-mobile-rime.py'),
          'android',
          '--abi',
          entry.gradleAbi,
          '--stage',
          '--stage-dir',
          stageDir,
        ],
        {
          cwd: APP_ROOT,
          env: buildEnv,
          dryRun,
          title: `Build & stage Rime native payload (${entry.gradleAbi})`,
        },
      );
    }

    const gradleTask = gradleMode === 'release' ? ':app:assembleRelease' : ':app:assembleDebug';
    const version = readAllVersions().packageJson;
    const finalOutDir = resolve(
      outputDir || join(ANDROID_RUST_ROOT, 'target', 'android-apks', gradleMode),
    );

    const collected = new Map();
    for (const entry of entries) {
      const abiBuildRoot = join(buildRoot, entry.gradleAbi);
      runGradleWithRetry(
        [
          '--project-dir',
          ANDROID_ROOT,
          gradleTask,
          `-PopenlessAbis=${entry.gradleAbi}`,
          `-PopenlessNativeStage=${stageDir}`,
          `-PopenlessBuildRoot=${abiBuildRoot}`,
          '--no-daemon',
        ],
        {
          env: buildEnv,
          dryRun,
          title: `Assemble native Android APK (${entry.gradleAbi}, ${gradleMode})`,
        },
      );
      if (!dryRun) {
        const abiCollected = collectSplitApks({
          mode: gradleMode,
          label,
          expectedGradleAbis: [entry.gradleAbi],
          androidRoot: abiBuildRoot,
          outDir: finalOutDir,
          version,
          env: buildEnv,
        });
        for (const [k, v] of abiCollected) collected.set(k, v);
      }
    }

    if (!dryRun) {
      if (gradleMode === 'release' && buildEnv.TAURI_SIGNING_PRIVATE_KEY) {
        signAndroidApks([...collected.values()], { dryRun, env: buildEnv });
      }
      if (gradleAbis.length === 1) {
        const onlyAbi = gradleAbis[0];
        const entry = entryForGradleAbi(onlyAbi);
        writeGithubOutput(
          {
            apk_path: collected.get(onlyAbi),
            apk_dir: finalOutDir,
            gradle_abi: onlyAbi,
            cli_abi: entry.abi,
            apk_mode: gradleMode,
          },
          env,
        );
      }
    }
    return { outDir: finalOutDir, collected, gradleMode };
  } finally {
    if (!dryRun) {
      rmSync(keystoreFile, { force: true });
      rmSync(stageDir, { recursive: true, force: true });
      rmSync(buildRoot, { recursive: true, force: true });
    }
  }
}

export async function checkAndroid({
  runEmulator = false,
  dryRun = false,
  env = process.env,
} = {}) {
  const ndkEnv = dryRun ? env : resolveAndroidNdkEnv(env);
  const cargoEnv = buildCargoEnv({ baseEnv: ndkEnv, platform: 'android', mode: 'check' });
  if (!dryRun) {
    cargoEnv.SHERPA_ONNX_LIB_DIR = await ensureSherpaOnnxAndroidLibs();
  }

  const manifestPath = join(ANDROID_RUST_ROOT, 'Cargo.toml');
  runCommand('cargo', ['test', '--locked', '--manifest-path', manifestPath], {
    cwd: ANDROID_ROOT,
    env: cargoEnv,
    dryRun,
    title: 'Run Android native Rust host tests',
  });

  runCommand(
    'cargo',
    ['check', '--locked', '--manifest-path', manifestPath, '--target', 'aarch64-linux-android'],
    {
      cwd: ANDROID_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Cargo check Android native Rust host (aarch64-linux-android)',
    },
  );

  runCommand(
    'cargo',
    ['check', '--locked', '--manifest-path', manifestPath, '--target', 'x86_64-linux-android'],
    {
      cwd: ANDROID_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Cargo check Android native Rust host (x86_64-linux-android)',
    },
  );

  const py = dryRun ? { command: 'python3', prefixArgs: [] } : resolvePythonCommand(cargoEnv);
  const cacheRoot =
    cargoEnv.OPENLESS_CACHE_ROOT || ensureScratchDir('openless-android-rime-');
  const stageDir = resolve(join(cacheRoot, 'android-native-stage-x86_64'));
  runCommand(
    py.command,
    [
      ...py.prefixArgs,
      join(APP_ROOT, 'scripts', 'build-mobile-rime.py'),
      'android',
      '--abi',
      'x86_64',
      '--stage',
      '--stage-dir',
      stageDir,
    ],
    {
      cwd: APP_ROOT,
      env: { ...cargoEnv, OPENLESS_CACHE_ROOT: cacheRoot },
      dryRun,
      title: 'Build & stage Rime native libraries (x86_64)',
    },
  );

  const gradleEnv = { ...cargoEnv, OPENLESS_CACHE_ROOT: cacheRoot };
  runGradleWithRetry(
    [
      '--project-dir',
      ANDROID_ROOT,
      ':app:testDebugUnitTest',
      ':app:assembleDebugAndroidTest',
      '-PopenlessAbis=x86_64',
      `-PopenlessNativeStage=${stageDir}`,
      '--no-daemon',
    ],
    {
      env: gradleEnv,
      dryRun,
      title: 'Run Android JVM unit tests & compile instrumentation APK',
    },
  );

  if (runEmulator) {
    runGradleWithRetry(
      [
        '--project-dir',
        ANDROID_ROOT,
        ':app:connectedDebugAndroidTest',
        '-PopenlessAbis=x86_64',
        `-PopenlessNativeStage=${stageDir}`,
        '-x',
        ':app:verifyNativePayload',
        '--no-daemon',
      ],
      {
        env: gradleEnv,
        dryRun,
        title: 'Run Android connected instrumentation tests',
      },
    );
  }
}

export { ANDROID_ABI_MATRIX, parseAndroidAbis };
