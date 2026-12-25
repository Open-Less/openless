import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { REPO_ROOT, detectHostPlatform, runCommand } from './context.mjs';

const entryPoints = new Set([
  'openless-desktop', 'openless-linux-desktop', 'openless-linux-runtime',
  'openless-ios-host', 'openless-android-host', 'openless-harmony-host',
]);
const futureHosts = new Set(['openless-android-host', 'openless-harmony-host']);
const retired = ['openless-all', 'apps/desktop/src-tauri', 'platforms/android/frontend'];
const inward = new Map([
  ['openless-build-support', []],
  ['openless-domain', []],
  ['openless-application', ['openless-domain']],
  ['openless-host-profiles', ['openless-core']],
  ['openless-adapters-storage', ['openless-domain', 'openless-application']],
  ['openless-core', ['openless-domain', 'openless-application', 'openless-sync-client', 'micyou-dsp']],
  ['openless-ui', ['openless-core', 'openless-capsule', 'openless-domain', 'openless-application']],
  ['openless-sync-protocol', []],
  ['openless-sync-client', ['openless-application', 'openless-domain', 'openless-sync-protocol']],
  ['openless-macos', ['openless-core', 'openless-domain', 'openless-application']],
  ['openless-windows', ['openless-core', 'openless-domain', 'openless-application']],
  ['openless-remote-tls', []],
  ['openless-linux-native', []],
  ['openless-desktop-audio', ['cpal', 'openless-domain', 'openless-application', 'openless-linux-native']],
  ['openless-asr-supervisor', []],
  ['openless-sherpa-engine', ['openless-asr-supervisor', 'openless-core', 'openless-domain', 'openless-application']],
]);
const domainTech = new Set([
  'tokio', 'reqwest', 'rusqlite', 'rustls', 'cpal', 'gpui', 'windows', 'windows-sys',
  'objc2', 'core-foundation', 'keyring', 'dbus', 'libc',
]);

// Cargo resolves package renames and workspace dependencies for us, including
// target-specific edges on systems other than the one running this check.
export function checkDependencyGraph(metadata) {
  const packages = new Map(metadata.packages.map(pkg => [pkg.name, pkg]));
  const defaults = new Set(metadata.workspace_default_members);
  const graph = new Map();
  for (const pkg of packages.values()) {
    if (defaults.has(pkg.id) && futureHosts.has(pkg.name)) {
      throw new Error('Future host in default build: ' + pkg.name);
    }
    const edges = new Set();
    graph.set(pkg.name, edges);
    for (const dep of pkg.dependencies) {
      if (dep.kind === 'dev') continue;
      const edge = pkg.name + ' -> ' + dep.name;
      if (['openless-domain', 'openless-application', 'openless-sync-protocol'].includes(pkg.name) && domainTech.has(dep.name)) {
        throw new Error('Inner layer depends on infrastructure: ' + edge);
      }
      if (!dep.path) continue;
      if (!packages.has(dep.name)) throw new Error('Unmanaged local dependency: ' + edge);
      if (inward.has(pkg.name) && !inward.get(pkg.name).includes(dep.name)) {
        throw new Error('Outward dependency: ' + edge);
      }
      if (entryPoints.has(dep.name) &&
          !(pkg.name === 'openless-linux-desktop' && dep.name === 'openless-linux-runtime')) {
        throw new Error('Dependency on application entry point: ' + edge);
      }
      if (dep.name === 'openless-ui' && !entryPoints.has(pkg.name)) {
        throw new Error('Host dependency on UI: ' + edge);
      }
      edges.add(dep.name);
    }
  }
  const resolved = new Set();
  const visiting = new Set();
  function visit(name) {
    if (resolved.has(name)) return;
    if (visiting.has(name)) throw new Error('Dependency cycle: ' + [...visiting, name].join(' -> '));
    visiting.add(name);
    for (const target of graph.get(name)) visit(target);
    visiting.delete(name);
    resolved.add(name);
  }
  for (const name of graph.keys()) visit(name);
}

// The shared host profile fixture must use the unit-test instance of Core types.
// Production features and their tests otherwise use ordinary module paths.
export function checkCoreBoundary(file, source) {
  if (/^crates\/(domain|application)\/src\//.test(file) &&
      /\bstd::(?:fs\b|process::Command\b|net::(?:TcpStream|TcpListener|UdpSocket)\b)/.test(source)) {
    throw new Error('Use a host port for infrastructure in ' + file);
  }
  if (!file.startsWith('crates/core/src/')) return;
  const allowFixture = file === 'crates/core/src/lib.rs'
    ? source.replace(/#\[cfg\(test\)\]\s*#\[path\s*=\s*"\.\.\/\.\.\/\.\.\/platforms\/shared\/src\/lib\.rs"\]\s*mod host_profiles;/, '')
    : source;
  if (/#\s*\[\s*path\s*=|\binclude!\s*\(/.test(allowFixture)) {
    throw new Error('Core features must use their owning module directory: ' + file);
  }
}

function checkRepository(files) {
  for (const path of retired) {
    if (files.some(file => file === path || file.startsWith(path + '/'))) throw new Error('Retired product path: ' + path);
  }
  const locks = files.filter(file => /(^|\/)Cargo\.lock$/.test(file) && !file.startsWith('services/'));
  if (locks.length !== 1 || locks[0] !== 'Cargo.lock') {
    throw new Error('Expected one product lockfile at the root, found ' + locks.join(', '));
  }
  const lock = readFileSync(join(REPO_ROOT, 'Cargo.lock'), 'utf8');
  const names = [...lock.matchAll(/^name = "([^"]+)"\r?$/gm)].map(match => match[1]);
  for (const name of ['cpal', 'gpui', 'alsa-sys']) {
    if (names.filter(item => item === name).length !== 1) {
      throw new Error('Expected one locked version of ' + name);
    }
  }
  // Keep the pre-existing host assembly debt visible until its owners move.
  // New crates must use ordinary Rust module or workspace boundaries.
  let legacyPaths = 0;
  for (const file of files) {
    if (/^apps\/ios\/(?:App|Keyboard)\/.*\.swift$/.test(file)) {
      const source = readFileSync(join(REPO_ROOT, file), 'utf8');
      if (/\.refreshable\b|\bUIRefreshControl\b|\bButton\s*\(\s*"(?:刷新|Refresh|立即同步|Sync now)"/.test(source)) {
        throw new Error('Use lifecycle and change events instead of manual refresh: ' + file);
      }
    }
    if (!file.endsWith('.rs') || /^(vendor|services)\//.test(file)) continue;
    const source = readFileSync(join(REPO_ROOT, file), 'utf8');
    checkCoreBoundary(file, source);
    const paths = [...source.matchAll(/\bpath\s*=\s*"([^"]+\.rs)"/g)];
    if (paths.length && !/^(apps\/desktop|crates\/(core|adapters-desktop|desktop-ui)|platforms)\//.test(file)) {
      throw new Error('Cross-directory Rust module in ' + file);
    }
    if (file.endsWith('/permissions.rs') && /(?:\bbuild_input_stream(?:_raw)?\s*(?:::\s*<|\()|\bprobe_input_stream\s*\(|\btccutil\b)/.test(source)) {
      throw new Error('Permission queries must not record audio or reset user choices: ' + file);
    }
    if (file.startsWith('crates/desktop-ui/src/') && !/\/(bench|overlay_selftest)\.rs$/.test(file)) {
      if (/MenuItem::action\s*\(\s*"Refresh"|KeyBinding::new\s*\([^;]*?,\s*Refresh\s*,|"cloudSyncE2ee\.(?:refresh|syncNow)"/.test(source)) {
        throw new Error('Use desktop events instead of manual refresh: ' + file);
      }
      if (/\b(?:std::(?:fs\b|process::Command\b)|fs_ops::|tempfile::)/.test(source)) {
        throw new Error('Use the application file or host ports from the desktop UI: ' + file);
      }
      if (/\bunsafe\s+(?:\{|extern\b|fn\b)/.test(source) &&
          !/\/(?:access\/platform|window_manager\/(?:macos|windows|linux))\.rs$/.test(file)) {
        throw new Error('Native calls belong to platform adapters, not desktop views: ' + file);
      }
    }
    legacyPaths += paths.length;
  }
  if (legacyPaths > 58) throw new Error('Legacy Rust module references grew to ' + legacyPaths);
  process.stdout.write('[arch] Legacy path references remaining: ' + legacyPaths + '\n');
}

export function runArchitectureChecks({ dryRun = false, structuralOnly = false } = {}) {
  const run = (tool, args, opts = {}) => runCommand(tool, args, { dryRun, ...opts });
  const metadata = run('cargo', ['metadata', '--format-version', '1', '--locked', '--offline', '--no-deps'], { capture: true });
  const files = run('git', ['ls-files', '--cached', '--others', '--exclude-standard', '-z'], { capture: true });
  if (!dryRun) {
    const workspace = JSON.parse(metadata.stdout);
    if (resolve(workspace.workspace_root) !== resolve(REPO_ROOT)) throw new Error('Unexpected root workspace');
    checkDependencyGraph(workspace);
    checkRepository(files.stdout.split('\0').filter(file => file && existsSync(join(REPO_ROOT, file))));
    process.stdout.write('[arch] Checked ' + workspace.workspace_members.length + ' workspace packages\n');
  }
  run('python3', ['scripts/check-vendor.py']);
  run('python3', ['scripts/sync-micyou.py', '--verify']);
  if (structuralOnly) return;
  // Keep end-of-maintenance notices visible without downgrading vulnerabilities.
  run('cargo', ['deny', '--locked', 'check', '--warn', 'unmaintained']);
  const host = detectHostPlatform();
  const packages = ['openless-build-support', 'openless-domain', 'openless-application', 'openless-adapters-storage', 'openless-host-profiles', 'openless-core', 'openless-ask-host', 'openless-capsule',
    'openless-sync-protocol', 'openless-sync-client', 'openless-desktop-audio', 'openless-asr-supervisor', 'openless-sherpa-engine', 'openless-remote-tls'];
  if (host === 'macos' || host === 'windows') {
    packages.push('openless-' + host);
    packages.push('openless-desktop-host', 'openless-desktop', 'openless-ui');
    if (host === 'macos') packages.push('openless-ios-host');
  } else if (host === 'linux') {
    packages.push('openless-linux-native', 'openless-linux-host', 'openless-linux-runtime', 'openless-linux-desktop', 'openless-ui');
  }
  run('cargo', ['clippy', '--locked', '--all-targets', '--no-deps',
    ...packages.flatMap(name => ['--package', name]), '--', '-D', 'warnings']);
}
