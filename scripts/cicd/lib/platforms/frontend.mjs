import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { APP_ROOT, runCommand } from '../context.mjs';
import { buildNpmEnv } from '../toolchain.mjs';
import { computeNpmDependencyHash } from '../version.mjs';

const STAMP_FILE = '.openless-lock-hash';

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
    return { reusedPrebuilt: true, distDir };
  }

  if (!forceRebuild && existsSync(indexHtml) && env.OPENLESS_REUSE_DIST === '1') {
    process.stdout.write(`[frontend] reusing existing dist at ${distDir}\n`);
    return { reusedPrebuilt: true, distDir };
  }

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
