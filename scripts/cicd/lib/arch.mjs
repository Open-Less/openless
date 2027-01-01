import { lstatSync, readFileSync, realpathSync } from 'node:fs';
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { REPO_ROOT, detectHostPlatform, runCommand } from './context.mjs';
import { requireCargoTests } from './toolchain.mjs';
import { checkDependencyGraph, checkWorkspaceDependencies } from './dependencies.mjs';
import { readCargoToml } from '../../rust-deps.mjs';

const retired = ['openless-all', 'apps/desktop/src-tauri', 'platforms/android/frontend'];

function isWithinDir(root, candidate) {
  const rel = relative(resolve(root), resolve(candidate));
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel));
}

function findOwningPackage(file, packageRoots) {
  const normalized = file.replaceAll('\\', '/');
  for (const pkg of packageRoots) {
    if (pkg.dir === '' || normalized.startsWith(pkg.dir + '/')) return pkg.name;
  }
  return null;
}

// Git lists directory symlinks as single entries, without the suffix of
// the source files reachable through them. Check ownership before filtering.
function checkSourceLink(repoRoot, file, packageRoots) {
  const full = join(repoRoot, file);
  if (!lstatSync(full, { throwIfNoEntry: false })?.isSymbolicLink()) return;
  const root = realpathSync(repoRoot);
  const target = realpathSync(full);
  if (!isWithinDir(root, target)) throw new Error('Symlink escapes repository root: ' + file);
  const destination = relative(root, target).split(sep).join('/');
  const owner = findOwningPackage(file, packageRoots);
  if (file === 'Cargo.lock' || owner !== findOwningPackage(destination, packageRoots)) {
    throw new Error('Symlink crosses package boundary: ' + file + ' -> ' + destination);
  }
}

export function checkRepository(files, { repoRoot = REPO_ROOT, packageRoots = [] } = {}) {
  for (const path of retired) {
    if (files.some(file => file === path || file.startsWith(path + '/'))) throw new Error('Retired product path: ' + path);
  }
  const locks = files.filter(file => /(^|\/)Cargo\.lock$/.test(file) && !file.startsWith('services/'));
  if (locks.length !== 1 || locks[0] !== 'Cargo.lock') {
    throw new Error('Expected one product lockfile at the root, found ' + locks.join(', '));
  }
  checkSourceLink(repoRoot, 'Cargo.lock', packageRoots);
  const { lockPackages, workspaceDependencies } = readCargoToml(join(repoRoot, 'Cargo.lock'), [], {
    cwd: repoRoot, env: process.env, workspacePath: join(repoRoot, 'Cargo.toml'),
  });
  checkWorkspaceDependencies(workspaceDependencies);
  for (const name of ['cpal', 'gpui', 'alsa-sys', 'axum']) {
    if (lockPackages.filter(item => item.name === name).length !== 1) {
      throw new Error('Expected one locked version of ' + name);
    }
  }
  for (const file of files) {
    if (/^(apps|crates|platforms)\//.test(file)) checkSourceLink(repoRoot, file, packageRoots);
    if (/^apps\/ios\/(?:App|Keyboard)\/.*\.swift$/.test(file)) {
      const source = readFileSync(join(repoRoot, file), 'utf8');
      if (/\.refreshable\b|\bUIRefreshControl\b|\bButton\s*\(\s*"(?:刷新|Refresh|立即同步|Sync now)"/.test(source)) {
        throw new Error('Use lifecycle and change events instead of manual refresh: ' + file);
      }
    }
  }
}

export function runArchitectureChecks({ dryRun = false, structuralOnly = false } = {}) {
  const run = (tool, args, opts = {}) => runCommand(tool, args, { dryRun, ...opts });
  const metadata = run('cargo', ['metadata', '--format-version', '1', '--locked', '--all-features'], { capture: true });
  const files = run('git', ['ls-files', '--cached', '--others', '--exclude-standard', '-z'], { capture: true });
  if (!dryRun) {
    const workspace = JSON.parse(metadata.stdout);
    const root = resolve(workspace.workspace_root);
    if (root !== resolve(REPO_ROOT)) throw new Error('Unexpected root workspace');
    checkDependencyGraph(workspace, { requireResolved: true });
    const members = new Set(workspace.workspace_members);
    const packageRoots = workspace.packages.filter(pkg => members.has(pkg.id))
      .map(pkg => ({ name: pkg.name, dir: relative(root, dirname(pkg.manifest_path)).replaceAll('\\', '/') }))
      .sort((a, b) => b.dir.length - a.dir.length);
    checkRepository(files.stdout.split('\0').filter(file => file && lstatSync(join(REPO_ROOT, file), { throwIfNoEntry: false })), {
      repoRoot: REPO_ROOT,
      packageRoots,
    });
    process.stdout.write('[arch] Checked ' + workspace.workspace_members.length + ' workspace packages across ' + workspace.packages.length + ' resolved packages\n');
  }
  requireCargoTests(['--package', 'openless-build-support', '--test', 'architecture', '--'],
    ['product_sources', 'assembly::host_ports_precede_repository_access',
      'fixtures::filesystem_policy_distinguishes_path_methods_from_ports'], { dryRun });
  run('python3', ['scripts/check-vendor.py']);
  run('python3', ['scripts/sync-micyou.py', '--verify']);
  if (structuralOnly) return;
  run('cargo', ['deny', '--workspace', '--locked', 'check']);
  const host = detectHostPlatform();
  const packages = ['openless-build-support', 'openless-domain', 'openless-application', 'openless-adapters-storage', 'openless-host-profiles', 'openless-core', 'openless-ask-host', 'openless-capsule',
    'openless-sync-protocol', 'openless-sync-client', 'openless-mobile-sync', 'openless-desktop-audio', 'openless-desktop-host',
    'openless-asr-supervisor', 'openless-sherpa-engine', 'openless-remote-tls'];
  if (host === 'macos' || host === 'windows') {
    packages.push('openless-' + host);
    packages.push('openless-desktop', 'openless-ui');
    if (host === 'macos') packages.push('openless-ios-host');
  } else if (host === 'linux') {
    packages.push('openless-linux-native', 'openless-linux-host', 'openless-linux-runtime', 'openless-linux-desktop', 'openless-ui');
  }
  run('cargo', ['clippy', '--locked', '--all-targets', '--no-deps',
    ...packages.flatMap(name => ['--package', name]), '--', '-D', 'warnings']);
  // Type-check production code separately. A storage port can have an exists()
  // method, and test fixtures can inspect the real filesystem.
  const portable = ['openless-domain', 'openless-application', 'openless-sync-protocol',
    'openless-sync-client', 'openless-core', 'openless-host-profiles', 'openless-capsule',
    'openless-mobile-sync', 'openless-ui'];
  run('cargo', ['clippy', '--locked', '--lib', '--no-deps',
    ...portable.flatMap(name => ['--package', name]), '--', '-Fclippy::disallowed_methods'], {
    env: { ...process.env, CLIPPY_CONF_DIR: join(REPO_ROOT, 'crates/build-support/tests/architecture') },
  });
}

if (import.meta.main && process.argv.includes('--structural')) {
  runArchitectureChecks({ structuralOnly: true });
}
