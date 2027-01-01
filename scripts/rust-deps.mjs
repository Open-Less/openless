#!/usr/bin/env node
/**
 * Shared Rust dependency graph resolver for license/notice collection.
 *
 * Uses `cargo tree` on the exact selected package/target/edges as the
 * authoritative dependency list so workspace-wide feature unification and
 * unrelated workspace members (e.g. Android `jni` in a cold desktop cache)
 * never pollute or break target license collection.
 *
 * Resolves package manifests locally first (workspace members via
 * `cargo metadata --no-deps --locked`, local path crates, and Cargo.lock-
 * verified `CARGO_HOME` registry/git sources) to avoid fetching unrelated
 * crates. Falls back to `cargo metadata --locked --filter-platform <target>`
 * ONLY for packages that cannot be resolved locally. Never hides errors and
 * never leaks machine-private paths in default output.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, realpathSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, isAbsolute, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { resolvePythonCommand } from './cicd/lib/context.mjs';

export const CRATES_IO_SOURCE = 'registry+https://github.com/rust-lang/crates.io-index';
const ALLOWED_EDGES = new Map([
  ['normal', 'normal'],
  ['normal,build', 'normal,build'],
  ['build,normal', 'normal,build'],
  ['no-dev', 'normal,build'],
]);
const MAX_BUFFER = 128 * 1024 * 1024;
const TOML_READER = fileURLToPath(new URL('./read-cargo-toml.py', import.meta.url));

function sha256File(filePath) {
  return createHash('sha256').update(readFileSync(filePath)).digest('hex');
}

function sha256Text(text) {
  return createHash('sha256').update(text).digest('hex');
}

function safeRealpath(path) {
  try {
    return realpathSync(path);
  } catch {
    return resolve(path);
  }
}

export function isLocalPathSource(sourceDisplay) {
  if (!sourceDisplay) return false;
  if (/^(?:https?|ssh|git|file):\/\//i.test(sourceDisplay)) return false;
  if (/^(?:registry\s|registry\+|sparse\+)/i.test(sourceDisplay)) return false;
  return isAbsolute(sourceDisplay) || /^[A-Za-z]:[\\/]/.test(sourceDisplay) || sourceDisplay.startsWith('\\\\');
}

export function normalizeGitUrl(url) {
  return String(url)
    .replace(/^git\+/, '')
    .replace(/#.*$/, '')
    .replace(/\.git(?=\?|$)/, '')
    .replace(/\/+(?=\?|$)/, '');
}

/**
 * Parse one line of `cargo tree --prefix none --format "{p}"` output.
 * Returns null for blank lines or dependency section headers, or throws on
 * unparseable output so Cargo format changes are never silently ignored.
 */
export function parseCargoTreeLine(rawLine) {
  let line = String(rawLine).trim();
  if (!line) return null;
  if (line === '[build-dependencies]' || line === '[dev-dependencies]') return null;
  if (line.endsWith(' (*)')) {
    line = line.slice(0, -4).trimEnd();
  }

  const match = /^([^\s]+)\s+v([^\s]+)(.*)$/.exec(line);
  if (!match) {
    throw new Error(`Unable to parse cargo tree line: ${JSON.stringify(rawLine)}`);
  }
  const [, name, version, rawRest] = match;
  let rest = rawRest.trim();

  let procMacro = false;
  if (rest === '(proc-macro)') {
    procMacro = true;
    rest = '';
  } else if (rest.startsWith('(proc-macro) ')) {
    procMacro = true;
    rest = rest.slice('(proc-macro) '.length).trim();
  } else if (rest.endsWith(' (proc-macro)')) {
    procMacro = true;
    rest = rest.slice(0, -' (proc-macro)'.length).trim();
  }

  let sourceDisplay = null;
  if (rest) {
    if (!rest.startsWith('(') || !rest.endsWith(')')) {
      throw new Error(`Unexpected cargo tree source suffix in line: ${JSON.stringify(rawLine)}`);
    }
    sourceDisplay = rest.slice(1, -1);
  }

  return { name, version, procMacro, sourceDisplay };
}

export function parseCargoTreeOutput(stdout, expectedRootPackage) {
  const seen = new Map();
  let rootName = null;
  for (const rawLine of String(stdout).split(/\r?\n/)) {
    const parsed = parseCargoTreeLine(rawLine);
    if (!parsed) continue;
    if (rootName === null) rootName = parsed.name;
    const dedupKey = `${parsed.name}\0${parsed.version}\0${parsed.sourceDisplay ?? ''}`;
    if (!seen.has(dedupKey)) {
      seen.set(dedupKey, parsed);
    }
  }
  if (seen.size === 0) {
    throw new Error(`cargo tree returned no packages for ${expectedRootPackage}`);
  }
  if (expectedRootPackage && rootName !== expectedRootPackage) {
    throw new Error(
      `Expected cargo tree root package ${expectedRootPackage}, got ${rootName}`,
    );
  }
  return [...seen.values()];
}

export function readCargoToml(lockPath, manifestPaths, { cwd, env, workspacePath }) {
  const preferred = resolvePythonCommand(env);
  // On Windows a 'python' shim can resolve an older version than the launcher.
  const candidates = [
    preferred,
    ...(process.platform === 'win32' ? [{ command: 'py', prefixArgs: ['-3'] }] : []),
    { command: 'python3', prefixArgs: [] },
    { command: 'python', prefixArgs: [] },
  ];
  const input = JSON.stringify({ lockPath, manifestPaths, workspacePath });
  const tried = new Set();
  for (const { command, prefixArgs } of candidates) {
    const key = JSON.stringify([command, ...prefixArgs]);
    if (tried.has(key)) continue;
    tried.add(key);
    const result = spawnSync(command, [...prefixArgs, '-X', 'utf8', TOML_READER], {
      cwd, env, input, encoding: 'utf8', maxBuffer: MAX_BUFFER, windowsHide: true,
    });
    if (result.status === 0) return JSON.parse(result.stdout);
    if (result.status === 78 || result.error?.code === 'ENOENT') continue;
    throw new Error(result.error?.message || result.stderr.trim() || `TOML reader exited with status ${result.status}`);
  }
  throw new Error('Reading Cargo manifests requires Python 3.11+ or Python 3 with Tomli available.');
}

function indexLockPackages(packages) {
  const byNameVersion = new Map();
  for (const pkg of packages) {
    if (typeof pkg.name !== 'string' || typeof pkg.version !== 'string') continue;
    const entry = {
      name: pkg.name,
      version: pkg.version,
      source: typeof pkg.source === 'string' ? pkg.source : null,
      checksum: typeof pkg.checksum === 'string' ? pkg.checksum : null,
    };
    const key = `${entry.name}\0${entry.version}`;
    if (!byNameVersion.has(key)) byNameVersion.set(key, []);
    byNameVersion.get(key).push(entry);
  }
  return byNameVersion;
}

function gitSourceParts(source) {
  const match = /^(?:git\+)?((?:https?|ssh|git|file):\/\/.*)#([0-9a-f]+)$/i.exec(source);
  return match ? { url: normalizeGitUrl(match[1]), revision: match[2] } : null;
}

export function matchLockEntry(treeEntry, lockByNameVersion) {
  const candidates = lockByNameVersion.get(`${treeEntry.name}\0${treeEntry.version}`) ?? [];
  const { sourceDisplay } = treeEntry;

  if (sourceDisplay === null) {
    const matches = candidates.filter((c) => c.source === CRATES_IO_SOURCE);
    if (matches.length !== 1) {
      throw new Error(
        `Expected 1 crates.io Cargo.lock entry for ${treeEntry.name} ${treeEntry.version}, found ${matches.length}`,
      );
    }
    return { kind: 'crates-io', lockEntry: matches[0] };
  }

  if (isLocalPathSource(sourceDisplay)) {
    const matches = candidates.filter((c) => c.source === null);
    if (matches.length === 0) {
      throw new Error(
        `Missing path Cargo.lock entry for ${treeEntry.name} ${treeEntry.version}`,
      );
    }
    return { kind: 'path', lockEntry: matches[0] };
  }

  const git = gitSourceParts(sourceDisplay);
  if (git) {
    const matches = candidates.filter((c) => {
      if (!c.source || !c.source.startsWith('git+')) return false;
      const locked = gitSourceParts(c.source);
      return locked?.url === git.url && locked.revision.startsWith(git.revision);
    });
    if (matches.length !== 1) {
      throw new Error(
        `Expected 1 git Cargo.lock entry for ${treeEntry.name} ${treeEntry.version} (${sourceDisplay}), found ${matches.length}`,
      );
    }
    return { kind: 'git', lockEntry: matches[0] };
  }

  // Alternative registry (or unusual source): narrow to non-crates.io registry sources.
  const altMatches = candidates.filter(
    (c) => c.source && /^(?:registry|sparse)\+/.test(c.source) && c.source !== CRATES_IO_SOURCE,
  );
  if (altMatches.length === 1) {
    return { kind: 'alt-registry', lockEntry: altMatches[0] };
  }
  return { kind: 'other', lockEntry: null };
}

function manifestMetadata(pkg, manifestPath, { name, version }) {
  if (pkg?.name !== name || pkg.version !== version) return null;
  return {
    name,
    version,
    manifest_path: manifestPath,
    license: pkg.license ?? null,
    license_file: pkg['license-file'] ?? pkg.license_file ?? null,
    repository: pkg.repository ?? null,
    authors: pkg.authors,
  };
}

function listSubdirs(dirPath) {
  if (!existsSync(dirPath)) return [];
  return readdirSync(dirPath, { withFileTypes: true })
    .filter((entry) => entry.isDirectory() || entry.isSymbolicLink())
    .map((entry) => entry.name)
    .sort();
}

function locateCratesIoManifest(treeEntry, lockEntry, cargoHome, candidates, manifests) {
  const dirName = `${treeEntry.name}-${treeEntry.version}`;
  const expectedChecksum = lockEntry.checksum;
  const verified = [];
  const unverifiedCratesIo = [];

  for (const { path, indexDir } of candidates) {
    const crateDir = dirname(path);
    const meta = manifestMetadata(manifests[path], path, treeEntry);
    if (!meta) continue;

    let checksumStatus = 'unverified';
    const crateArchive = join(cargoHome, 'registry', 'cache', indexDir, `${dirName}.crate`);
    const checksumJson = join(crateDir, '.cargo-checksum.json');

    if (expectedChecksum && existsSync(crateArchive)) {
      const actual = sha256File(crateArchive);
      if (actual !== expectedChecksum) {
        continue; // Wrong registry or mismatched archive.
      }
      checksumStatus = 'verified';
    } else if (expectedChecksum && existsSync(checksumJson)) {
      try {
        const parsed = JSON.parse(readFileSync(checksumJson, 'utf8'));
        if (typeof parsed.package === 'string') {
          if (parsed.package !== expectedChecksum) continue;
          checksumStatus = 'verified';
        }
      } catch {
        // Leave unverified.
      }
    }

    if (checksumStatus === 'verified') {
      verified.push({ indexDir, meta });
    } else if (
      existsSync(join(crateDir, '.cargo-ok')) &&
      (/^(?:index\.crates\.io|github\.com)-/.test(indexDir))
    ) {
      unverifiedCratesIo.push({ indexDir, meta });
    }
  }

  if (verified.length > 0) {
    verified.sort((a, b) => {
      const aSparse = a.indexDir.startsWith('index.crates.io-') ? 0 : 1;
      const bSparse = b.indexDir.startsWith('index.crates.io-') ? 0 : 1;
      return aSparse - bSparse || a.indexDir.localeCompare(b.indexDir, 'en');
    });
    return verified[0].meta;
  }

  if (unverifiedCratesIo.length === 1) {
    return unverifiedCratesIo[0].meta;
  }

  return null;
}

function collectGitManifests(dir, depth, revision, candidates) {
  const path = join(dir, 'Cargo.toml');
  if (existsSync(path)) candidates.push({ path, revision });
  if (depth === 0) return;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory() && entry.name !== '.git' && entry.name !== 'target') {
      collectGitManifests(join(dir, entry.name), depth - 1, revision, candidates);
    }
  }
}

function checkoutRevision(dir) {
  const gitDir = join(dir, '.git');
  try {
    const head = readFileSync(join(gitDir, 'HEAD'), 'utf8').trim();
    if (/^[0-9a-f]{40}$/.test(head)) return head;
    const ref = /^ref: (refs\/[a-zA-Z0-9._\/-]+)$/.exec(head)?.[1];
    if (ref && !ref.includes('..')) return readFileSync(join(gitDir, ref), 'utf8').trim();
  } catch {
    // Packed refs and other checkout layouts can be resolved by Cargo metadata.
  }
  return null;
}

function localManifestCandidates(treeEntries, cargoHome) {
  const registryRoot = join(cargoHome, 'registry', 'src');
  const indexes = listSubdirs(registryRoot);
  const checkoutRoot = join(cargoHome, 'git', 'checkouts');
  const repos = listSubdirs(checkoutRoot);
  const gitCandidates = new Map();
  return treeEntries.map(({ name, version, sourceDisplay }) => {
    if (sourceDisplay === null) {
      return indexes.map((indexDir) => ({
        path: join(registryRoot, indexDir, `${name}-${version}`, 'Cargo.toml'),
        indexDir,
      })).filter(({ path }) => existsSync(path));
    }
    if (isLocalPathSource(sourceDisplay)) {
      const path = join(sourceDisplay, 'Cargo.toml');
      return existsSync(path) ? [{ path }] : [];
    }
    const shortRev = gitSourceParts(sourceDisplay)?.revision.slice(0, 7);
    if (!shortRev) return [];
    if (!gitCandidates.has(shortRev)) {
      const candidates = [];
      for (const repo of repos) {
        const dir = join(checkoutRoot, repo, shortRev);
        const revision = checkoutRevision(dir);
        if (revision?.startsWith(shortRev)) collectGitManifests(dir, 3, revision, candidates);
      }
      gitCandidates.set(shortRev, candidates);
    }
    return gitCandidates.get(shortRev);
  });
}

function canonicalSourceKey(kind, source, manifestPath, workspaceRoot, name, version) {
  if (kind === 'path') {
    const realRoot = safeRealpath(workspaceRoot);
    const realDir = safeRealpath(dirname(manifestPath));
    const rel = relative(realRoot, realDir).split(sep).join('/');
    if (rel !== '..' && !rel.startsWith('../') && !isAbsolute(rel)) {
      return `path:${rel || '.'}`;
    }
    return `path-external:${sha256Text(`${name}\0${version}\0${basename(realDir)}`).slice(0, 12)}`;
  }
  return source ?? kind;
}

function runCargo(cargoCmd, args, { cwd, env }) {
  const [bin, ...prefix] = cargoCmd;
  try {
    return execFileSync(bin, [...prefix, ...args], {
      cwd,
      env,
      encoding: 'utf8',
      maxBuffer: MAX_BUFFER,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
  } catch (err) {
    const stderr = err?.stderr ? String(err.stderr).trim() : '';
    const detail = stderr || err?.message || String(err);
    throw new Error(`Command failed (${[bin, ...prefix, ...args].join(' ')}): ${detail}`);
  }
}

function matchMetadataPackage(item, metadataPackages) {
  const { treeEntry, kind, lockEntry } = item;
  const candidates = metadataPackages.filter(
    (pkg) => pkg.name === treeEntry.name && pkg.version === treeEntry.version,
  );
  if (kind === 'path') {
    const expectedDir = safeRealpath(treeEntry.sourceDisplay);
    const hits = candidates.filter(
      (pkg) => pkg.source === null && safeRealpath(dirname(pkg.manifest_path)) === expectedDir,
    );
    return hits.length === 1 ? hits[0] : null;
  }
  if (lockEntry?.source) {
    const hits = candidates.filter((pkg) => pkg.source === lockEntry.source);
    return hits.length === 1 ? hits[0] : null;
  }
  return candidates.length === 1 ? candidates[0] : null;
}

export function resolveRustDependencies({
  manifestPath,
  packageName,
  target,
  edges,
  offline = false,
  cargoCommand = ['cargo'],
  env = process.env,
  cwd = null,
}) {
  if (!manifestPath) throw new Error('manifestPath is required');
  if (!packageName) throw new Error('packageName is required');
  if (!target) throw new Error('target is required');
  const normalizedEdges = ALLOWED_EDGES.get(String(edges || ''));
  if (!normalizedEdges) {
    throw new Error(
      `Unsupported edges ${JSON.stringify(edges)}; expected "normal" or "normal,build"`,
    );
  }
  const absManifest = resolve(manifestPath);
  if (!existsSync(absManifest)) {
    throw new Error(`Manifest does not exist: ${absManifest}`);
  }
  const runCwd = cwd ? resolve(cwd) : dirname(absManifest);
  const offlineArgs = offline ? ['--offline'] : [];

  // 1. Authoritative target/package dependency list from `cargo tree`.
  const treeStdout = runCargo(
    cargoCommand,
    [
      'tree',
      '--manifest-path', absManifest,
      '-p', packageName,
      '--target', target,
      '--edges', normalizedEdges,
      '--prefix', 'none',
      '--locked',
      '--color', 'never',
      '--format', '{p}',
      ...offlineArgs,
    ],
    { cwd: runCwd, env },
  );
  const treeEntries = parseCargoTreeOutput(treeStdout, packageName);

  // 2. Workspace root + workspace member metadata (offline-safe, zero fetches).
  const workspaceMeta = JSON.parse(
    runCargo(
      cargoCommand,
      [
        'metadata',
        '--format-version', '1',
        '--no-deps',
        '--locked',
        '--manifest-path', absManifest,
        ...offlineArgs,
      ],
      { cwd: runCwd, env },
    ),
  );
  const workspaceRoot = workspaceMeta.workspace_root;
  const workspaceByManifest = new Map();
  for (const pkg of workspaceMeta.packages ?? []) {
    workspaceByManifest.set(safeRealpath(pkg.manifest_path), pkg);
  }

  // 3. Parse root Cargo.lock for source + checksum verification.
  const lockPath = join(workspaceRoot, 'Cargo.lock');
  if (!existsSync(lockPath)) {
    throw new Error(`Workspace Cargo.lock not found at ${lockPath}`);
  }
  const cargoHome = env.CARGO_HOME
    ? resolve(runCwd, env.CARGO_HOME)
    : join(homedir(), '.cargo');
  const candidatesByEntry = localManifestCandidates(treeEntries, cargoHome);
  const { lockPackages, manifests } = readCargoToml(
    lockPath,
    [...new Set(candidatesByEntry.flatMap((candidates) => candidates.map(({ path }) => path)))],
    { cwd: runCwd, env },
  );
  const lockByNameVersion = indexLockPackages(lockPackages);

  // Resolve selected packages locally before asking Cargo for full metadata.
  const selected = treeEntries.map((treeEntry, index) => {
    const { kind, lockEntry } = matchLockEntry(treeEntry, lockByNameVersion);
    const candidates = candidatesByEntry[index];
    let meta = null;

    if (kind === 'path') {
      const path = join(treeEntry.sourceDisplay, 'Cargo.toml');
      const wsPkg = workspaceByManifest.get(safeRealpath(path));
      meta = wsPkg?.name === treeEntry.name && wsPkg.version === treeEntry.version
        ? wsPkg : manifestMetadata(manifests[path], path, treeEntry);
    } else if (kind === 'crates-io') {
      meta = locateCratesIoManifest(treeEntry, lockEntry, cargoHome, candidates, manifests);
    } else if (kind === 'git') {
      const { revision } = gitSourceParts(lockEntry.source);
      const hits = candidates
        .filter((candidate) => candidate.revision === revision)
        .map(({ path }) => manifestMetadata(manifests[path], path, treeEntry))
        .filter(Boolean);
      if (hits.length === 1) meta = hits[0];
    }
    return { treeEntry, kind, lockEntry, meta };
  });

  // 5. Tier 2 fallback: ONLY when local lookup couldn't resolve a selected crate
  //    (e.g. custom source replacement / vendored sources / external workspace
  //    inheritance). Still strictly filtered to the exact `cargo tree` set.
  const unresolved = selected.filter((item) => !item.meta);
  const usedMetadataFallback = unresolved.length > 0;
  if (usedMetadataFallback) {
    const fullMeta = JSON.parse(
      runCargo(
        cargoCommand,
        [
          'metadata',
          '--format-version', '1',
          '--locked',
          '--manifest-path', absManifest,
          '--filter-platform', target,
          ...offlineArgs,
        ],
        { cwd: runCwd, env },
      ),
    );
    const metaPackages = fullMeta.packages ?? [];
    const stillMissing = [];
    for (const item of unresolved) {
      const pkg = matchMetadataPackage(item, metaPackages);
      if (!pkg) {
        stillMissing.push(`${item.treeEntry.name} ${item.treeEntry.version}`);
        continue;
      }
      item.meta = pkg;
    }
    if (stillMissing.length > 0) {
      throw new Error(
        `Failed to resolve manifest metadata for cargo tree packages: ${stillMissing.join(', ')}`,
      );
    }
  }

  const resolved = selected.map(({ kind, lockEntry, meta }) => {
    const source = kind === 'path' ? null : (lockEntry?.source ?? meta.source ?? null);
    const repository = meta.repository ?? null;
    return {
      name: meta.name,
      version: meta.version,
      source,
      source_key: canonicalSourceKey(kind, source, meta.manifest_path, workspaceRoot, meta.name, meta.version),
      manifest_path: meta.manifest_path,
      license: meta.license ?? null,
      license_file: meta.license_file ?? null,
      repository: isLocalPathSource(repository) || /^file:/i.test(repository) ? null : repository,
      authors: Array.isArray(meta.authors) ? meta.authors : [],
    };
  });

  // Deterministic locale-independent ordering by (name, version, source_key).
  const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
  resolved.sort(
    (a, b) =>
      cmp(a.name, b.name) ||
      cmp(a.version, b.version) ||
      cmp(a.source_key, b.source_key),
  );

  return {
    package: packageName,
    target,
    edges: normalizedEdges,
    used_metadata_fallback: usedMetadataFallback,
    packages: resolved,
  };
}

function parseCliArgs(argv) {
  const opts = {
    manifestPath: '',
    packageName: '',
    target: '',
    edges: '',
    offline: false,
    cargoCommand: ['cargo'],
    includeManifestPaths: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--manifest-path') opts.manifestPath = argv[++i] ?? '';
    else if (arg === '--package' || arg === '-p') opts.packageName = argv[++i] ?? '';
    else if (arg === '--target') opts.target = argv[++i] ?? '';
    else if (arg === '--edges') opts.edges = argv[++i] ?? '';
    else if (arg === '--offline') opts.offline = true;
    else if (arg === '--include-manifest-paths') opts.includeManifestPaths = true;
    else if (arg === '--cargo-command') {
      const parsed = JSON.parse(argv[++i] ?? '[]');
      if (!Array.isArray(parsed) || parsed.length === 0 || !parsed.every((s) => typeof s === 'string')) {
        throw new Error('--cargo-command must be a non-empty JSON array of strings');
      }
      opts.cargoCommand = parsed;
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }
  return opts;
}

const invokedPath = process.argv[1] ? resolve(process.argv[1]) : '';
if (invokedPath === fileURLToPath(import.meta.url)) {
  const opts = parseCliArgs(process.argv.slice(2));
  const result = resolveRustDependencies(opts);
  const output = {
    package: result.package,
    target: result.target,
    edges: result.edges,
    used_metadata_fallback: result.used_metadata_fallback,
    packages: result.packages.map((pkg) => {
      if (opts.includeManifestPaths) return pkg;
      const { manifest_path: _omitted, ...publicPkg } = pkg;
      if (/^(?:(?:git|registry|sparse)\+)?file:/i.test(publicPkg.source)) {
        publicPkg.source_key = `local-source:${sha256Text(publicPkg.source).slice(0, 12)}`;
        publicPkg.source = null;
      }
      if (isLocalPathSource(publicPkg.license_file)) publicPkg.license_file = null;
      return publicPkg;
    }),
  };
  process.stdout.write(`${JSON.stringify(output, null, 2)}\n`);
}
