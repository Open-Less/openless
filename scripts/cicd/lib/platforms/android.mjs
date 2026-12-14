import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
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
  prepareLocalAsrLibs,
  stageMobileRime,
} from '../../../../openless-all/android/scripts/run-android-tauri-build.mjs';
import { ensureSherpaOnnxAndroidLibs } from '../../../../openless-all/android/scripts/sherpa-onnx-android.mjs';
import {
  ANDROID_ROOT,
  APP_ROOT,
  REPO_ROOT,
  TAURI_ROOT,
  ensureScratchDir,
  resolvePythonCommand,
  resolveTauriCliInvocation,
  runCommand,
  writeGithubOutput,
} from '../context.mjs';
import { buildCargoEnv, resolveAndroidNdkEnv } from '../toolchain.mjs';
import { readAllVersions } from '../version.mjs';
import { ensureFrontendDist, ensureNodeModules } from './frontend.mjs';
import { runAndroidGradle } from './android-gradle.mjs';

const KNOWN_GRADLE_ABIS = new Set(['arm64-v8a', 'armeabi-v7a', 'x86_64', 'x86']);

function hasAndroidKeystoreSecrets(env = process.env) {
  return [
    'ANDROID_KEYSTORE_BASE64',
    'ANDROID_KEYSTORE_PASSWORD',
    'ANDROID_KEY_ALIAS',
    'ANDROID_KEY_PASSWORD',
  ].every((k) => Boolean(env[k]?.trim()));
}

export function prepareAndroidProject({
  includeUpdaterManifest = true,
  dryRun = false,
  env = process.env,
} = {}) {
  const genGradle = join(TAURI_ROOT, 'gen', 'android', 'app', 'build.gradle.kts');
  if (!existsSync(genGradle)) {
    const npmCmd = process.platform === 'win32' ? 'npm.cmd' : 'npm';
    runCommand(npmCmd, ['run', 'tauri', '--', 'android', 'init', '--ci'], {
      cwd: APP_ROOT,
      env,
      dryRun,
      title: 'Initialize Tauri Android project',
    });
  }

  if (env.OPENLESS_ANDROID_LINT_REPOSITORY && !dryRun) {
    const projectFile = join(TAURI_ROOT, 'gen', 'android', 'build.gradle.kts');
    const content = readFileSync(projectFile, 'utf8');
    const mirror = `
        providers.environmentVariable("OPENLESS_ANDROID_LINT_REPOSITORY").orNull?.let { localRepo ->
            maven {
                url = uri(localRepo)
                content { includeVersion("org.codehaus.groovy", "groovy", "3.0.22") }
            }
        }`;
    if (!content.includes(mirror)) {
      const repositories = /(allprojects\s*\{\s*repositories\s*\{)/;
      if (!repositories.test(content)) throw new Error('Missing Android project repositories for lint dependency');
      // Google's Central mirror serves the same published Maven coordinates.
      // Keep google() first for Android artifacts, then fall back to Central.
      const central = 'mavenCentral()';
      const index = content.indexOf(central, repositories.exec(content).index);
      if (index < 0) throw new Error('Missing Maven Central in Android project repositories');
      const withCentralMirror = content.slice(0, index) + 'maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2/") }\n        ' + content.slice(index);
      writeFileSync(projectFile, withCentralMirror.replace(repositories, `$1${mirror}`));
    }
  }

  const steps = [
    'copy-android-scaffolding.mjs',
    'merge-android-v1-manifest.mjs',
    'merge-android-overlay-manifest.mjs',
    'merge-android-shizuku-manifest.mjs',
    'patch-android-shizuku-deps.mjs',
    ...(includeUpdaterManifest ? ['merge-android-updater-manifest.mjs'] : []),
  ];

  for (const script of steps) {
    runCommand(process.execPath, [join(ANDROID_ROOT, 'scripts', script)], {
      cwd: APP_ROOT,
      env,
      dryRun,
    });
  }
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
  androidRoot = join(TAURI_ROOT, 'gen', 'android'),
  outDir,
  version,
  env = process.env,
}) {
  mkdirSync(outDir, { recursive: true });
  const candidates = walkApks(androidRoot).filter((p) =>
    p.replace(/\\/g, '/').includes('/outputs/'),
  );
  if (candidates.length === 0) {
    const others = walkApks(androidRoot).map((p) => relative(androidRoot, p)).join('\n') || '(none)';
    throw new Error(`No APK found under ${androidRoot}/**/outputs/. Found:\n${others}`);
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
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  dryRun = false,
  env = process.env,
} = {}) {
  const entries = parseAndroidAbis(abis, {
    defaultAbis: ['aarch64'],
  });
  const cliTargets = entries.map((e) => e.abi);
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

  ensureNodeModules({ appRoot: APP_ROOT, dryRun, env });
  const distState = prebuiltDist
    ? ensureFrontendDist({ appRoot: APP_ROOT, prebuiltDist, dryRun, env })
    : { reusedPrebuilt: false };

  const ndkEnv = dryRun ? env : resolveAndroidNdkEnv(env);
  const cargoEnv = buildCargoEnv({
    baseEnv: ndkEnv,
    platform: 'android',
    mode: mode === 'fast' ? 'fast' : gradleMode,
  });

  prepareAndroidProject({ includeUpdaterManifest: true, dryRun, env: cargoEnv });

  const keystoreFile = join(TAURI_ROOT, 'gen', 'android', 'openless-release.keystore');
  try {
    if (useReleaseKeystore) {
      runCommand(
        process.execPath,
        [join(ANDROID_ROOT, 'scripts', 'configure-android-release-signing.mjs')],
        {
          cwd: APP_ROOT,
          env: {
            ...cargoEnv,
            OPENLESS_SIGN_DEBUG: signMode === 'signed-debug' ? 'true' : 'false',
          },
          dryRun,
          title: 'Configure Android release keystore signing',
        },
      );
    }

    const buildEnv = {
      ...cargoEnv,
      OPENLESS_ANDROID_TARGETS: cliTargets.join(','),
      OPENLESS_CACHE_ROOT:
        cargoEnv.OPENLESS_CACHE_ROOT || join(ensureScratchDir('openless-android-cache-')),
    };

    if (!dryRun) {
      await prepareLocalAsrLibs(cliTargets, buildEnv);
      stageMobileRime(cliTargets, buildEnv);
    }

    const prepared = entries.length === 1 && gradleMode === 'release' && useReleaseKeystore &&
      buildEnv.OPENLESS_ANDROID_SINGLE_PASS === '1' && process.platform === 'linux' && !dryRun;
    const appGradle = join(TAURI_ROOT, 'gen/android/app/build.gradle.kts');
    if (prepared) {
      const { abi, gradleAbi } = entries[0];
      const flavor = { aarch64: 'Arm64', armv7: 'Arm', i686: 'X86', x86_64: 'X86_64' }[abi];
      const jni = `src/main/jniLibs/${gradleAbi}/libopenless_lib.so`;
      // Tauri builds the first target and recreates this link before calling Gradle.
      // Only the normal single-target release command sets these properties.
      rmSync(join(TAURI_ROOT, 'gen/android/app', jni), { force: true });
      buildEnv.ORG_GRADLE_PROJECT_openlessPreparedTask = `rustBuild${flavor}Release`;
      buildEnv.ORG_GRADLE_PROJECT_openlessPreparedLibrary = jni;
      const script = readFileSync(appGradle, 'utf8');
      if (!script.includes('gradleProperty("openlessPreparedTask")')) {
        writeFileSync(appGradle, script + `
providers.gradleProperty("openlessPreparedTask").orNull?.let { preparedTask ->
    val library = file(providers.gradleProperty("openlessPreparedLibrary").get())
    tasks.matching { it.name == preparedTask }.configureEach {
        onlyIf("Tauri has already compiled this release ABI") {
            check(library.isFile && library.length() > 0) { "Missing native library from Tauri: $library" }
            println("Using Tauri's initial release compilation: $library")
            false
        }
    }
}
`);
      }
    }

    const tauriCli = resolveTauriCliInvocation(APP_ROOT);
    const tauriArgs = [
      ...tauriCli.prefixArgs,
      'android',
      'build',
      '--apk',
      '--split-per-abi',
      '--target',
      ...cliTargets,
    ];
    if (gradleMode === 'debug') {
      tauriArgs.push('--debug');
    }
    if (distState.reusedPrebuilt) {
      const androidOverlayPath = join(TAURI_ROOT, 'target', 'tauri.android-override.json');
      if (!dryRun) {
        mkdirSync(join(TAURI_ROOT, 'target'), { recursive: true });
        writeFileSync(
          androidOverlayPath,
          `${JSON.stringify({ build: { beforeBuildCommand: '' } }, null, 2)}\n`,
          'utf8',
        );
      }
      tauriArgs.push('--config', androidOverlayPath);
    }

    runCommand(tauriCli.command, tauriArgs, {
      cwd: APP_ROOT,
      env: buildEnv,
      dryRun,
      title: `Build Android APK (${cliTargets.join(',')}, gradleMode=${gradleMode}, profile=${mode})`,
    });

    const version = readAllVersions().packageJson;
    const finalOutDir = resolve(
      outputDir || join(TAURI_ROOT, 'target', 'android-apks', gradleMode),
    );
    if (!dryRun) {
      const collected = collectSplitApks({
        mode: gradleMode,
        label,
        expectedGradleAbis: gradleAbis,
        outDir: finalOutDir,
        version,
        env: buildEnv,
      });
      if (prepared) {
        const py = resolvePythonCommand(buildEnv);
        const { gradleAbi, rustTarget } = entries[0];
        const library = join(TAURI_ROOT, 'gen/android/app', buildEnv.ORG_GRADLE_PROJECT_openlessPreparedLibrary);
        runCommand(py.command, [...py.prefixArgs, join(REPO_ROOT, 'scripts/cicd/lib/acceptance/android-library.py'),
          collected.get(gradleAbi), gradleAbi, library, join(TAURI_ROOT, 'target', rustTarget, 'release/libopenless_lib.so'),
          keystoreFile], { env: buildEnv, title: 'Verify packaged JNI code, architecture and APK signer' });
      }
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
      return { outDir: finalOutDir, collected, gradleMode };
    }
    return { outDir: finalOutDir, collected: new Map(), gradleMode };
  } finally {
    if (!dryRun && existsSync(keystoreFile)) {
      rmSync(keystoreFile, { force: true });
    }
  }
}

export async function checkAndroid({
  runEmulator = false,
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  dryRun = false,
  env = process.env,
} = {}) {
  ensureNodeModules({ appRoot: APP_ROOT, dryRun, env });
  ensureFrontendDist({ appRoot: APP_ROOT, prebuiltDist, dryRun, env });

  runCommand(process.execPath, ['scripts/check-android-updater-pubkey.mjs'], {
    cwd: APP_ROOT,
    env,
    dryRun,
    title: 'Verify Android updater minisign public key matches tauri.conf.json',
  });

  const ndkEnv = dryRun ? env : resolveAndroidNdkEnv(env);
  const cargoEnv = buildCargoEnv({ baseEnv: ndkEnv, platform: 'android', mode: 'check' });
  if (!dryRun) {
    cargoEnv.SHERPA_ONNX_LIB_DIR = await ensureSherpaOnnxAndroidLibs();
  }

  runCommand(
    'cargo',
    ['check', '--locked', '--manifest-path', 'src-tauri/Cargo.toml', '--target', 'aarch64-linux-android'],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Cargo check Android backend (aarch64-linux-android)',
    },
  );

  prepareAndroidProject({ includeUpdaterManifest: false, dryRun, env: cargoEnv });

  const generatedKotlinDir = join(
    TAURI_ROOT,
    'gen',
    'android',
    'app',
    'src',
    'main',
    'java',
    'com',
    'openless',
    'app',
    'generated',
  );
  if (!dryRun) mkdirSync(generatedKotlinDir, { recursive: true });

  runCommand(
    'cargo',
    ['check', '--locked', '--manifest-path', 'src-tauri/Cargo.toml', '--target', 'x86_64-linux-android'],
    {
      cwd: APP_ROOT,
      env: {
        ...cargoEnv,
        TAURI_ANDROID_PROJECT_PATH: join(TAURI_ROOT, 'gen', 'android'),
        TAURI_ANDROID_PACKAGE_UNESCAPED: 'com.openless.app',
        WRY_ANDROID_LIBRARY: 'openless_lib',
        WRY_ANDROID_KOTLIN_FILES_OUT_DIR: generatedKotlinDir,
        WRY_ANDROID_PACKAGE: 'com.openless.app',
      },
      dryRun,
      title: 'Cargo check Android backend & generate Kotlin bindings (x86_64-linux-android)',
    },
  );

  const py = dryRun ? { command: 'python3', prefixArgs: [] } : resolvePythonCommand(cargoEnv);
  const cacheRoot =
    cargoEnv.OPENLESS_CACHE_ROOT || join(ensureScratchDir('openless-android-rime-'));
  runCommand(
    py.command,
    [...py.prefixArgs, 'scripts/build-mobile-rime.py', 'android', '--abi', 'x86_64', '--stage'],
    {
      cwd: APP_ROOT,
      env: { ...cargoEnv, OPENLESS_CACHE_ROOT: cacheRoot },
      dryRun,
      title: 'Build & stage Rime native libraries (x86_64)',
    },
  );

  const gradlew = join(
    TAURI_ROOT,
    'gen',
    'android',
    process.platform === 'win32' ? 'gradlew.bat' : 'gradlew',
  );
  await runAndroidGradle(
    gradlew,
    [
      '--project-dir',
      join(TAURI_ROOT, 'gen', 'android'),
      ':app:testX86_64DebugUnitTest',
      ':app:assembleX86_64DebugAndroidTest',
      '-x',
      ':app:rustBuildX86_64Debug',
      '--no-daemon',
    ],
    {
      cwd: APP_ROOT,
      env: cargoEnv,
      dryRun,
      title: 'Run Android JVM unit tests & compile instrumentation APK',
    },
  );

  if (runEmulator) {
    await runAndroidGradle(
      gradlew,
      [
        '--project-dir',
        join(TAURI_ROOT, 'gen', 'android'),
        ':app:connectedX86_64DebugAndroidTest',
        '-x',
        ':app:rustBuildX86_64Debug',
        '--no-daemon',
      ],
      {
        cwd: APP_ROOT,
        env: cargoEnv,
        dryRun,
        title: 'Run Android connected instrumentation tests',
      },
    );
  }
}

export { ANDROID_ABI_MATRIX, parseAndroidAbis };
