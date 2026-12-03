import { existsSync, readFileSync } from 'node:fs';
import { totalmem } from 'node:os';
import { join } from 'node:path';
import {
  MACOS_ROOT,
  PINNED_ANDROID_NDK,
  TAURI_ROOT,
  isCi,
} from './context.mjs';

const OPTIONAL_SIGNING_ENV_KEYS = [
  'APPLE_CERTIFICATE',
  'APPLE_CERTIFICATE_PASSWORD',
  'APPLE_SIGNING_IDENTITY',
  'APPLE_ID',
  'APPLE_PASSWORD',
  'APPLE_TEAM_ID',
  'APPLE_PROVIDER_SHORT_NAME',
  'APPLE_API_KEY',
  'APPLE_API_ISSUER',
  'APPLE_API_KEY_PATH',
  'TAURI_SIGNING_PRIVATE_KEY',
  'TAURI_SIGNING_PRIVATE_KEY_PASSWORD',
  'ANDROID_KEYSTORE_BASE64',
  'ANDROID_KEYSTORE_PASSWORD',
  'ANDROID_KEY_ALIAS',
  'ANDROID_KEY_PASSWORD',
  'HARMONY_RELEASE_CERT_BASE64',
  'HARMONY_RELEASE_PROFILE_BASE64',
  'HARMONY_RELEASE_KEYSTORE_BASE64',
  'HARMONY_RELEASE_KEYSTORE_PASSWORD',
  'HARMONY_RELEASE_KEY_PASSWORD',
  'HARMONY_TEST_CERT_BASE64',
  'HARMONY_TEST_PROFILE_BASE64',
  'HARMONY_TEST_KEYSTORE_BASE64',
  'HARMONY_TEST_KEYSTORE_PASSWORD',
  'HARMONY_TEST_KEY_PASSWORD',
  'APPGALLERY_CLIENT_ID',
  'APPGALLERY_CLIENT_SECRET',
  'APPGALLERY_APP_ID',
];

export function sanitizeSigningEnv(baseEnv = process.env) {
  const env = { ...baseEnv };
  for (const key of OPTIONAL_SIGNING_ENV_KEYS) {
    if (key in env && (env[key] === undefined || String(env[key]).trim() === '')) {
      delete env[key];
    }
  }
  if (!env.TAURI_SIGNING_PRIVATE_KEY) {
    delete env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD;
  }
  return env;
}

export function buildNpmEnv(baseEnv = process.env) {
  return {
    ...baseEnv,
    NPM_CONFIG_PREFER_OFFLINE: baseEnv.NPM_CONFIG_PREFER_OFFLINE ?? 'true',
    NPM_CONFIG_AUDIT: 'false',
    NPM_CONFIG_FUND: 'false',
    NPM_CONFIG_FETCH_RETRIES: baseEnv.NPM_CONFIG_FETCH_RETRIES ?? '2',
    NPM_CONFIG_FETCH_TIMEOUT: baseEnv.NPM_CONFIG_FETCH_TIMEOUT ?? '60000',
  };
}

export function buildCargoEnv({
  baseEnv = process.env,
  platform = process.platform,
  mode = 'release',
} = {}) {
  const sanitized = sanitizeSigningEnv(baseEnv);
  const env = {
    ...sanitized,
    CARGO_TERM_COLOR: sanitized.CARGO_TERM_COLOR ?? 'always',
  };

  const memGib = Math.floor(totalmem() / 1024 ** 3);
  if (isCi(baseEnv) && (platform === 'windows' || platform === 'win32' || memGib <= 10)) {
    env.CARGO_BUILD_JOBS = env.CARGO_BUILD_JOBS ?? '2';
    env.CMAKE_BUILD_PARALLEL_LEVEL = env.CMAKE_BUILD_PARALLEL_LEVEL ?? '2';
  }

  if (mode === 'check' || mode === 'test') {
    env.CARGO_PROFILE_DEV_DEBUG = env.CARGO_PROFILE_DEV_DEBUG ?? '0';
    env.CARGO_PROFILE_TEST_DEBUG = env.CARGO_PROFILE_TEST_DEBUG ?? '0';
  }

  if (mode === 'fast') {
    // Fast branch/dev profile: keeps opt-level=3 speed without ThinLTO bottleneck.
    env.CARGO_PROFILE_RELEASE_LTO = 'false';
    env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '16';
  }

  if (platform === 'macos' || platform === 'darwin') {
    env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS =
      env.CARGO_PROFILE_RELEASE_CODEGEN_UNITS ?? '16';
    env.CARGO_PROFILE_RELEASE_STRIP = 'debuginfo';
    const wrapper = join(MACOS_ROOT, 'scripts', 'rustc-macos-proc-macro-wrapper.sh');
    if (existsSync(wrapper)) {
      env.RUSTC_WRAPPER = wrapper;
    }
  }

  if (platform === 'windows' || platform === 'win32') {
    if (mode === 'release' || mode === 'fast') {
      // Preserve matching PDB symbols for Windows native diagnostics.
      env.CARGO_PROFILE_RELEASE_DEBUG =
        env.CARGO_PROFILE_RELEASE_DEBUG ?? 'line-tables-only';
      env.CARGO_PROFILE_RELEASE_STRIP = env.CARGO_PROFILE_RELEASE_STRIP ?? 'none';
    }
  }

  return env;
}

export function resolveAndroidNdkEnv(baseEnv = process.env) {
  const androidHome =
    baseEnv.ANDROID_HOME ||
    baseEnv.ANDROID_SDK_ROOT ||
    (process.platform === 'darwin'
      ? join(baseEnv.HOME ?? '', 'Library/Android/sdk')
      : join(baseEnv.HOME ?? '', 'Android/Sdk'));

  let ndkHome = baseEnv.ANDROID_NDK_HOME || baseEnv.NDK_HOME || '';
  if (!ndkHome && androidHome) {
    const pinnedCandidate = join(androidHome, 'ndk', PINNED_ANDROID_NDK);
    if (existsSync(pinnedCandidate)) {
      ndkHome = pinnedCandidate;
    }
  }
  if (!ndkHome || !existsSync(ndkHome)) {
    throw new Error(
      `Android NDK not found. Expected ANDROID_NDK_HOME or ${join(androidHome || '<ANDROID_HOME>', 'ndk', PINNED_ANDROID_NDK)}.`,
    );
  }

  const hostTag =
    process.platform === 'darwin'
      ? 'darwin-x86_64'
      : process.platform === 'win32'
        ? 'windows-x86_64'
        : 'linux-x86_64';
  const prebuiltBin = join(ndkHome, 'toolchains', 'llvm', 'prebuilt', hostTag, 'bin');
  const ext = process.platform === 'win32' ? '.cmd' : '';
  const arExt = process.platform === 'win32' ? '.exe' : '';

  const env = {
    ...baseEnv,
    ANDROID_HOME: androidHome,
    ANDROID_SDK_ROOT: androidHome,
    ANDROID_NDK_HOME: ndkHome,
    NDK_HOME: ndkHome,
  };

  if (existsSync(prebuiltBin)) {
    const baseConfig = JSON.parse(readFileSync(join(TAURI_ROOT, 'tauri.conf.json'), 'utf8'));
    const androidConfig = JSON.parse(readFileSync(join(TAURI_ROOT, 'tauri.android.conf.json'), 'utf8'));
    // Tauri's initial build chooses this SDK for its linker. Gradle's Tauri
    // subprocess restores the linker from the calling environment.
    const minSdk = androidConfig.bundle?.android?.minSdkVersion ?? baseConfig.bundle.android.minSdkVersion;
    const targetClangMap = [
      ['aarch64_linux_android', 'aarch64-linux-android'],
      ['armv7_linux_androideabi', 'armv7a-linux-androideabi'],
      ['i686_linux_android', 'i686-linux-android'],
      ['x86_64_linux_android', 'x86_64-linux-android'],
    ];
    for (const [ccSuffix, clangTarget] of targetClangMap) {
      const cargoSuffix = ccSuffix.toUpperCase();
      const clangPrefix = `${clangTarget}${minSdk}`;
      env[`CC_${ccSuffix}`] = join(prebuiltBin, `${clangPrefix}-clang${ext}`);
      env[`CXX_${ccSuffix}`] = join(prebuiltBin, `${clangPrefix}-clang++${ext}`);
      env[`AR_${ccSuffix}`] = join(prebuiltBin, `llvm-ar${arExt}`);
      env[`CARGO_TARGET_${cargoSuffix}_LINKER`] = join(
        prebuiltBin,
        `${clangPrefix}-clang${ext}`,
      );
    }
  }

  return env;
}
