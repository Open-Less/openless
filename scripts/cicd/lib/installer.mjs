import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { PACKAGING_ROOT, SCRIPTS_ROOT, runCommand } from './context.mjs';
import { buildNpmEnv } from './toolchain.mjs';
import { computeNpmDependencyHash } from './version.mjs';

const STAMP_FILE = '.openless-lock-hash';

export function ensureNodeModules({
  appRoot = PACKAGING_ROOT,
  label,
  dryRun = false,
  forceCi = false,
  env = process.env,
} = {}) {
  const nodeModulesDir = join(appRoot, 'node_modules');
  const resolvedLabel =
    label || (appRoot === SCRIPTS_ROOT ? 'contracts' : 'installer');
  const stampPath = join(nodeModulesDir, STAMP_FILE);
  const expectedHash = computeNpmDependencyHash(undefined, join(appRoot, 'package-lock.json'));

  if (
    !forceCi &&
    existsSync(nodeModulesDir) &&
    existsSync(stampPath) &&
    readFileSync(stampPath, 'utf8').trim() === expectedHash
  ) {
    process.stdout.write(`[${resolvedLabel}] dependencies up to date\n`);
    return;
  }

  const npmCmd = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  runCommand(npmCmd, ['ci'], {
    cwd: appRoot,
    env: buildNpmEnv(env),
    dryRun,
    title: `Install ${resolvedLabel} dependencies (npm ci)`,
  });

  if (!dryRun && existsSync(nodeModulesDir)) {
    writeFileSync(stampPath, `${expectedHash}\n`, 'utf8');
  }
}
