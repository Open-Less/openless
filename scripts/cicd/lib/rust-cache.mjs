import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, utimesSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { REPO_ROOT, writeGithubOutput } from './context.mjs';

// Cargo uses source mtimes to decide whether a local crate is fresh. Restoring
// an exact source-hashed target cache after checkout gives source files newer
// mtimes than the cached artifacts, which would force every workspace crate to
// rebuild. Only call this for an exact source-hash hit.
const NORMALIZED_MTIME = new Date('2000-01-01T00:00:00.000Z');

function parseFlags(argv) {
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (!arg.startsWith('--')) continue;
    const key = arg.slice(2);
    if (key === 'github-output') {
      flags[key] = true;
      continue;
    }
    const value = argv[i + 1];
    if (value === undefined || value.startsWith('--')) {
      flags[key] = true;
    } else {
      flags[key] = value;
      i += 1;
    }
  }
  return flags;
}

function normalizeRelative(repoRoot, absolutePath) {
  return relative(repoRoot, absolutePath).replaceAll('\\', '/');
}

export function parseWorkspaces(input, repoRoot = REPO_ROOT) {
  return String(input ?? '')
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [rootRaw, targetRaw = 'target'] = line.split('->').map((part) => part.trim());
      const root = resolve(repoRoot, rootRaw);
      const target = resolve(root, targetRaw);
      return { root, target };
    });
}

export function rustInputPaths(workspaces, repoRoot = REPO_ROOT) {
  const roots = new Set(workspaces.map((workspace) => normalizeRelative(repoRoot, workspace.root)));
  const paths = new Set([
    'openless-all/app/crates',
    'openless-all/app/hosts',
    'openless-all/app/vendor',
    'openless-all/app/assets',
    'openless-all/app/contract',
    'openless-all/app/shared',
    'openless-all/app/Cargo.toml',
    'openless-all/app/Cargo.lock',
    'openless-all/app/.cargo',
    'openless-all/app/package.json',
    'openless-all/desktop/icons',
  ]);

  if (roots.has('openless-all/app')) {
    for (const path of [
      'openless-all/linux/host',
      'openless-all/linux/runtime',
      'openless-all/harmony/rust',
      'openless-all/linux/scripts/package-linux.sh',
      'openless-all/linux/scripts/check-system-libs.sh',
    ]) paths.add(path);
  }

  if (roots.has('openless-all/desktop')) {
    for (const path of [
      'openless-all/desktop/Cargo.toml',
      'openless-all/desktop/Cargo.lock',
      'openless-all/desktop/build.rs',
      'openless-all/desktop/src',
      'openless-all/desktop/ui',
      'openless-all/desktop/vendor',
      'openless-all/desktop/icons',
      'openless-all/desktop/app.rc',
      'openless-all/desktop/updater.pub',
      'openless-all/desktop/examples',
      'openless-all/macos/host',
      'openless-all/macos/speech_build.rs',
      'openless-all/macos/scripts/rustc-macos-proc-macro-wrapper.sh',
      'openless-all/windows/host',
    ]) paths.add(path);
  }

  if (roots.has('openless-all/desktop/linux')) {
    for (const path of [
      'openless-all/desktop/linux',
      'openless-all/desktop/ui',
      'openless-all/desktop/vendor',
      'openless-all/desktop/icons',
      'openless-all/linux/host',
      'openless-all/linux/runtime',
    ]) paths.add(path);
  }

  if (roots.has('openless-all/ios/CoreHost')) {
    paths.add('openless-all/ios/CoreHost');
  }

  return [...paths].filter((path) => existsSync(join(repoRoot, path))).sort();
}

function trackedEntries(repoRoot, paths) {
  if (paths.length === 0) return [];
  return execFileSync('git', ['ls-tree', '-r', '--full-tree', 'HEAD', '--', ...paths], {
    cwd: repoRoot,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  })
    .split('\n')
    .filter(Boolean)
    .sort();
}

function trackedFiles(repoRoot, paths) {
  if (paths.length === 0) return [];
  return execFileSync('git', ['ls-files', '-z', '--', ...paths], {
    cwd: repoRoot,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  })
    .split('\0')
    .filter(Boolean);
}

function commandOutput(command, args) {
  try {
    return execFileSync(command, args, { encoding: 'utf8' }).trim();
  } catch {
    return '';
  }
}

function rustEnvironmentEntries(targets, profile, env) {
  const prefix = /^(CARGO_PROFILE_|CARGO_TARGET_|CARGO_BUILD_RUSTFLAGS$|CARGO_ENCODED_RUSTFLAGS$|RUSTFLAGS$|RUSTC_WRAPPER$|CC$|CC_|CXX$|CXX_|CFLAGS$|CXXFLAGS$|AR_|CMAKE_|OPENLESS_BUNDLE_ID$|OPENLESS_APP_DIR_NAME$|OPENLESS_BETA_PACKAGE$|MACOSX_DEPLOYMENT_TARGET$)/;
  return Object.entries(env)
    .filter(([key, value]) => value && prefix.test(key))
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
}

export function computeRustTargetIdentity({
  workspacesInput,
  sourceWorkspacesInput = '',
  targets = '',
  profile = 'check',
  cacheKey,
  repoRoot = REPO_ROOT,
  env = process.env,
} = {}) {
  const workspaces = parseWorkspaces(workspacesInput, repoRoot);
  if (workspaces.length === 0) throw new Error('Rust target cache requires at least one workspace');
  const sourceWorkspaces = parseWorkspaces(sourceWorkspacesInput || workspacesInput, repoRoot);
  const inputPaths = rustInputPaths(sourceWorkspaces, repoRoot);
  const entries = trackedEntries(repoRoot, inputPaths);
  const sourceHash = createHash('sha256').update(entries.join('\n')).digest('hex').slice(0, 16);

  const envHash = createHash('sha256')
    .update(commandOutput('rustc', ['-vV']))
    .update('\n')
    .update(commandOutput('cargo', ['-V']))
    .update('\n')
    .update(JSON.stringify({ targets, profile, env: rustEnvironmentEntries(targets, profile, env) }))
    .digest('hex')
    .slice(0, 16);

  const safeKey = String(cacheKey ?? 'rust')
    .replace(/[^A-Za-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '') || 'rust';
  const runnerOs = env.RUNNER_OS || process.platform;
  const runnerArch = env.RUNNER_ARCH || process.arch;
  const prefix = `rust-target-${safeKey}-${runnerOs}-${runnerArch}-${envHash}-`;
  const key = `${prefix}${sourceHash}`;
  const paths = [...new Set(workspaces.map((workspace) => workspace.target))].sort();
  return { key, prefix, paths, inputPaths, sourceHash, envHash };
}

export function normalizeSourceTimestamps({ workspacesInput, sourceWorkspacesInput = '', repoRoot = REPO_ROOT } = {}) {
  const workspaces = parseWorkspaces(sourceWorkspacesInput || workspacesInput, repoRoot);
  const inputPaths = rustInputPaths(workspaces, repoRoot);
  let touched = 0;
  for (const file of trackedFiles(repoRoot, inputPaths)) {
    const fullPath = join(repoRoot, file);
    try {
      if (lstatSync(fullPath).isSymbolicLink()) continue;
      utimesSync(fullPath, NORMALIZED_MTIME, NORMALIZED_MTIME);
      touched += 1;
    } catch {
      // A checkout may omit files in a sparse tree; the hash only includes
      // files present in HEAD, so skipping a missing file is safe.
    }
  }
  return { touched, inputPaths };
}

function main() {
  const argv = process.argv.slice(2);
  const command = argv[0];
  const flags = parseFlags(argv.slice(1));
  if (command === 'plan') {
    const identity = computeRustTargetIdentity({
      workspacesInput: flags.workspaces ?? '',
      sourceWorkspacesInput: flags['source-workspaces'] ?? '',
      targets: flags.targets ?? '',
      profile: flags.profile ?? 'check',
      cacheKey: flags['cache-key'] ?? '',
      env: process.env,
    });
    const save = process.env.SAVE_ALLOWED === 'true' ? 'true' : 'false';
    if (flags['github-output']) {
      writeGithubOutput({
        key: identity.key,
        prefix: identity.prefix,
        paths: identity.paths.join('\n'),
        save,
        'source-hash': identity.sourceHash,
        'env-hash': identity.envHash,
      });
    }
    process.stdout.write(
      `[rust-cache] target key=${identity.key}\n` +
      `[rust-cache] restore prefix=${identity.prefix}\n` +
      `[rust-cache] paths=${identity.paths.join(', ')}\n` +
      `[rust-cache] save=${save}\n`,
    );
    return;
  }
  if (command === 'touch') {
    const result = normalizeSourceTimestamps({
      workspacesInput: flags.workspaces ?? '',
      sourceWorkspacesInput: flags['source-workspaces'] ?? '',
    });
    process.stdout.write(
      `[rust-cache] exact source match; normalized mtimes for ${result.touched} tracked Rust input files\n`,
    );
    return;
  }
  throw new Error(`Unknown rust-cache command: ${command ?? '<missing>'}`);
}

if (process.argv[1] && resolve(process.argv[1]) === resolve(fileURLToPath(import.meta.url))) {
  main();
}
