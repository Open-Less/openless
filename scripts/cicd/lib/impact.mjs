import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, posix, relative } from 'node:path';
import { REPO_ROOT, runCommand } from './context.mjs';

const WORKSPACE_MANIFESTS = [
  'openless-all/app/Cargo.toml',
  'openless-all/app/src-tauri/Cargo.toml',
  'openless-all/app/crates/openless-tauri-shared/Cargo.toml',
  'openless-all/app/vendor/cpal/Cargo.toml',
  'openless-all/macos/src-tauri/Cargo.toml',
  'openless-all/macos/native-capsule/Cargo.toml',
  'openless-all/windows/src-tauri/Cargo.toml',
  'openless-all/windows/native-capsule/Cargo.toml',
];

// Root crate directories per platform (using directory keys avoids collisions
// when split crates share a package name such as openless-native-capsule).
const PLATFORM_ROOT_DIRS = {
  macos: ['openless-all/macos/src-tauri', 'openless-all/macos/native-capsule'],
  windows: ['openless-all/windows/src-tauri', 'openless-all/windows/native-capsule'],
  android: ['openless-all/app/src-tauri'],
  linux: ['openless-all/linux/host', 'openless-all/linux/web'],
  harmony: ['openless-all/harmony/rust'],
};

const PLATFORM_TARGET_OS = {
  macos: 'macos',
  windows: 'windows',
  android: 'android',
  linux: 'linux',
  harmony: 'ohos',
};

const CAPSULE_PACKAGES = new Set(['openless-capsule', 'openless-native-capsule']);

function toPosixPath(p) {
  return p.replace(/\\/g, '/');
}

function splitTopLevel(inner) {
  const terms = [];
  let depth = 0;
  let current = '';
  for (const ch of inner) {
    if (ch === '(') depth += 1;
    if (ch === ')') depth -= 1;
    if (ch === ',' && depth === 0) {
      if (current.trim()) terms.push(current.trim());
      current = '';
      continue;
    }
    current += ch;
  }
  if (current.trim()) terms.push(current.trim());
  return terms;
}

function evaluateCfgTri(expression, targetOs) {
  const text = String(expression ?? '').trim();
  if (!text) return true;
  const body =
    text.startsWith('cfg(') && text.endsWith(')') ? text.slice(4, -1).trim() : text;
  const call = /^(any|all|not)\(([\s\S]*)\)$/.exec(body);
  if (call) {
    const [, op, inner] = call;
    const terms = splitTopLevel(inner).map((t) => evaluateCfgTri(t, targetOs));
    if (op === 'any') {
      if (terms.includes(true)) return true;
      if (terms.includes('unknown')) return 'unknown';
      return false;
    }
    if (op === 'all') {
      if (terms.includes(false)) return false;
      if (terms.includes('unknown')) return 'unknown';
      return true;
    }
    const child = terms[0] ?? 'unknown';
    if (child === 'unknown') return 'unknown';
    return !child;
  }
  if (body === 'unix') {
    return ['macos', 'linux', 'android', 'ohos', 'ios'].includes(targetOs);
  }
  if (body === 'windows') {
    return targetOs === 'windows';
  }
  const osMatch = /^target_os\s*=\s*"([^"]+)"$/.exec(body);
  if (osMatch) return osMatch[1] === targetOs;
  return 'unknown';
}

export function evaluateCfg(expression, targetOs) {
  return evaluateCfgTri(expression, targetOs) !== false;
}

function parseWorkspaceMembers(tomlText) {
  const clean = tomlText
    .replace(/\r\n/g, '\n')
    .replace(/^\s*#.*$/gm, '');
  const membersMatch = /\[workspace\][\s\S]*?members\s*=\s*\[([\s\S]*?)\]/.exec(clean);
  if (!membersMatch) return [];
  return [...membersMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

function parseCargoPackageAndPathDeps(manifestRelPath, repoRoot) {
  const absPath = join(repoRoot, manifestRelPath);
  if (!existsSync(absPath)) return null;
  const raw = readFileSync(absPath, 'utf8').replace(/\r\n/g, '\n');
  const lines = raw.split('\n');

  let currentSection = '';
  let packageName = null;
  const pathDeps = [];
  const manifestDirRel = toPosixPath(dirname(manifestRelPath));

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i].replace(/#.*$/, '').trim();
    if (!line) continue;
    const sectionMatch = /^\[([^\]]+)\]$/.exec(line);
    if (sectionMatch) {
      currentSection = sectionMatch[1].trim();
      continue;
    }
    if (currentSection === 'package' && !packageName) {
      const nameMatch = /^name\s*=\s*"([^"]+)"$/.exec(line);
      if (nameMatch) packageName = nameMatch[1];
      continue;
    }

    const isDepSection =
      currentSection === 'dependencies' ||
      currentSection === 'dev-dependencies' ||
      currentSection === 'build-dependencies' ||
      /^(?:dev-|build-)?dependencies\.[^.]+$/.test(currentSection) ||
      /^target\..+\.(?:dev-|build-)?dependencies(?:\..+)?$/.test(currentSection);
    if (!isDepSection) continue;

    let targetGuard = null;
    const targetMatch = /^target\.(?:'([^']+)'|"([^"]+)"|([^.]+))\.(?:dev-|build-)?dependencies/.exec(
      currentSection,
    );
    if (targetMatch) {
      targetGuard = targetMatch[1] || targetMatch[2] || targetMatch[3] || null;
    }

    let combined = line;
    if (combined.includes('{') && !combined.includes('}')) {
      while (i + 1 < lines.length && !combined.includes('}')) {
        i += 1;
        combined += ` ${lines[i].replace(/#.*$/, '').trim()}`;
      }
    }

    const pathMatch = /\bpath\s*=\s*"([^"]+)"/.exec(combined);
    if (pathMatch) {
      const depDir = posix.normalize(posix.join(manifestDirRel, toPosixPath(pathMatch[1])));
      pathDeps.push({ depDir, target: targetGuard });
    }
  }

  if (!packageName) return null;
  return {
    name: packageName,
    dir: manifestDirRel,
    manifest: toPosixPath(manifestRelPath),
    pathDeps,
  };
}

export function buildRustWorkspaceGraph(repoRoot = REPO_ROOT) {
  const manifestPaths = new Set();
  for (const wsRel of WORKSPACE_MANIFESTS) {
    const absWs = join(repoRoot, wsRel);
    if (!existsSync(absWs)) continue;
    const text = readFileSync(absWs, 'utf8');
    const members = parseWorkspaceMembers(text);
    if (members.length > 0) {
      const baseDir = toPosixPath(dirname(wsRel));
      for (const member of members) {
        manifestPaths.add(posix.normalize(posix.join(baseDir, member, 'Cargo.toml')));
      }
    }
    if (/\[package\]/.test(text)) {
      manifestPaths.add(wsRel);
    }
  }

  const packagesByDir = new Map();
  for (const manifestRel of manifestPaths) {
    const parsed = parseCargoPackageAndPathDeps(manifestRel, repoRoot);
    if (!parsed) continue;
    packagesByDir.set(parsed.dir, parsed);
  }

  const edgesByDir = new Map();
  for (const [dir, pkg] of packagesByDir) {
    const resolved = [];
    for (const dep of pkg.pathDeps) {
      if (packagesByDir.has(dep.depDir)) {
        resolved.push({ dir: dep.depDir, target: dep.target });
      }
    }
    edgesByDir.set(dir, resolved);
  }

  const closures = new Map();
  const closureDirs = new Map();
  for (const [platform, rootDirs] of Object.entries(PLATFORM_ROOT_DIRS)) {
    const targetOs = PLATFORM_TARGET_OS[platform];
    const visitedDirs = new Set();
    const visitedNames = new Set();
    const queue = [...rootDirs];
    while (queue.length > 0) {
      const currentDir = queue.pop();
      const pkg = packagesByDir.get(currentDir);
      if (visitedDirs.has(currentDir) || !pkg) continue;
      visitedDirs.add(currentDir);
      visitedNames.add(pkg.name);
      for (const edge of edgesByDir.get(currentDir) ?? []) {
        if (!packagesByDir.has(edge.dir)) continue;
        if (!evaluateCfg(edge.target, targetOs)) continue;
        queue.push(edge.dir);
      }
    }
    closureDirs.set(platform, visitedDirs);
    closures.set(platform, visitedNames);
  }

  return { packagesByDir, edgesByDir, closures, closureDirs };
}

function isProseOrMeta(file) {
  return (
    file.endsWith('.md') ||
    file.startsWith('docs/') ||
    file.startsWith('assets/people/') ||
    file.startsWith('.github/ISSUE_TEMPLATE/') ||
    /(^|\/)(LICENSE|NOTICE)$/.test(file)
  );
}

function isGlobalBuildOrWorkflow(file) {
  return (
    file === 'VERSION' ||
    file === 'build' ||
    file === 'build.cmd' ||
    file.startsWith('.github/') ||
    file.startsWith('scripts/') ||
    file === 'openless-all/app/Cargo.toml' ||
    file === 'openless-all/app/Cargo.lock' ||
    file.startsWith('openless-all/app/contract/')
  );
}

function isFrontendSurface(file) {
  return (
    file.startsWith('openless-all/android/frontend/') ||
    file.startsWith('openless-all/app/ask-window/') ||
    /^openless-all\/app\/(src\/|public\/|e2e\/|assets\/)/.test(file) ||
    /^openless-all\/app\/(index\.html|package\.json|package-lock\.json|vite\.config\.[^/]+|tsconfig[^/]*\.json|playwright[^/]*)$/.test(
      file,
    ) ||
    /^openless-all\/app\/scripts\/[^/]+\.test\.(mjs|js|ts)$/.test(file)
  );
}

function isAndroidInstrumentationSurface(file) {
  return (
    file.startsWith('openless-all/android/') ||
    file.startsWith('openless-all/app/mobile-ime/') ||
    file === 'openless-all/app/scripts/build-mobile-rime.py' ||
    file === 'openless-all/app/scripts/ime-assets.py' ||
    file.startsWith('openless-all/app/src-tauri/src/android/') ||
    file === 'openless-all/app/src-tauri/src/mobile_runtime.rs' ||
    file === 'openless-all/app/src-tauri/src/credential_store.rs'
  );
}

function findOwnerPackage(file, graph) {
  let best = null;
  for (const pkg of graph.packagesByDir.values()) {
    if (file === pkg.manifest || file.startsWith(`${pkg.dir}/`)) {
      if (!best || pkg.dir.length > best.dir.length) {
        best = pkg;
      }
    }
  }
  return best;
}

const ALL_CORE_AREAS = [
  'frontend',
  'macos',
  'windows',
  'android',
  'harmony',
  'linux',
  'capsule',
];

export function classifyFileImpact(rawFile, graph) {
  return classifyWithLazyGraph(rawFile, () => graph);
}

function classifyWithLazyGraph(rawFile, getGraph) {
  const file = toPosixPath(rawFile.trim());
  if (!file || isProseOrMeta(file)) return new Set();
  if (file === 'Casks/openless.rb') return new Set();
  if (file.startsWith('experiments/iced-windows/')) return new Set(['iced_windows']);
  if (isGlobalBuildOrWorkflow(file)) {
    return new Set([...ALL_CORE_AREAS, 'android_emulator']);
  }
  // These source modules are shared through Host assembly (including Core's
  // cross-platform compatibility tests), not represented by Cargo path deps.
  if (file.startsWith('openless-all/app/hosts/') ||
      /^openless-all\/(macos\/src-tauri|windows\/src-tauri|linux\/host|android\/rust|harmony\/rust)\/src\/platform_profile\.rs$/.test(file) ||
      /^openless-all\/linux\/host\/src\/app_catalog(?:_tests)?\.rs$/.test(file) ||
      file === 'openless-all/macos/src-tauri/src/newline_policy.rs' ||
      file === 'openless-all/windows/src-tauri/src/keyboard_policy.rs') {
    return new Set([...ALL_CORE_AREAS, 'android_emulator']);
  }
  // Keep iOS-only changes out of the general CI plan.
  if (file.startsWith('openless-all/ios/')) {
    return new Set();
  }
  if (file.startsWith('openless-all/linux/')) {
    if (file === 'openless-all/linux/host/package-revision') {
      return new Set(['linux', 'harmony', 'android']);
    }
    return new Set(['linux']);
  }
  if (file.startsWith('openless-all/macos/')) {
    const out = new Set(['frontend', 'macos']);
    if (file.startsWith('openless-all/macos/native-capsule/')) {
      out.add('capsule');
    }
    return out;
  }
  if (file.startsWith('openless-all/windows/')) {
    const out = new Set(['frontend', 'windows']);
    if (file.startsWith('openless-all/windows/native-capsule/')) {
      out.add('capsule');
    }
    return out;
  }
  if (file.startsWith('openless-all/harmony/')) {
    return new Set(['frontend', 'harmony']);
  }
  if (file.startsWith('openless-all/app/mobile-ime/') || file === 'openless-all/app/scripts/build-mobile-rime.py' || file === 'openless-all/app/scripts/ime-assets.py') {
    return new Set(['android', 'android_emulator', 'harmony']);
  }
  if (file.startsWith('openless-all/android/') && !isFrontendSurface(file)) {
    return new Set(['frontend', 'android', 'android_emulator']);
  }
  if (file.startsWith('openless-all/app/vendor/tauri-runtime-wry/')) {
    return new Set(['frontend', 'macos', 'windows', 'android']);
  }

  const reached = new Set();
  if (isFrontendSurface(file)) {
    for (const area of ['frontend', 'macos', 'windows', 'harmony', 'android', 'linux']) {
      reached.add(area);
    }
  }
  if (isAndroidInstrumentationSurface(file)) {
    reached.add('android');
    reached.add('android_emulator');
  }

  const graph = getGraph();
  const owner = findOwnerPackage(file, graph);
  if (owner) {
    if (CAPSULE_PACKAGES.has(owner.name)) reached.add('capsule');
    for (const [platform, dirSet] of graph.closureDirs) {
      if (dirSet.has(owner.dir)) {
        reached.add(platform);
        if (['macos', 'windows', 'android', 'harmony'].includes(platform)) {
          reached.add('frontend');
        }
      }
    }
  }

  if (reached.size === 0) {
    return new Set([...ALL_CORE_AREAS, 'android_emulator']);
  }
  return reached;
}

export function resolveChangedFiles(baseRef, repoRoot = REPO_ROOT, compareTrees = false) {
  if (!baseRef) return null;
  if (baseRef === 'WORKTREE') {
    const status = runCommand('git', ['status', '--porcelain', '-z', '-uall'], {
      cwd: repoRoot,
      capture: true,
      allowFailure: true,
    });
    if (status.status !== 0) return null;
    const entries = status.stdout
      .split('\0')
      .map((e) => (e.length > 3 ? e.slice(3) : ''))
      .filter(Boolean);
    return entries.length > 0 ? [...new Set(entries)] : null;
  }
  const revisions = compareTrees ? [baseRef, 'HEAD'] : [`${baseRef}...HEAD`];
  const diff = runCommand('git', ['diff', '--name-only', '--no-renames', '-z', ...revisions, '--'], {
    cwd: repoRoot,
    capture: true,
    allowFailure: true,
  });
  if (diff.status !== 0) return null;
  const files = diff.stdout
    .split('\0')
    .map((line) => line.trim())
    .filter(Boolean);
  return files;
}

export function computeImpact({
  repoRoot = REPO_ROOT,
  baseRef = '',
  compareTrees = false,
  changedFiles = null,
  platformFilter = 'auto',
  labels = [],
} = {}) {
  const labelSet = new Set(labels.map((l) => l.toLowerCase()));
  const desktopOnly = labelSet.has('ci:desktop-only');
  const validateLinux = labelSet.has('ci:validate-linux');

  if (platformFilter && platformFilter !== 'auto' && platformFilter !== 'all') {
    const selected = new Set(
      platformFilter
        .split(/[,\s]+/)
        .map((s) => s.trim().toLowerCase())
        .filter(Boolean),
    );
    const needsFrontend =
      selected.has('frontend') ||
      selected.has('macos') ||
      selected.has('windows') ||
      selected.has('android') ||
      selected.has('harmony');
    return {
      mode: 'explicit',
      files: [],
      frontend: needsFrontend,
      macos: selected.has('macos'),
      windows: selected.has('windows'),
      android: selected.has('android'),
      android_emulator: selected.has('android'),
      harmony: selected.has('harmony'),
      linux: selected.has('linux') || selected.has('linux-x11'),
      capsule: selected.has('capsule'),
      iced_windows: selected.has('iced-windows') || selected.has('iced_windows'),
    };
  }

  const files = platformFilter === 'all'
    ? null
    : changedFiles ?? resolveChangedFiles(baseRef, repoRoot, compareTrees);
  if (!files) {
    return {
      mode: 'full',
      files: [],
      frontend: true,
      macos: true,
      windows: true,
      android: !desktopOnly,
      android_emulator: !desktopOnly,
      harmony: !desktopOnly,
      linux: !desktopOnly || validateLinux,
      capsule: true,
      iced_windows: false,
    };
  }

  let graph;
  const getGraph = () => (graph ??= buildRustWorkspaceGraph(repoRoot));
  const reached = new Set();
  for (const file of files) {
    for (const tag of classifyWithLazyGraph(file, getGraph)) {
      reached.add(tag);
    }
  }

  const needDesktopOrMobileWeb =
    reached.has('frontend') ||
    reached.has('macos') ||
    reached.has('windows') ||
    reached.has('android') ||
    reached.has('harmony');

  return {
    mode: 'incremental',
    files,
    frontend: needDesktopOrMobileWeb,
    macos: reached.has('macos'),
    windows: reached.has('windows'),
    android: !desktopOnly && reached.has('android'),
    android_emulator: !desktopOnly && reached.has('android_emulator'),
    harmony: !desktopOnly && reached.has('harmony'),
    linux: (!desktopOnly && reached.has('linux')) || validateLinux,
    capsule: reached.has('capsule'),
    iced_windows: reached.has('iced_windows'),
  };
}
