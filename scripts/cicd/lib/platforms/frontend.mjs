import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { APP_ROOT, runCommand } from '../context.mjs';
import { buildNpmEnv } from '../toolchain.mjs';
import { computeNpmDependencyHash } from '../version.mjs';
import { stageExistingPlatformOutputs } from '../artifacts.mjs';

const STAMP_FILE = '.openless-lock-hash';
const DIST_STAMP_FILE = '.openless-dist-hash';


function localFrontendInputs(repoRoot) {
  const paths = [
    'openless-all/app',
    'shared',
    'version.json',
    'openless-all/android/frontend',
    'openless-all/harmony/entry/src/main/ets',
    '.gitattributes',
    '.gitignore',
    '.npmrc',
    'scripts/cicd/lib/context.mjs',
    'scripts/cicd/lib/version.mjs',
    'scripts/cicd/lib/toolchain.mjs',
    'scripts/cicd/lib/platforms/frontend.mjs',
  ];
  return execFileSync('git', ['ls-files', '-z', '--', ...paths], {
    cwd: repoRoot,
    encoding: 'utf8',
    maxBuffer: 32 * 1024 * 1024,
  })
    .split('\0')
    .filter(Boolean)
    .sort();
}

export function computeLocalFrontendDistDigest({ appRoot = APP_ROOT, env = process.env } = {}) {
  const repoRoot = resolve(appRoot, '..', '..');
  const hash = createHash('sha256');
  let files = [];
  try {
    files = localFrontendInputs(repoRoot);
  } catch {
    files = [];
  }
  for (const relativePath of files) {
    hash.update(relativePath).update('\0');
    const fullPath = join(repoRoot, relativePath);
    if (existsSync(fullPath)) {
      hash.update(readFileSync(fullPath));
    } else {
      hash.update('<deleted>');
    }
    hash.update('\0');
  }
  if (files.length === 0) {
    for (const name of ['package.json', 'package-lock.json', 'vite.config.ts', 'tsconfig.json']) {
      const fullPath = join(appRoot, name);
      if (existsSync(fullPath)) hash.update(name).update('\0').update(readFileSync(fullPath));
    }
  }
  const environment = Object.entries(env)
    .filter(([name]) => /^(VITE_|TAURI_|NODE_ENV$|NODE_OPTIONS$|TZ$|LANG$|LC_|BUNDLE_FLAVOR$)/.test(name))
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  let npmVersion = '';
  try {
    npmVersion = execFileSync(process.platform === 'win32' ? 'npm.cmd' : 'npm', ['--version'], {
      cwd: appRoot,
      encoding: 'utf8',
    }).trim();
  } catch {
    npmVersion = '';
  }
  hash.update(JSON.stringify([process.versions, npmVersion, process.platform, process.arch, environment]));
  return hash.digest('hex');
}

export function ensureNodeModules({
  appRoot = APP_ROOT,
  dryRun = false,
  forceCi = false,
  env = process.env,
} = {}) {
  const nodeModulesDir = join(appRoot, 'node_modules');
  const label = appRoot === APP_ROOT ? "frontend" : "installer";
  const stampPath = join(nodeModulesDir, STAMP_FILE);
  const expectedHash = computeNpmDependencyHash(undefined, join(appRoot, 'package-lock.json'));

  if (
    !forceCi &&
    existsSync(nodeModulesDir) &&
    existsSync(stampPath) &&
    readFileSync(stampPath, 'utf8').trim() === expectedHash
  ) {
    process.stdout.write(`[${label}] dependencies up to date\n`);
    return;
  }

  const npmCmd = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  runCommand(npmCmd, ['ci'], {
    cwd: appRoot,
    env: buildNpmEnv(env),
    dryRun,
    title: `Install ${label} dependencies (npm ci)`,
  });

  if (!dryRun && existsSync(nodeModulesDir)) {
    writeFileSync(stampPath, `${expectedHash}\n`, 'utf8');
  }
}

export function ensureFrontendDist({
  appRoot = APP_ROOT,
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  dryRun = false,
  forceRebuild = false,
  env = process.env,
} = {}) {
  const distDir = join(appRoot, 'dist');
  const indexHtml = join(distDir, 'index.html');

  if (prebuiltDist) {
    const resolvedPrebuilt = resolve(prebuiltDist);
    if (!existsSync(join(resolvedPrebuilt, 'index.html'))) {
      throw new Error(
        `OPENLESS_PREBUILT_DIST (${resolvedPrebuilt}) does not contain index.html`,
      );
    }
    if (resolvedPrebuilt !== distDir) {
      if (!dryRun) {
        rmSync(distDir, { recursive: true, force: true });
        mkdirSync(distDir, { recursive: true });
        cpSync(resolvedPrebuilt, distDir, { recursive: true });
      }
      process.stdout.write(`[frontend] staged prebuilt dist from ${resolvedPrebuilt}\n`);
    } else {
      process.stdout.write(`[frontend] reusing prebuilt dist at ${distDir}\n`);
    }
    if (!dryRun) stageExistingPlatformOutputs('frontend', { clean: true });
    return { reusedPrebuilt: true, distDir };
  }

  if (!forceRebuild && existsSync(indexHtml) && env.OPENLESS_REUSE_DIST === '1') {
    process.stdout.write(`[frontend] reusing existing dist at ${distDir}\n`);
    if (!dryRun) stageExistingPlatformOutputs('frontend', { clean: true });
    return { reusedPrebuilt: true, distDir };
  }

  const stampPath = join(distDir, DIST_STAMP_FILE);
  const digest = dryRun ? '' : computeLocalFrontendDistDigest({ appRoot, env });
  if (
    !forceRebuild &&
    !dryRun &&
    existsSync(indexHtml) &&
    existsSync(stampPath) &&
    readFileSync(stampPath, 'utf8').trim() === digest
  ) {
    process.stdout.write(`[frontend] reusing built dist (source unchanged) at ${distDir}\n`);
    stageExistingPlatformOutputs('frontend', { clean: true });
    return { reusedPrebuilt: true, reusedLocal: true, distDir };
  }

  if (!dryRun) rmSync(stampPath, { force: true });
  ensureNodeModules({ appRoot, dryRun, env });
  const npmCmd = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  // The full contract suite runs the prebuild contracts once; the bundle step
  // must not run those same ten checks a second time.
  runCommand(npmCmd, ['run', 'build:app'], {
    cwd: appRoot,
    env: buildNpmEnv(env),
    dryRun,
    title: 'Build frontend bundle (tsc + vite)',
  });
  if (!dryRun) writeFileSync(stampPath, `${digest}\n`, 'utf8');
  if (!dryRun) stageExistingPlatformOutputs('frontend', { clean: true });
  return { reusedPrebuilt: false, distDir };
}

export function runFrontendChecks({
  appRoot = APP_ROOT,
  platformOnly = '',
  prebuiltDist = process.env.OPENLESS_PREBUILT_DIST || '',
  dryRun = false,
  env = process.env,
} = {}) {
  ensureNodeModules({ appRoot, dryRun, env });
  ensureFrontendDist({ appRoot, prebuiltDist, dryRun, env });

  const args = ['scripts/frontend-test-runner.mjs'];
  if (platformOnly) {
    args.push('--platform-only', platformOnly);
  }
  runCommand(process.execPath, args, {
    cwd: appRoot,
    env,
    dryRun,
    title: platformOnly
      ? `Run platform-sensitive frontend contracts (${platformOnly})`
      : 'Run full frontend & contract test suite',
  });
}
