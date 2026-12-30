import { existsSync, realpathSync } from 'node:fs';
import { dirname, join, posix, relative, resolve } from 'node:path';
import { PINNED_RUST_TOOLCHAIN, REPO_ROOT, runCommand } from './context.mjs';

const PLATFORM_ROOT_PACKAGES = {
  macos: ['openless-desktop'],
  windows: ['openless-desktop'],
  linux: ['openless-linux-desktop', 'openless-linux-host', 'openless-linux-runtime'],
  ios: ['openless-ios-host'],
  android: ['openless-android-host'],
  harmony: ['openless-harmony-host'],
};

const PLATFORM_TARGET_OS = {
  macos: 'macos',
  windows: 'windows',
  android: 'android',
  linux: 'linux',
  harmony: 'ohos',
  ios: 'ios',
};

const ACTIVE_PLATFORMS = ['macos', 'windows', 'linux', 'ios', 'capsule'];
const CAPSULE_PACKAGES = new Set(['openless-capsule']);
const DESKTOP_NATIVE_FILES = new Map([
  ['browser_scene/mod.rs', 'macos'],
  ['insertion/unicode_keystroke.rs', 'macos'],
  ['host_document/uia_text.rs', 'windows'],
  ['mouse_dictation/hook.rs', 'windows'],
  ['vocabulary_position.rs', 'windows'],
]);

const ALL_CORE_AREAS = [
  'contracts',
  'arch',
  'macos',
  'windows',
  'linux',
  'ios',
  'capsule',
  'android',
  'harmony',
];

function toPosixPath(p) {
  return String(p ?? '').replace(/\\/g, '/');
}

function canonicalDir(p) {
  try {
    return realpathSync(p);
  } catch {
    return resolve(p);
  }
}

function relativeToRepo(repoRoot, targetPath) {
  const rel = toPosixPath(relative(canonicalDir(repoRoot), canonicalDir(targetPath)));
  if (!rel || rel === '.') return '.';
  return rel;
}

function splitTopLevel(inner) {
  const terms = [];
  let depth = 0;
  let current = '';
  let quoted = false;
  for (const ch of inner) {
    if (ch === '"') quoted = !quoted;
    if (quoted) {
      current += ch;
      continue;
    }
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

function evaluateTargetTriple(triple, targetOs) {
  if (/-apple-darwin$/.test(triple)) return targetOs === 'macos';
  if (/-pc-windows-/.test(triple)) return targetOs === 'windows';
  if (/-linux-android/.test(triple)) return targetOs === 'android';
  if (/-linux-ohos/.test(triple)) return targetOs === 'ohos';
  if (/-apple-ios/.test(triple)) return targetOs === 'ios';
  if (/-linux-(?:gnu|musl)/.test(triple)) return targetOs === 'linux';
  return 'unknown';
}

function evaluateCfgTri(expression, targetOs, mentionedOs = null) {
  const text = String(expression ?? '').trim();
  if (!text) return true;
  const isCfg = text.startsWith('cfg(') && text.endsWith(')');
  const body = isCfg ? text.slice(4, -1).trim() : text;
  const call = /^(any|all|not)\(([\s\S]*)\)$/.exec(body);
  if (call) {
    const [, op, inner] = call;
    const terms = splitTopLevel(inner).map((t) => evaluateCfgTri(t, targetOs, mentionedOs));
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
    const child = terms.length === 1 ? terms[0] : 'unknown';
    if (child === 'unknown') return 'unknown';
    return !child;
  }
  if (body === 'unix') {
    if (targetOs === 'windows') return false;
    return ['macos', 'linux', 'android', 'ohos', 'ios'].includes(targetOs) ? true : 'unknown';
  }
  const os = body === 'windows' ? 'windows' : /^target_os\s*=\s*"([^"]+)"$/.exec(body)?.[1];
  if (os) {
    mentionedOs?.add(os);
    return os === targetOs;
  }
  if (!isCfg && /^[A-Za-z0-9_]+-[A-Za-z0-9_-]+$/.test(body)) {
    return evaluateTargetTriple(body, targetOs);
  }
  return 'unknown';
}

export function evaluateCfg(expression, targetOs) {
  return evaluateCfgTri(expression, targetOs) !== false;
}

// Check each OS named by the expression and one unknown OS for all unmentioned targets.
// Every other OS must evaluate to false, even when an architecture or feature is unknown.
export function targetsOnly(expression, ...allowed) {
  const text = String(expression ?? '').trim();
  if (!text.startsWith('cfg(')) return allowed.some(os => evaluateTargetTriple(text, os) === true);
  const mentioned = new Set([null]);
  if (!allowed.some(os => evaluateCfgTri(text, os, mentioned) !== false)) return false;
  return [...mentioned].every(os => allowed.includes(os) || evaluateCfgTri(text, os) === false);
}

function unavailableGraph(reason) {
  return {
    available: false,
    reason,
    packagesByDir: new Map(),
    packagesByName: new Map(),
    edgesByDir: new Map(),
    closures: new Map(),
    closureDirs: new Map(),
  };
}

/**
 * Build the Rust workspace dependency graph from `cargo metadata --no-deps --format-version 1`.
 * Preserves target-conditional local path dependencies and includes local path
 * crates outside `[workspace].members` (such as vendored `cpal`).
 */
export function graphFromCargoMetadata(metadata, repoRoot = REPO_ROOT) {
  const packagesByDir = new Map();
  const packagesByName = new Map();

  for (const pkg of metadata?.packages ?? []) {
    if (!pkg?.name || !pkg?.manifest_path) continue;
    const dir = relativeToRepo(repoRoot, dirname(pkg.manifest_path));
    if (dir === '..' || dir.startsWith('../')) continue;
    const pathDeps = [];
    for (const dep of pkg.dependencies ?? []) {
      if (!dep?.path) continue;
      const depDir = relativeToRepo(repoRoot, dep.path);
      if (!depDir || depDir === '..' || depDir.startsWith('../')) continue;
      pathDeps.push({
        depDir,
        name: dep.name,
        target: dep.target ?? null,
        kind: dep.kind ?? 'normal',
      });
    }
    const node = {
      name: pkg.name,
      dir,
      manifest: dir === '.' ? 'Cargo.toml' : posix.join(dir, 'Cargo.toml'),
      pathDeps,
    };
    packagesByDir.set(dir, node);
    packagesByName.set(pkg.name, node);
  }

  for (const pkg of [...packagesByDir.values()]) {
    for (const dep of pkg.pathDeps) {
      if (!packagesByDir.has(dep.depDir)) {
        const synthetic = {
          name: dep.name,
          dir: dep.depDir,
          manifest: posix.join(dep.depDir, 'Cargo.toml'),
          pathDeps: [],
          externalPathDep: true,
        };
        packagesByDir.set(dep.depDir, synthetic);
        if (!packagesByName.has(dep.name)) {
          packagesByName.set(dep.name, synthetic);
        }
      }
    }
  }

  const edgesByDir = new Map();
  for (const [dir, pkg] of packagesByDir) {
    const resolved = [];
    for (const dep of pkg.pathDeps) {
      if (packagesByDir.has(dep.depDir)) {
        resolved.push({ dir: dep.depDir, target: dep.target, kind: dep.kind });
      }
    }
    edgesByDir.set(dir, resolved);
  }

  const closures = new Map();
  const closureDirs = new Map();
  for (const [platform, rootNames] of Object.entries(PLATFORM_ROOT_PACKAGES)) {
    const targetOs = PLATFORM_TARGET_OS[platform];
    const visitedDirs = new Set();
    const visitedNames = new Set();
    const queue = rootNames
      .map((name) => packagesByName.get(name)?.dir)
      .filter(Boolean);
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

  return {
    available: true,
    packagesByDir,
    packagesByName,
    edgesByDir,
    closures,
    closureDirs,
  };
}

export function buildRustWorkspaceGraph(
  repoRoot = REPO_ROOT,
  {
    cargo = '',
    env = process.env,
    metadata = null,
    cache = null,
    run = runCommand,
    quiet = false,
  } = {},
) {
  if (metadata) {
    return graphFromCargoMetadata(metadata, repoRoot);
  }

  const cacheKey = resolve(repoRoot);
  if (cache?.has?.(cacheKey)) {
    return cache.get(cacheKey);
  }

  const rootManifest = join(repoRoot, 'Cargo.toml');
  if (!existsSync(rootManifest)) {
    const result = unavailableGraph(`missing workspace manifest: ${rootManifest}`);
    cache?.set?.(cacheKey, result);
    return result;
  }

  const cargoBin = cargo || env.CARGO || 'cargo';
  const args = ['metadata', '--no-deps', '--format-version', '1', '--manifest-path', rootManifest];
  let res = run(cargoBin, args, {
    cwd: repoRoot,
    env,
    capture: true,
    allowFailure: true,
  });

  if (
    res.status !== 0 &&
    !res.error &&
    !env.RUSTUP_TOOLCHAIN &&
    /resolver|edition|toolchain|manifest/i.test(res.stderr || '')
  ) {
    const retry = run(cargoBin, args, {
      cwd: repoRoot,
      env: { ...env, RUSTUP_TOOLCHAIN: PINNED_RUST_TOOLCHAIN },
      capture: true,
      allowFailure: true,
    });
    if (retry.status === 0) res = retry;
  }

  if (res.status !== 0 || !res.stdout?.trim()) {
    const reason = (res.stderr || res.error?.message || `exit code ${res.status}`).trim();
    if (!quiet) {
      process.stderr.write(`[impact] cargo metadata unavailable (${reason.split('\n')[0]}); using conservative fallback\n`);
    }
    const result = unavailableGraph(reason);
    cache?.set?.(cacheKey, result);
    return result;
  }

  let parsed;
  try {
    parsed = JSON.parse(res.stdout);
  } catch (err) {
    const reason = `invalid cargo metadata JSON: ${err.message}`;
    if (!quiet) {
      process.stderr.write(`[impact] ${reason}; using conservative fallback\n`);
    }
    const result = unavailableGraph(reason);
    cache?.set?.(cacheKey, result);
    return result;
  }

  const graph = graphFromCargoMetadata(parsed, repoRoot);
  cache?.set?.(cacheKey, graph);
  return graph;
}

const builtinStyles = 'crates/core/src/builtin_styles/';

function isProseOrMeta(file) {
  // Core embeds these assets with include_str!, including older style releases.
  if (file.endsWith('.md') && !file.endsWith('/README.md') && (
    file.startsWith(builtinStyles) ||
    file.startsWith('crates/core/src/prompts/') ||
    file === 'crates/core/src/material-placement-system.md'
  )) return false;
  return (
    file.endsWith('.md') ||
    file.startsWith('docs/') ||
    file.startsWith('assets/people/') ||
    /(^|\/)(LICENSE|NOTICE)$/.test(file)
  );
}

function isGlobalBuildOrWorkflow(file) {
  return (
    file === 'VERSION' ||
    file === 'version.json' ||
    file === 'build' ||
    file === 'build.cmd' ||
    file === 'Cargo.toml' ||
    file === 'Cargo.lock' ||
    file === 'rust-toolchain.toml' ||
    file.startsWith('.cargo/') ||
    file.startsWith('.github/') ||
    file.startsWith('scripts/') ||
    file.startsWith('shared/contract/')
  );
}

function isRustSourceOrManifest(file) {
  return file.endsWith('.rs') || file.endsWith('/Cargo.toml') || file === 'Cargo.toml';
}

function findOwnerPackage(file, graph) {
  let best = null;
  for (const pkg of graph.packagesByDir.values()) {
    const matches =
      pkg.dir === '.'
        ? file === 'Cargo.toml'
        : file === pkg.manifest || file.startsWith(`${pkg.dir}/`);
    if (matches && (!best || pkg.dir.length > best.dir.length)) {
      best = pkg;
    }
  }
  return best;
}

export function classifyFileImpact(rawFile, graph) {
  return classifyWithLazyGraph(toPosixPath(rawFile), () => graph);
}

function classifyWithLazyGraph(file, getGraph) {
  if (file === 'docs/guides/remote-input.md') return new Set(['contracts']);
  const areas = platformImpact(file, getGraph);
  // Contract fixtures span native code, UI assets and included documents.
  // A second hand-maintained list of the files they read drifts on every move.
  if (!isProseOrMeta(file) && /^(?:crates|apps|platforms|packaging)\//.test(file) &&
      !file.startsWith('platforms/mobile-ime/')) {
    areas.add('contracts');
    if (isRustSourceOrManifest(file) || /^apps\/ios\/(?:App|Keyboard)\/.*\.swift$/.test(file)) {
      areas.add('arch');
    }
  }
  return areas;
}

function platformImpact(file, getGraph) {
  // The source lock covers every vendored byte, including notices and prose.
  if (file.startsWith('vendor/') && (isProseOrMeta(file) || file === 'vendor/sources.lock.json')) {
    return new Set(['arch']);
  }
  if (file.startsWith('vendor/rime-stroke/') || file.startsWith('vendor/sherpa-onnx-sys/')) {
    return new Set(['arch', 'android', 'android_emulator', 'harmony']);
  }
  if (file.startsWith('vendor/foundry-local-sdk/')) return new Set(['arch', 'windows']);
  if (!file || isProseOrMeta(file)) return new Set();
  // Both recipes are checked unconditionally by the plan job.
  if (file === 'Casks/openless.rb' || file === 'Casks/openless@beta.rb') return new Set();

  // Ubuntu runs the shared suite. Native-only assertions also need their host.
  if (file.startsWith('scripts/contracts/macos-') || file === 'scripts/contracts/homebrew-openless-notify.test.mjs') {
    return new Set(['contracts', 'macos']);
  }
  if (file.startsWith('scripts/contracts/windows-')) return new Set(['contracts', 'windows']);
  if (
    file.startsWith('scripts/contracts/') ||
    file.startsWith('.github/ISSUE_TEMPLATE/') ||
    file === '.github/workflows/contributions.yml' ||
    file === 'scripts/cicd/lib/contributions.mjs' ||
    file === 'scripts/package.json' ||
    file === 'scripts/package-lock.json'
  ) {
    return new Set(['contracts']);
  }
  if (file === 'scripts/cicd/lib/arch.mjs' || file === 'scripts/cicd/lib/dependencies.mjs' || file === 'deny.toml' || file === 'clippy.toml') {
    return new Set(['arch', 'contracts']);
  }
  if (file.startsWith('platforms/mobile-sync/')) {
    return new Set(['contracts', 'arch', 'android', 'android_emulator', 'harmony']);
  }
  if (
    file.startsWith('platforms/mobile-ime/') ||
    file === 'scripts/mobile/build-mobile-rime.py'
  ) {
    return new Set(['android', 'android_emulator', 'harmony']);
  }
  if (isGlobalBuildOrWorkflow(file)) {
    return new Set([...ALL_CORE_AREAS, 'android_emulator']);
  }

  // Native identity policy and fixed profiles also feed the cross-host compatibility suite.
  if (file.startsWith('platforms/shared/')) {
    return new Set([...ALL_CORE_AREAS, 'android_emulator']);
  }

  // Patched via [patch.crates-io], outside cargo metadata --no-deps path edges.
  if (file.startsWith('vendor/gpui/')) {
    return new Set(['macos', 'windows', 'linux', 'arch']);
  }

  if (file.startsWith('apps/desktop/linux/')) {
    return new Set(['linux', 'arch']);
  }
  // Private host assembly is grouped by feature inside the desktop binary.
  // Only a platform-specific leaf can skip the other native build.
  if (file.startsWith('apps/desktop/src/')) {
    const leaf = file.slice('apps/desktop/src/'.length);
    const owner = DESKTOP_NATIVE_FILES.get(leaf)
      ?? /(?:^|\/)(macos|windows)(?:_[^/]+\.rs$|\.rs$|\/)/.exec(leaf)?.[1];
    if (owner) return new Set([owner, 'arch']);
  }
  if (file.startsWith('apps/desktop/') || file.startsWith('crates/desktop-ui/') || file.startsWith('packaging/desktop/')) {
    const targets = new Set(['macos', 'windows', 'linux', 'arch']);
    if (file.startsWith('crates/desktop-ui/src/capsule/')) targets.add('capsule');
    return targets;
  }

  if (file.startsWith('platforms/ios-host/')) {
    return new Set(['ios', 'arch']);
  }
  if (file.startsWith('apps/ios/')) return new Set(['ios']);
  if (file.startsWith('platforms/macos/')) return new Set(['macos']);
  if (file.startsWith('platforms/windows/')) return new Set(['windows']);

  if (file === 'platforms/linux/host/package-revision') {
    return new Set(['linux', 'harmony', 'android', 'contracts']);
  }
  if (
    file.startsWith('platforms/linux/') &&
    !file.startsWith('platforms/linux/host/') &&
    !file.startsWith('platforms/linux/runtime/')
  ) {
    return new Set(['linux']);
  }

  if (file.startsWith('platforms/harmony/')) return new Set(['harmony']);
  if (file.startsWith('platforms/android/')) return new Set(['android', 'android_emulator']);

  if (file.startsWith('shared/assets/remote-input/') || file === 'shared/motion.css') {
    return new Set(['contracts', 'macos', 'windows', 'linux']);
  }
  if (file.startsWith('shared/locales/')) {
    return new Set(['contracts', 'macos', 'windows', 'linux', 'ios']);
  }
  if (file.startsWith('shared/')) {
    return new Set(ALL_CORE_AREAS);
  }

  const graph = getGraph();
  if (!graph || !graph.available) {
    return new Set([...ALL_CORE_AREAS, 'android_emulator']);
  }

  const reached = new Set();
  const owner = findOwnerPackage(file, graph);
  if (owner) {
    if (CAPSULE_PACKAGES.has(owner.name)) reached.add('capsule');
    for (const [platform, dirSet] of graph.closureDirs) {
      if (dirSet.has(owner.dir)) {
        reached.add(platform);
      }
    }
    if (ACTIVE_PLATFORMS.some((platform) => reached.has(platform))) {
      reached.add('arch');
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
    // A rename is two affected paths. Keep a single XY-prefixed record per path.
    const status = runCommand('git', ['status', '--porcelain=v1', '--no-renames', '-z', '-uall'], {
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
  return diff.stdout.split('\0').filter(Boolean);
}

export function computeImpact({
  repoRoot = REPO_ROOT,
  baseRef = '',
  compareTrees = false,
  changedFiles = null,
  platformFilter = 'auto',
  labels = [],
  pausedPlatforms = new Set(),
  graph = null,
  graphCache = null,
  metadata = null,
  cargo = '',
  env = process.env,
  run = runCommand,
  quiet = false,
} = {}) {
  const labelSet = new Set(labels.map((l) => l.toLowerCase()));
  const desktopOnly = labelSet.has('ci:desktop-only');
  const validateLinux = labelSet.has('ci:validate-linux');
  const android = !desktopOnly && !pausedPlatforms.has('android');
  const harmony = !desktopOnly && !pausedPlatforms.has('harmony');

  if (platformFilter && platformFilter !== 'auto' && platformFilter !== 'all') {
    const selected = new Set(
      platformFilter
        .split(/[,\s]+/)
        .map((s) => s.trim().toLowerCase())
        .filter(Boolean),
    );
    const valid = new Set([...ALL_CORE_AREAS, 'desktop', 'linux-x11']);
    if (!selected.size || [...selected].some(area => !valid.has(area))) {
      throw new Error('Unknown CI area: ' + platformFilter);
    }
    if (selected.has('desktop') || selected.has('capsule')) {
      for (const target of ['macos', 'windows', 'linux', 'capsule']) selected.add(target);
    }
    return {
      mode: 'explicit',
      files: [],
      contracts: selected.has('contracts'),
      arch: selected.has('arch'),
      macos: selected.has('macos'),
      windows: selected.has('windows'),
      android: android && selected.has('android'),
      android_emulator: android && selected.has('android'),
      harmony: harmony && selected.has('harmony'),
      linux: selected.has('linux') || selected.has('linux-x11'),
      ios: selected.has('ios'),
      capsule: selected.has('capsule'),
    };
  }

  const files =
    platformFilter === 'all'
      ? null
      : (changedFiles ?? resolveChangedFiles(baseRef, repoRoot, compareTrees));
  if (!files) {
    return {
      mode: 'full',
      files: [],
      contracts: true,
      arch: true,
      macos: true,
      windows: true,
      android,
      android_emulator: android,
      harmony,
      linux: true,
      ios: true,
      capsule: true,
    };
  }

  let resolvedGraph = graph;
  const getGraph = () =>
    (resolvedGraph ??= buildRustWorkspaceGraph(repoRoot, {
      cargo,
      env,
      metadata,
      cache: graphCache,
      run,
      quiet,
    }));

  const reached = new Set();
  for (const file of files) {
    // Git already uses forward slashes. Backslashes from Git are literal filename bytes.
    const path = changedFiles == null ? file : toPosixPath(file);
    for (const tag of classifyWithLazyGraph(path, getGraph)) {
      reached.add(tag);
    }
  }

  return {
    mode: 'incremental',
    files,
    contracts: reached.has('contracts'),
    arch: reached.has('arch'),
    macos: reached.has('macos'),
    windows: reached.has('windows'),
    android: android && reached.has('android'),
    android_emulator: android && reached.has('android_emulator'),
    harmony: harmony && reached.has('harmony'),
    linux: reached.has('linux') || validateLinux,
    ios: reached.has('ios'),
    capsule: reached.has('capsule'),
  };
}

// One decision per job, used by both the job condition and the final gate.
export function planChecks(impact, { platform = 'auto', runner = 'macos-latest', allowIos = true } = {}) {
  const { contracts, arch, macos, windows, linux, capsule } = impact;
  const ios = impact.ios && allowIos;
  const shared = macos && ios && runner === 'xcode-27';
  const core = macos || windows || linux || impact.ios || capsule ||
    impact.files.some(path => /^platforms\/(?:(?:android|harmony)\/rust|mobile-sync)\//.test(path));
  return {
    checks: {
      contracts, arch: arch || core, ios, macos: macos && !shared, windows, capsule, linux,
      'linux-contracts': linux,
      'core-tests': core,
      'core-lints': core,
      'linux-packages': linux && !['linux-x11', 'desktop'].includes(platform),
    },
    share_apple: shared,
    macos_runner: runner,
  };
}
