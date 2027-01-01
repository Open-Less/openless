import { existsSync } from 'node:fs';
import { totalmem } from 'node:os';
import { join } from 'node:path';
import {
  MACOS_ROOT,
  isCi,
  runCommand,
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
      env.CARGO_PROFILE_RELEASE_DEBUG =
        env.CARGO_PROFILE_RELEASE_DEBUG ?? 'line-tables-only';
      env.CARGO_PROFILE_RELEASE_STRIP = env.CARGO_PROFILE_RELEASE_STRIP ?? 'none';
    }
  }

  return env;
}

// A successful Cargo filter can match no tests, or only ignored tests.
export function requireCargoTests(args, names, { dryRun = false } = {}) {
  const result = runCommand('cargo', ['test', '--locked', ...args, '--show-output', '--format', 'pretty'], {
    dryRun, capture: true, allowFailure: true,
  });
  if (dryRun) return;
  process.stdout.write(result.stdout);
  process.stderr.write(result.stderr);
  if (result.status !== 0) throw result.error ?? new Error('Cargo tests failed: ' + names.join(', '));
  const lines = new Set(result.stdout.split(/\r?\n/));
  for (const name of names) {
    if (!lines.has('test ' + name + ' ... ok')) throw new Error('Required Rust test did not pass: ' + name);
  }
}
