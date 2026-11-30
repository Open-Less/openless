#!/usr/bin/env node
// Platform reachability for a change set, derived from Cargo's own package graph.
//
//   node scripts/ci-impact.mjs <area> [base-sha]   → prints "true" | "false"
//
// Why this exists: CI used to decide "can this change reach platform X" with a
// hand-written list of path globs, which errs in both directions — an iOS-only
// change still spun up the whole desktop matrix, and a new crate under an
// unlisted path silently fell through to "run everything". The Rust half of the
// answer is not a guess: `cargo metadata` reports every workspace package, its
// directory, its intra-repo dependencies and the `cfg(...)` that guards each
// one. Walking that graph from each platform's root package gives the exact set
// of crates that platform compiles, so a file is in scope for a platform iff
// the package that owns it is reachable from that platform's root.
//
// Anything the graph cannot answer — no base revision, a git failure, an empty
// diff, a file outside every package and rule, a metadata error — prints "true".
// Skipping a check must be the result of a provable "cannot reach", never of a
// failure to classify.
//
// Areas:
//   macos, windows, android  Standalone native hosts.
//   macos-msrv, windows-msrv  The pinned Rust 1.99 checks.
//   macos-capsule, windows-capsule  The standalone native companions.
//   core_browser The shared Core, desktop support and browser validation.
//   linux        The Linux egui host, its tests and the deb/rpm chain.
//   harmony      The HarmonyOS host (ArkTS contracts, Rust host, HAP).
//   frontend     Browser-rendered surface: the Chromium/WebKit motion suite.
//   ios-device   The Xcode/Rime project layer and the shared Rust crates that
//                are compiled for the real iOS device target.

import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(SCRIPT_DIR, '../../..');

/** Everything runs. */
const ALL = Symbol('all');

const AREAS = [
  'macos',
  'windows',
  'macos-msrv',
  'windows-msrv',
  'macos-capsule',
  'windows-capsule',
  'core_browser',
  'linux',
  'harmony',
  'frontend',
  'android',
  'ios-device',
];

/** Cargo workspaces that describe this repository's own packages. */
const SHARED_WORKSPACE = 'openless-all/app/Cargo.toml';
const PLATFORM_PATHS = {
  macos: 'openless-all/macos/src-tauri',
  windows: 'openless-all/windows/src-tauri',
  android: 'openless-all/app/src-tauri',
  linux: 'openless-all/linux/egui',
  harmony: 'openless-all/harmony/rust',
  'ios-device': 'openless-all/app/crates/openless-core',
  core_browser: 'openless-all/app/crates/openless-core',
};

/**
 * Apply these rules before looking at Cargo metadata. A platform directory owns
 * its config, sources, lockfiles and packaging inputs. The two native capsules
 * have the same Cargo name, but distinct paths and gates.
 */
const OWNERS = [
  ['openless-all/macos/native-capsule/', ['macos', 'macos-capsule']],
  ['openless-all/windows/native-capsule/', ['windows', 'windows-capsule']],
  ['openless-all/macos/', ['macos']],
  ['openless-all/windows/', ['windows']],
  ['openless-all/linux/', ['linux']],
  ['openless-all/app/src-tauri/', ['android']],
  ['openless-all/app/crates/openless-tauri-shared/', ['core_browser', 'macos', 'windows']],
  [
    'openless-all/app/crates/openless-capsule/',
    ['core_browser', 'macos', 'windows', 'macos-capsule', 'windows-capsule', 'android'],
  ],
  ...['openless-core', 'micyou-dsp', 'micyou-infer'].map((name) => [
    `openless-all/app/crates/${name}/`,
    Object.keys(PLATFORM_PATHS),
  ]),
  ['openless-all/app/vendor/tauri-runtime-wry/', ['macos', 'windows', 'android']],
  ['openless-all/app/vendor/cpal/', ['core_browser', 'macos', 'windows', 'android']],
  ['openless-all/ios/', ['ios-device']],
];

/** Rust target_os names used when evaluating `cfg(...)` guards. */
const PLATFORM_TARGET_OS = {
  macos: 'macos',
  windows: 'windows',
  android: 'android',
  linux: 'linux',
  harmony: 'ohos',
  'ios-device': 'ios',
  core_browser: 'linux',
};

function cargoMetadata(manifestRelativePath) {
  const manifestPath = join(REPO_ROOT, manifestRelativePath);
  if (!existsSync(manifestPath)) return null;
  const out = execFileSync(
    'cargo',
    [
      'metadata',
      '--no-deps',
      '--offline',
      '--format-version',
      '1',
      '--manifest-path',
      manifestPath,
    ],
    { cwd: REPO_ROOT, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 64 << 20 },
  );
  return JSON.parse(out);
}

/** Minimal `cfg(...)` evaluator — enough for the guards Cargo reports. */
function evaluateCfg(expression, targetOs) {
  const text = String(expression ?? '').trim();
  if (!text) return true;
  const body = text.startsWith('cfg(') && text.endsWith(')') ? text.slice(4, -1) : text;
  return evaluatePredicate(body, targetOs);
}

function evaluatePredicate(body, targetOs) {
  const source = body.trim();
  const call = /^(any|all|not)\(([\s\S]*)\)$/.exec(source);
  if (call) {
    const [, name, inner] = call;
    const terms = splitTopLevel(inner);
    if (name === 'any') return terms.some((term) => evaluatePredicate(term, targetOs));
    if (name === 'all') return terms.every((term) => evaluatePredicate(term, targetOs));
    return !evaluatePredicate(terms[0] ?? '', targetOs);
  }
  const targetOsMatch = /^target_os\s*=\s*"([^"]+)"$/.exec(source);
  if (targetOsMatch) return targetOsMatch[1] === targetOs;
  // Unknown predicate (feature = ..., target_arch = ..., a newer cfg key): never
  // skip on it.
  return true;
}

function splitTopLevel(inner) {
  const terms = [];
  let depth = 0;
  let current = '';
  for (const char of inner) {
    if (char === '(') depth += 1;
    if (char === ')') depth -= 1;
    if (char === ',' && depth === 0) {
      terms.push(current);
      current = '';
      continue;
    }
    current += char;
  }
  if (current.trim()) terms.push(current);
  return terms.map((term) => term.trim()).filter(Boolean);
}

/** Package directory → package name, plus intra-repo dependency edges. */
function buildGraph(readMetadata = cargoMetadata) {
  const packages = new Map();
  const edges = new Map();
  const manifests = [
    SHARED_WORKSPACE,
    ...['macos', 'windows', 'android'].map((platform) => `${PLATFORM_PATHS[platform]}/Cargo.toml`),
  ];
  for (const manifest of manifests) {
    let metadata;
    try {
      metadata = readMetadata(manifest);
    } catch {
      return null;
    }
    if (!metadata) return null;
    for (const pkg of metadata.packages) {
      const dir = relative(REPO_ROOT, dirname(pkg.manifest_path)).split(sep).join('/');
      packages.set(dir, { manifest: `${dir}/Cargo.toml` });
      const deps = (pkg.dependencies ?? [])
        .filter((dep) => dep.path)
        .map((dep) => ({
          dir: relative(REPO_ROOT, dep.path).split(sep).join('/'),
          target: dep.target ?? null,
        }));
      edges.set(dir, deps);
    }
  }
  return Object.values(PLATFORM_PATHS).every((dir) => packages.has(dir))
    ? { packages, edges }
    : null;
}

function closureFor(graph, platform) {
  const targetOs = PLATFORM_TARGET_OS[platform];
  const seen = new Set();
  const queue = [PLATFORM_PATHS[platform]];
  while (queue.length) {
    const dir = queue.pop();
    if (seen.has(dir) || !graph.packages.has(dir)) continue;
    seen.add(dir);
    for (const dep of graph.edges.get(dir) ?? []) {
      if (!evaluateCfg(dep.target, targetOs)) continue;
      queue.push(dep.dir);
    }
  }
  return seen;
}

function changedFiles(base) {
  if (!base) return null;
  try {
    if (!/^[0-9a-f]{7,40}$/i.test(base)) return null;
    const out = execFileSync(
      'git',
      ['diff', '--no-renames', '--name-only', '-z', `${base}...HEAD`],
      {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
      },
    );
    const files = out.split('\0').filter(Boolean);
    return files.length ? files : null;
  } catch {
    return null;
  }
}

const prose = (file) =>
  file.endsWith('.md') ||
  file.startsWith('docs/') ||
  /(^|\/)(LICENSE|NOTICE)/.test(file) ||
  file.startsWith('.github/ISSUE_TEMPLATE/');

const workflowOrTooling = (file) =>
  file.startsWith('.github/') ||
  file === 'Cargo.toml' ||
  file.endsWith('/Cargo.toml') ||
  file.endsWith('/Cargo.lock') ||
  /(^|\/)rust-toolchain(\.toml)?$/.test(file) ||
  file.startsWith('openless-all/app/contract/') ||
  file.startsWith('scripts/');

/**
 * Contract tests are consumed by multiple platform jobs (and some run during
 * Android/Harmony prebuilds). Changing a gate test must not skip the gate it
 * describes, so classify every app script test as fail-open.
 */
const contractSuite = (file) => /^openless-all\/app\/scripts\/[^/]+\.test\.(mjs|js|ts)$/.test(file);

const nativeResource = (file) =>
  file.startsWith('openless-all/app/assets/') || file.startsWith('openless-all/app/public/');

const androidTooling = (file) =>
  /^openless-all\/app\/(package\.json|package-lock\.json)$/.test(file);

/** Browser-rendered surface: sources, styles, the bundle entry and its specs. */
const motionSurface = (file) =>
  file.startsWith('openless-all/android/frontend/') ||
  file.startsWith('openless-all/app/ask-window/') ||
  /^openless-all\/app\/(src\/|public\/|e2e\/|assets\/)/.test(file) ||
  /^openless-all\/app\/(index\.html|package\.json|package-lock\.json|vite\.config\.[^/]+|tailwind\.[^/]+|postcss\.[^/]+|tsconfig[^/]*\.json)$/.test(
    file,
  ) ||
  /^openless-all\/app\/[^/]+\.css$/.test(file) ||
  file.startsWith('openless-all/app/playwright');

/**
 * Platforms a file's change can reach. `ALL` when the file is tooling or a
 * shared resource whose native consumers cannot be proven by one package.
 */
function classify(file, loadGraph) {
  // Generated index refreshes cannot reach product code; other AOCI paths
  // remain unclassified so configuration and new tooling still fail open.
  if (file === '.aoci/baseline.json' || file === 'aoci.code.txt') return new Set();
  if (prose(file)) return new Set();
  for (const [prefix, tags] of OWNERS) {
    if (file.startsWith(prefix)) return new Set(tags);
  }
  if (file.startsWith('openless-all/harmony/')) return new Set(['harmony']);
  if (contractSuite(file)) return ALL;
  if (nativeResource(file)) return ALL;
  if (file.startsWith('openless-all/app/mobile-ime/')) return new Set(['android', 'harmony']);
  if (file.startsWith('openless-all/android/') && !motionSurface(file)) return new Set(['android']);
  if (androidTooling(file))
    return new Set(['core_browser', 'frontend', 'macos', 'windows', 'harmony', 'android']);
  if (motionSurface(file)) {
    // The bundle is embedded in every shell that renders it. The Linux host uses
    // a native egui UI and does not consume `dist/` at all, and the Android job
    // only compiles the Rust crate (`npm run build` there just satisfies
    // `generate_context!`), so neither is in scope for a bundle-only change.
    return new Set(['core_browser', 'frontend', 'macos', 'windows', 'harmony']);
  }
  if (workflowOrTooling(file) && !file.startsWith('openless-all/app/crates/')) return ALL;

  if (file.startsWith('openless-all/app/crates/')) {
    const graph = loadGraph();
    if (graph) {
      const owner = ownerPackage(file, graph);
      if (owner) {
        const tags = Object.keys(PLATFORM_PATHS).filter((platform) =>
          closureFor(graph, platform).has(owner),
        );
        if (tags.length) return new Set(tags);
      }
    }
  }
  return ALL;
}

function ownerPackage(file, graph) {
  let best = '';
  for (const [dir, pkg] of graph.packages) {
    if ((file === pkg.manifest || file.startsWith(`${dir}/`)) && dir.length > best.length)
      best = dir;
  }
  return best;
}

function isRustSource(file) {
  return file.endsWith('.rs') || file.endsWith('Cargo.toml') || file.endsWith('Cargo.lock');
}

function decide(area, loadGraph, files) {
  for (const file of files) {
    const tags = classify(file, loadGraph);
    if (tags === ALL) return true;
    if (tags.has(area)) return true;
    if (area.endsWith('-msrv') && tags.has(area.slice(0, -5)) && isRustSource(file)) return true;
  }
  return false;
}

function main() {
  const [area, base = ''] = process.argv.slice(2);
  const run = () => {
    process.stdout.write('true\n');
    process.exit(0);
  };
  if (!AREAS.includes(area)) run();
  const files = changedFiles(base);
  if (!files) run();
  let graph;
  const loadGraph = () => (graph === undefined ? (graph = buildGraph()) : graph);
  const verdict = decide(area, loadGraph, files);
  process.stdout.write(`${verdict ? 'true' : 'false'}\n`);
}

const invokedDirectly =
  Boolean(process.argv[1]) && resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedDirectly) {
  try {
    main();
  } catch {
    process.stdout.write('true\n');
  }
}

export { AREAS, classify, decide, buildGraph, closureFor, evaluateCfg };
