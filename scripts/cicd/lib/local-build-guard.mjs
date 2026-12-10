import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import process from 'node:process';
import { REPO_ROOT, isCi } from './context.mjs';

export const CLOUD_ONLY_AGENTS_MARKER = 'openless:cloud-build-cleanup';

export const COMPILING_BUILD_TARGETS = new Set([
  'frontend',
  'macos',
  'macos-aarch64',
  'macos-x86_64',
  'windows',
  'linux',
  'android',
  'ios',
  'harmony',
]);

export const COMPILING_CHECK_AREAS = new Set([
  'macos',
  'windows',
  'linux',
  'android',
  'ios',
  'harmony',
  'capsule',
]);

function isTruthy(value) {
  return ['1', 'true', 'yes', 'on'].includes(String(value ?? '').trim().toLowerCase());
}

/**
 * Evaluate whether local compiling builds/checks are allowed in this workspace.
 * Enforces the `AGENTS.md` cloud-build-cleanup rule and `OPENLESS_CLOUD_ONLY=1`
 * at runtime while leaving CI, `--cloud`, `--dry-run`, and explicit human overrides intact.
 */
export function evaluateLocalBuildPolicy({
  repoRoot = REPO_ROOT,
  env = process.env,
  dryRun = false,
  cloud = false,
} = {}) {
  if (dryRun) {
    return { allowed: true, reason: 'dry-run' };
  }
  if (cloud) {
    return { allowed: true, reason: 'cloud' };
  }
  if (isCi(env)) {
    return { allowed: true, reason: 'ci' };
  }
  if (isTruthy(env.OPENLESS_ALLOW_LOCAL_BUILD)) {
    return { allowed: true, reason: 'explicit-override' };
  }
  if (isTruthy(env.OPENLESS_CLOUD_ONLY)) {
    return {
      allowed: false,
      reason: 'env-cloud-only',
      source: 'OPENLESS_CLOUD_ONLY',
    };
  }

  const agentsPath = join(repoRoot, 'AGENTS.md');
  if (existsSync(agentsPath)) {
    const content = readFileSync(agentsPath, 'utf8');
    if (content.includes(CLOUD_ONLY_AGENTS_MARKER)) {
      return {
        allowed: false,
        reason: 'agents-cloud-only',
        source: agentsPath,
      };
    }
  }

  return { allowed: true, reason: 'default' };
}

export function assertLocalBuildAllowed({
  action,
  suggestedCommand = './build <platform> --cloud',
  repoRoot = REPO_ROOT,
  env = process.env,
  dryRun = false,
  cloud = false,
} = {}) {
  const decision = evaluateLocalBuildPolicy({ repoRoot, env, dryRun, cloud });
  if (decision.allowed) {
    return decision;
  }

  throw new Error(
    `Local compiling action "${action}" is blocked by cloud-only policy (${decision.source}). ` +
      `Use cloud CI instead (e.g. "${suggestedCommand}"), run non-compiling contract tests directly ` +
      `("node openless-all/app/scripts/frontend-test-runner.mjs"), or set OPENLESS_ALLOW_LOCAL_BUILD=1 ` +
      `only for an explicit manual local build.`,
  );
}
