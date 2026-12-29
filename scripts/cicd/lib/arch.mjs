import { existsSync, lstatSync, readFileSync, realpathSync } from 'node:fs';
import { dirname, isAbsolute, join, posix, relative, resolve, sep } from 'node:path';
import { REPO_ROOT, detectHostPlatform, runCommand } from './context.mjs';

const entryPoints = new Set([
  'openless-desktop', 'openless-linux-desktop', 'openless-linux-runtime',
  'openless-ios-host', 'openless-android-host', 'openless-harmony-host',
]);
const futureHosts = new Set(['openless-android-host', 'openless-harmony-host']);
const retired = ['openless-all', 'apps/desktop/src-tauri', 'platforms/android/frontend'];
const inward = new Map([
  // Build & foundation crates
  ['openless-build-support', []],
  ['cpal', []],
  ['micyou-infer', []],
  ['micyou-dsp', ['micyou-infer']],
  ['openless-remote-tls', []],
  ['openless-linux-native', []],
  ['openless-asr-supervisor', []],
  // Inner layers, storage & shared core
  ['openless-domain', []],
  ['openless-application', ['openless-domain']],
  ['openless-sync-protocol', []],
  ['openless-sync-client', ['openless-application', 'openless-domain', 'openless-sync-protocol']],
  ['openless-adapters-storage', ['openless-domain', 'openless-application']],
  ['openless-core', ['openless-domain', 'openless-application', 'openless-sync-client', 'micyou-dsp']],
  // Shared host helpers
  ['openless-host-profiles', ['openless-core']],
  ['openless-capsule', ['openless-core']],
  ['openless-ask-host', ['openless-core']],
  ['openless-desktop-audio', ['cpal', 'openless-domain', 'openless-application', 'openless-linux-native']],
  ['openless-desktop-host', ['openless-capsule', 'openless-core', 'openless-remote-tls']],
  ['openless-sherpa-engine', ['openless-asr-supervisor', 'openless-core', 'openless-domain', 'openless-application']],
  // UI layer
  ['openless-ui', ['openless-core', 'openless-capsule', 'openless-domain', 'openless-application']],
  // OS-isolated platform adapters
  ['openless-macos', ['openless-core', 'openless-domain', 'openless-application']],
  ['openless-windows', ['openless-core', 'openless-domain', 'openless-application']],
  ['openless-linux-host', [
    'cpal', 'openless-adapters-storage', 'openless-build-support', 'openless-core',
    'openless-desktop-audio', 'openless-desktop-host', 'openless-host-profiles',
    'openless-linux-native', 'openless-sherpa-engine',
  ]],
  ['openless-linux-runtime', [
    'openless-application', 'openless-ask-host', 'openless-asr-supervisor',
    'openless-core', 'openless-desktop-host', 'openless-linux-host', 'openless-sherpa-engine',
  ]],
  // Application composition roots
  ['openless-ios-host', ['openless-adapters-storage', 'openless-core', 'openless-host-profiles']],
  ['openless-android-host', ['openless-adapters-storage', 'openless-core', 'openless-host-profiles']],
  ['openless-harmony-host', ['openless-adapters-storage', 'openless-core', 'openless-host-profiles']],
  ['openless-desktop', [
    'cpal', 'openless-adapters-storage', 'openless-asr-supervisor', 'openless-build-support',
    'openless-core', 'openless-desktop-audio', 'openless-desktop-host', 'openless-host-profiles',
    'openless-macos', 'openless-remote-tls', 'openless-sherpa-engine', 'openless-ui', 'openless-windows',
  ]],
  ['openless-linux-desktop', [
    'cpal', 'openless-core', 'openless-desktop-audio', 'openless-desktop-host',
    'openless-linux-host', 'openless-linux-runtime', 'openless-ui',
  ]],
]);
const innerLayers = new Set(['openless-domain', 'openless-application', 'openless-sync-protocol']);
// Legacy renderer bans (wry/tauri/webkit2gtk/egui/etc.) are owned by
// scripts/contracts/repo-docs-and-boundaries-contract.test.mjs.
const domainTech = new Set([
  'tokio', 'async-std', 'smol', 'jni', 'jni-sys', 'ndk', 'ndk-sys', 'android-activity',
  'reqwest', 'hyper', 'axum', 'ureq', 'rustls', 'native-tls', 'openssl',
  'rusqlite', 'sqlx', 'sled', 'redb', 'tempfile', 'cpal',
  'gpui', 'gpui-component', 'tray-icon',
  'windows', 'windows-sys', 'windows-core', 'winreg',
  'objc2', 'core-foundation', 'security-framework', 'keyring', 'dbus', 'zbus', 'libc', 'nix',
]);
const uiCrates = new Set(['gpui', 'gpui-component']);
const uiAllowed = new Set(['openless-ui']);
const platformTargets = new Map([
  ['openless-macos', 'macos'],
  ['openless-windows', 'windows'],
  ['openless-linux-native', 'linux'],
]);
const MAX_MODULE_PATHS = 33;
const CORE_HOST_PROFILES_FIXTURE =
  /#\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*#\[\s*path\s*=\s*"\.\.\/\.\.\/\.\.\/platforms\/shared\/src\/lib\.rs"\s*\]\s*mod\s+host_profiles\s*;/;
const PATH_ATTR_RE =
  /#!?\[\s*(?:cfg_attr\s*\([^[\]]*,\s*)?path\s*=\s*(?:r(#*)"([\s\S]*?)"\1|"((?:[^"\\]|\\.)*)")/g;
const OUT_DIR_INCLUDE_RE =
  /\binclude\s*!\s*\(\s*concat\s*!\s*\(\s*env\s*!\s*\(\s*"OUT_DIR"\s*\)\s*,\s*"\/((?:(?!\.\.)[^"\\])*)"\s*,?\s*\)\s*\)/g;

// Lightweight source-guard helpers (Cargo metadata remains the authoritative
// dependency boundary). Comments are stripped while quoted strings stay intact.
// Nested block comments, raw-string comment markers, and exotic macro rewrites
// are intentionally out of scope.
function stripComments(source) {
  return source.replace(/("(?:\\.|[^"\\])*")|\/\/[^\n]*|\/\*[\s\S]*?\*\//g, (m, str) => str || ' ');
}

function isWithinDir(root, candidate) {
  const rel = relative(resolve(root), resolve(candidate));
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel));
}

function hasExactTargetOsGate(target, os) {
  if (typeof target !== 'string') return false;
  const expr = target.trim();
  const osAtom = os === 'windows' ? '(?:target_os\\s*=\\s*"windows"|windows)' : 'target_os\\s*=\\s*"' + os + '"';
  if (new RegExp('^cfg\\(\\s*' + osAtom + '\\s*\\)$').test(expr)) return true;
  if (!/^cfg\(\s*all\s*\([\s\S]*\)\s*\)$/.test(expr)) return false;
  const inner = expr.replace(/^cfg\(\s*all\s*\(/, '').replace(/\)\s*\)$/, '');
  return !/\b(?:any|not)\s*\(/.test(inner) &&
    inner.split(',').some(clause => new RegExp('^\\s*' + osAtom + '\\s*$').test(clause));
}

const INNER_NET_DENY = '(?:\\*|\\b(?:TcpStream|TcpListener|UdpSocket|ToSocketAddrs|self)\\b)';

function hasInnerStdIo(code) {
  if (new RegExp('\\bstd::(?:fs\\b|process\\b|env\\b|os::unix::net\\b|net::' + INNER_NET_DENY + ')').test(code)) {
    return true;
  }
  for (const [, clause] of code.matchAll(/\buse\s+(?:::\s*)?std::([^;]+);/g)) {
    if (/\b(?:fs|process|env)\b|\bos::unix::net\b/.test(clause)) return true;
    if (new RegExp('\\bnet::(?:\\{[^}]*)?' + INNER_NET_DENY).test(clause)) return true;
    if (/\bnet\s*(?:[,;}]|as\b|$)/.test(clause)) return true;
  }
  return false;
}

function hasUiIo(code) {
  if (/\b(?:std::(?:fs|process|net)\b|tokio::(?:fs|process|net)\b|async_std::(?:fs|net)\b|fs_ops::|tempfile::)/.test(code)) {
    return true;
  }
  for (const [, root, clause] of code.matchAll(/\buse\s+(?:::\s*)?(std|tokio|async_std)::([^;]+);/g)) {
    if ((root === 'async_std' ? /\b(?:fs|net)\b/ : /\b(?:fs|process|net)\b/).test(clause)) return true;
  }
  return false;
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

// Cargo resolves package renames and workspace dependencies for us, including
// target-specific edges on systems other than the one running this check.
export function checkDependencyGraph(metadata) {
  const packages = new Map(metadata.packages.map(pkg => [pkg.name, pkg]));
  const defaults = new Set(metadata.workspace_default_members);
  const workspaceRoot = metadata.workspace_root ? resolve(metadata.workspace_root) : null;
  const graph = new Map();
  for (const pkg of packages.values()) {
    if (workspaceRoot && pkg.manifest_path && !isWithinDir(workspaceRoot, pkg.manifest_path)) {
      throw new Error('Workspace package escapes root: ' + pkg.name + ' (' + pkg.manifest_path + ')');
    }
    if (workspaceRoot && !inward.has(pkg.name)) {
      throw new Error('Unclassified workspace package (add it to inward in scripts/cicd/lib/arch.mjs): ' + pkg.name);
    }
    if (defaults.has(pkg.id) && futureHosts.has(pkg.name)) {
      throw new Error('Future host in default build: ' + pkg.name);
    }
    // Cargo exposes renamed dependency features as "alias/feature" (or "alias?/feature").
    const forwarded = new Set(Object.values(pkg.features ?? {}).flat());
    if (pkg.name === 'openless-sync-client' && forwarded.has('test-loopback')) {
      throw new Error('Do not include test-loopback in another sync feature');
    }
    const edges = new Set();
    graph.set(pkg.name, edges);
    for (const dep of pkg.dependencies) {
      const edge = pkg.name + ' -> ' + dep.name;
      if (dep.name === 'openless-sync-client' && dep.kind !== 'dev') {
        const key = dep.rename ?? dep.name;
        if (dep.features?.includes('test-loopback') || forwarded.has(key + '/test-loopback') ||
            forwarded.has(key + '?/test-loopback')) {
          throw new Error('Reserve test-loopback for dev dependencies: ' + edge);
        }
      }
      if (dep.kind !== 'dev' && innerLayers.has(pkg.name) && domainTech.has(dep.name)) {
        throw new Error('Inner layer depends on infrastructure: ' + edge);
      }
      if (dep.name === 'chrono') throw new Error('Use Jiff and the stored timestamp contract: ' + edge);
      if (uiCrates.has(dep.name) && !uiAllowed.has(pkg.name)) {
        throw new Error('Non-UI package depends on UI framework: ' + edge);
      }
      if (!dep.path && packages.has(dep.name) && dep.name.startsWith('openless-')) {
        throw new Error('Use the workspace implementation for ' + edge);
      }
      if (dep.path) {
        if (!packages.has(dep.name)) throw new Error('Unmanaged local dependency: ' + edge);
        if (workspaceRoot && !isWithinDir(workspaceRoot, dep.path)) {
          throw new Error('Local dependency escapes workspace root: ' + edge);
        }
        const targetPkg = packages.get(dep.name);
        if (workspaceRoot && targetPkg.manifest_path &&
            resolve(dep.path) !== resolve(dirname(targetPkg.manifest_path))) {
          throw new Error('Local dependency path mismatch: ' + edge);
        }
      } else if (dep.source === null) {
        throw new Error('Unmanaged local dependency without path: ' + edge);
      }
      if (entryPoints.has(dep.name) &&
          !(pkg.name === 'openless-linux-desktop' && dep.name === 'openless-linux-runtime')) {
        throw new Error('Dependency on application entry point: ' + edge);
      }
      if (dep.name === 'openless-ui' && !entryPoints.has(pkg.name)) {
        throw new Error('Host dependency on UI: ' + edge);
      }
      if (dep.kind === 'dev' || !dep.path) continue;
      if (inward.has(pkg.name) && !inward.get(pkg.name).includes(dep.name)) {
        throw new Error('Outward dependency: ' + edge);
      }
      const requiredOs = platformTargets.get(dep.name);
      if (requiredOs && !hasExactTargetOsGate(dep.target, requiredOs)) {
        throw new Error('Cross-platform dependency missing cfg(target_os = "' + requiredOs + '"): ' + edge);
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
  const normalized = file.replaceAll('\\', '/');
  const code = stripComments(source);
  if (/^crates\/(domain|application|sync-protocol)\/src\//.test(normalized) && hasInnerStdIo(code)) {
    throw new Error('Use a host port for infrastructure in ' + normalized);
  }
  if (/^(?:apps\/desktop\/src|platforms\/(?:android\/rust|harmony\/rust|ios-host|linux\/host)\/src)\//.test(normalized) &&
      /\bPreferencesStore\s*::\s*(?:open(?:_with_profile(?:_defaults)?)?|fallback(?:_with_profile)?)\s*\(/.test(code)) {
    throw new Error('Use the data-directory preferences scope in ' + normalized);
  }
  if (!normalized.startsWith('crates/core/src/')) return;
  const body = normalized === 'crates/core/src/lib.rs'
    ? code.replace(CORE_HOST_PROFILES_FIXTURE, '')
    : code;
  if (new RegExp(PATH_ATTR_RE.source).test(body) || /\binclude\s*!\s*[(\[{]/.test(body)) {
    throw new Error('Core features must use their owning module directory: ' + normalized);
  }
}

export function checkSourceBoundaries(file, source, { repoRoot = REPO_ROOT, packageRoots = [] } = {}) {
  const normalized = file.replaceAll('\\', '/');
  checkCoreBoundary(normalized, source);
  const code = stripComments(source);
  if (/\binclude\s*!\s*[(\[{]/.test(code.replace(OUT_DIR_INCLUDE_RE, ''))) {
    throw new Error('Disallowed include! outside OUT_DIR in ' + normalized);
  }

  let modulePaths = 0;
  let crossCratePaths = 0;
  const owner = packageRoots.length > 0 ? findOwningPackage(normalized, packageRoots) : null;
  for (const match of code.matchAll(PATH_ATTR_RE)) {
    modulePaths += 1;
    const target = (match[2] ?? match[3]).replaceAll('\\', '/');
    if (isAbsolute(target) || /^[A-Za-z]:\//.test(target)) {
      throw new Error('Absolute Rust module path in ' + normalized + ': ' + target);
    }
    const resolvedRel = posix.normalize(posix.join(posix.dirname(normalized), target));
    if (resolvedRel === '..' || resolvedRel.startsWith('../')) {
      throw new Error('Rust module path escapes repository root in ' + normalized + ': ' + target);
    }
    if (/^(?:vendor|services)(?:\/|$)/.test(resolvedRel)) {
      throw new Error('Rust module path enters excluded tree in ' + normalized + ': ' + resolvedRel);
    }
    const resolvedFull = join(repoRoot, resolvedRel);
    if (existsSync(resolvedFull) && existsSync(repoRoot) &&
        !isWithinDir(realpathSync(repoRoot), realpathSync(resolvedFull))) {
      throw new Error('Rust module path escapes repository via symlink in ' + normalized + ': ' + target);
    }
    if (packageRoots.length > 0) {
      const targetOwner = findOwningPackage(resolvedRel, packageRoots);
      if (!owner || !targetOwner || owner !== targetOwner) {
        const hostFixture = normalized === 'crates/core/src/lib.rs' &&
          owner === 'openless-core' && targetOwner === 'openless-host-profiles' &&
          resolvedRel === 'platforms/shared/src/lib.rs' && CORE_HOST_PROFILES_FIXTURE.test(code);
        if (!hostFixture) throw new Error('Cross-crate Rust module path in ' + normalized + ' -> ' + resolvedRel);
        crossCratePaths += 1;
      }
    } else if (target.includes('..') &&
        !/^(apps\/desktop|crates\/(core|adapters-desktop|desktop-ui)|platforms)\//.test(normalized)) {
      throw new Error('Cross-directory Rust module in ' + normalized);
    }
    if (!existsSync(resolvedFull)) {
      throw new Error('Missing Rust module in ' + normalized + ' -> ' + resolvedRel);
    }
  }

  if (/(?:^|\/)permissions(?:\/.*)?\.rs$/.test(normalized) &&
      /(?:\bbuild_input_stream(?:_raw)?\s*(?:::\s*<|\()|\bprobe_input_stream\s*\(|\btccutil\b)/.test(code)) {
    throw new Error('Permission queries must not record audio or reset user choices: ' + normalized);
  }
  if (normalized.startsWith('crates/desktop-ui/src/') && !/\/(bench|overlay_selftest)\.rs$/.test(normalized)) {
    if (/MenuItem::action\s*\(\s*"Refresh"|KeyBinding::new\s*\([^;]*?,\s*Refresh\s*,|"(?:[\w.-]*[Ss]ync\w*|[Ww]eb[Dd][Aa][Vv])\.(?:refresh|syncNow)"/.test(code)) {
      throw new Error('Use desktop events instead of manual refresh: ' + normalized);
    }
    if (hasUiIo(code)) {
      throw new Error('Use the application file or host ports from the desktop UI: ' + normalized);
    }
    if (/\b(?:unsafe\s+(?:\{|extern\b|fn\b|impl\b|trait\b)|extern\s+")/.test(code) &&
        !/\/(?:access\/platform|window_manager\/(?:macos|windows|windows\/hit_test|linux))\.rs$/.test(normalized)) {
      throw new Error('Native calls belong to platform adapters, not desktop views: ' + normalized);
    }
  }

  return { modulePaths, crossCratePaths, owner };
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
  const lock = readFileSync(join(repoRoot, 'Cargo.lock'), 'utf8');
  const names = [...lock.matchAll(/^name = "([^"]+)"\r?$/gm)].map(match => match[1]);
  for (const name of ['cpal', 'gpui', 'alsa-sys', 'axum']) {
    if (names.filter(item => item === name).length !== 1) {
      throw new Error('Expected one locked version of ' + name);
    }
  }
  let modulePaths = 0;
  let crossCrateTotal = 0;
  for (const file of files) {
    if (/^(apps|crates|platforms)\//.test(file)) checkSourceLink(repoRoot, file, packageRoots);
    if (/^apps\/ios\/(?:App|Keyboard)\/.*\.swift$/.test(file)) {
      const source = readFileSync(join(repoRoot, file), 'utf8');
      if (/\.refreshable\b|\bUIRefreshControl\b|\bButton\s*\(\s*"(?:刷新|Refresh|立即同步|Sync now)"/.test(source)) {
        throw new Error('Use lifecycle and change events instead of manual refresh: ' + file);
      }
    }
    if (!file.endsWith('.rs') || /^(vendor|services)\//.test(file)) continue;
    const result = checkSourceBoundaries(file, readFileSync(join(repoRoot, file), 'utf8'), { repoRoot, packageRoots });
    modulePaths += result.modulePaths;
    crossCrateTotal += result.crossCratePaths;
  }
  if (modulePaths > MAX_MODULE_PATHS) throw new Error('Rust module path references grew to ' + modulePaths);
  process.stdout.write(`[arch] Explicit module paths: ${modulePaths}, cross-package test fixtures: ${crossCrateTotal}\n`);
}

export function runArchitectureChecks({ dryRun = false, structuralOnly = false } = {}) {
  const run = (tool, args, opts = {}) => runCommand(tool, args, { dryRun, ...opts });
  const metadata = run('cargo', ['metadata', '--format-version', '1', '--locked', '--offline', '--no-deps'], { capture: true });
  const files = run('git', ['ls-files', '--cached', '--others', '--exclude-standard', '-z'], { capture: true });
  if (!dryRun) {
    const workspace = JSON.parse(metadata.stdout);
    const root = resolve(workspace.workspace_root);
    if (root !== resolve(REPO_ROOT)) throw new Error('Unexpected root workspace');
    checkDependencyGraph(workspace);
    const packageRoots = workspace.packages
      .map(pkg => ({ name: pkg.name, dir: relative(root, dirname(pkg.manifest_path)).replaceAll('\\', '/') }))
      .sort((a, b) => b.dir.length - a.dir.length);
    checkRepository(files.stdout.split('\0').filter(file => file && lstatSync(join(REPO_ROOT, file), { throwIfNoEntry: false })), {
      repoRoot: REPO_ROOT,
      packageRoots,
    });
    process.stdout.write('[arch] Checked ' + workspace.workspace_members.length + ' workspace packages\n');
  }
  run('python3', ['scripts/check-vendor.py']);
  run('python3', ['scripts/sync-micyou.py', '--verify']);
  if (structuralOnly) return;
  run('cargo', ['deny', '--workspace', '--locked', 'check']);
  const host = detectHostPlatform();
  const packages = ['openless-build-support', 'openless-domain', 'openless-application', 'openless-adapters-storage', 'openless-host-profiles', 'openless-core', 'openless-ask-host', 'openless-capsule',
    'openless-sync-protocol', 'openless-sync-client', 'openless-desktop-audio', 'openless-desktop-host',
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
}

if (import.meta.main && process.argv.includes('--structural')) {
  runArchitectureChecks({ structuralOnly: true });
}
