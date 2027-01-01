import { createHash } from 'node:crypto';
import {
  lstatSync,
  readdirSync,
  rmSync,
} from 'node:fs';
import { isAbsolute, join, relative, resolve, sep } from 'node:path';
import { REPO_ROOT, isCi } from '../context.mjs';

export const DEFAULT_LOCAL_CACHE_LIMIT_GB = 30;
export const LOCAL_CACHE_LIMIT_BYTES = DEFAULT_LOCAL_CACHE_LIMIT_GB * 1024 * 1024 * 1024;

// Project-local rebuildable caches only. Source trees, artifacts/ deliverables,
// bootstrapped iOS dependencies (.vendor/.build-tools) and global tool caches
// are intentionally excluded.
const CHILD_CACHE_ROOTS = [
  'apps/desktop/target',
  'apps/desktop/linux/target',
  'target',
  'apps/ios/.build',
];

const DIRECTORY_CACHE_ROOTS = [
  'scripts/node_modules',
  'packaging/desktop/node_modules',
  'platforms/linux/fcitx5-plugin/build',
  'apps/ios/Frameworks',
];

function formatGib(bytes) {
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB`;
}

function formatMib(bytes) {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

function isWithin(child, parent) {
  const rel = relative(parent, child);
  return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel));
}

// Never follow a linked ancestor into an external checkout or a shared cache.
function localDirectoryStat(root, directory) {
  if (directory === root || !isWithin(directory, root)) return null;
  let cursor = root;
  let stat;
  try {
    for (const component of relative(root, directory).split(sep)) {
      cursor = join(cursor, component);
      stat = lstatSync(cursor);
      if (!stat.isDirectory()) return null;
    }
    return stat;
  } catch {
    return null;
  }
}

function measurePath(targetPath) {
  let sizeBytes = 0;
  let mtimeMs = 0;
  let fileCount = 0;
  // Writes to a nested product need not change the cache root's timestamp.
  const identity = createHash('sha256');
  const stack = [targetPath];
  while (stack.length > 0) {
    const current = stack.pop();
    const info = lstatSync(current);
    identity.update(JSON.stringify([current, info.dev, info.ino, info.birthtimeMs,
      info.ctimeMs, info.mtimeMs, info.size]));
    mtimeMs = Math.max(mtimeMs, info.mtimeMs);
    if (info.isDirectory()) {
      for (const child of readdirSync(current).sort()) stack.push(join(current, child));
    } else if (info.isFile()) {
      sizeBytes += info.size;
      fileCount += 1;
    }
  }

  return { sizeBytes, mtimeMs, fileCount, identity: identity.digest('hex') };
}

function toCacheEntry(repoRoot, absolutePath) {
  const resolved = resolve(absolutePath);
  if (!localDirectoryStat(repoRoot, resolved)) return null;
  try {
    return {
      path: resolved,
      relativePath: relative(repoRoot, resolved).split(sep).join('/'),
      ...measurePath(resolved),
    };
  } catch {
    // A partial or disappearing tree is never eligible for deletion.
    return null;
  }
}

export function collectLocalCacheEntries({ repoRoot = REPO_ROOT } = {}) {
  const root = resolve(repoRoot);
  const entries = [];
  const seen = new Set();

  const add = (absolutePath) => {
    const entry = toCacheEntry(root, absolutePath);
    if (!entry || seen.has(entry.path)) return;
    seen.add(entry.path);
    entries.push(entry);
  };

  for (const rel of CHILD_CACHE_ROOTS) {
    const cacheRoot = join(root, rel);
    if (!localDirectoryStat(root, cacheRoot)) continue;
    let children;
    try {
      children = readdirSync(cacheRoot, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const child of children) {
      if (child.isDirectory()) add(join(cacheRoot, child.name));
    }
  }

  for (const rel of DIRECTORY_CACHE_ROOTS) {
    add(join(root, rel));
  }

  const iosRoot = join(root, 'apps', 'ios');
  if (localDirectoryStat(root, iosRoot)) {
    for (const child of readdirSync(iosRoot, { withFileTypes: true })) {
      if (child.isDirectory() && child.name.startsWith('DerivedData')) {
        add(join(iosRoot, child.name));
      }
    }
  }

  const packagesRoot = join(iosRoot, 'Packages');
  if (localDirectoryStat(root, packagesRoot)) {
    for (const packageEntry of readdirSync(packagesRoot, { withFileTypes: true })) {
      if (!packageEntry.isDirectory()) continue;
      add(join(packagesRoot, packageEntry.name, '.build'));
    }
  }

  return entries.sort((a, b) => a.relativePath.localeCompare(b.relativePath));
}

export function resolveLocalCacheLimitGb(rawLimit, env = process.env) {
  const candidate =
    rawLimit !== undefined && rawLimit !== null && rawLimit !== ''
      ? rawLimit
      : env.OPENLESS_LOCAL_CACHE_LIMIT_GB;
  if (candidate === undefined || candidate === null || candidate === '') {
    return DEFAULT_LOCAL_CACHE_LIMIT_GB;
  }
  const value = Number(candidate);
  if (!Number.isFinite(value) || value <= 0) {
    throw new Error(
      `Invalid local cache limit "${candidate}". Expected a positive number of GiB.`,
    );
  }
  return value;
}

export function planLocalCachePruning(
  entries,
  {
    limitBytes = LOCAL_CACHE_LIMIT_BYTES,
    preservePaths = [],
  } = {},
) {
  const uniqueEntries = [];
  const seen = new Set();
  for (const entry of entries) {
    const key = resolve(entry.path);
    if (seen.has(key)) continue;
    seen.add(key);
    uniqueEntries.push({ ...entry, path: key });
  }

  const preserved = preservePaths.map((item) => resolve(item));
  const isPreserved = (entryPath) =>
    preserved.some((item) => isWithin(entryPath, item) || isWithin(item, entryPath));

  const totalBefore = uniqueEntries.reduce((sum, entry) => sum + Number(entry.sizeBytes || 0), 0);
  const candidates = [...uniqueEntries].sort((a, b) => {
    const aProtected = isPreserved(a.path) ? 1 : 0;
    const bProtected = isPreserved(b.path) ? 1 : 0;
    if (aProtected !== bProtected) return aProtected - bProtected;
    const ageDiff = Number(a.mtimeMs || 0) - Number(b.mtimeMs || 0);
    if (ageDiff !== 0) return ageDiff;
    return String(a.relativePath || a.path).localeCompare(String(b.relativePath || b.path));
  });

  let retainedBytes = totalBefore;
  const toDelete = [];
  for (const entry of candidates) {
    if (retainedBytes <= limitBytes) break;
    if (isPreserved(entry.path)) continue;
    const size = Number(entry.sizeBytes || 0);
    if (size <= 0) continue;
    toDelete.push({ entry, reason: 'budget-lru' });
    retainedBytes -= size;
  }

  const deletedPaths = new Set(toDelete.map(({ entry }) => entry.path));
  const retained = uniqueEntries.filter((entry) => !deletedPaths.has(entry.path));
  return {
    totalBefore,
    retainedBytes,
    overLimitRemaining: Math.max(0, retainedBytes - limitBytes),
    toDelete,
    retained,
  };
}

function writeCacheReport(write, plan, { limitGb, deletedCount, failedCount, dryRun, prune, maxEntries = 0 }) {
  const lines = [
    '### Local Build Cache Report',
    `- Tracked entries: **${plan.retained.length + plan.toDelete.length}** (${formatGib(plan.totalBefore)})`,
    `- Local limit: **${Number(limitGb).toFixed(2)} GiB**`,
    `- Planned deletions: **${plan.toDelete.length}**`,
    `- Retained after plan: **${plan.retained.length}** (${formatGib(plan.retainedBytes)} / ${Number(limitGb).toFixed(2)} GiB)`,
  ];
  if (prune) {
    const dryRunSuffix = dryRun ? ' (dry-run)' : '';
    const failedSuffix = failedCount ? ` (failed: ${failedCount})` : '';
    lines.push(`- Deleted entries: **${deletedCount}**${failedSuffix}${dryRunSuffix}`);
  }
  if (plan.overLimitRemaining > 0) {
    lines.push(`- Still over limit: **${formatGib(plan.overLimitRemaining)}** (preserved active caches)`);
  }
  if (maxEntries > 0) {
    const allEntries = [...plan.retained, ...plan.toDelete.map(({ entry }) => entry)];
    lines.push('', '| Entry | Size | Last modified |', '| --- | ---: | --- |');
    for (const entry of allEntries.sort((a, b) => b.sizeBytes - a.sizeBytes).slice(0, maxEntries)) {
      lines.push(
        `| ${entry.relativePath || entry.path} | ${formatMib(entry.sizeBytes)} | ${new Date(entry.mtimeMs || 0).toISOString()} |`,
      );
    }
  }
  write(`${lines.join('\n')}\n`);
}

export function pruneLocalCaches({
  repoRoot = REPO_ROOT,
  env = process.env,
  limitGb,
  prune = false,
  dryRun = false,
  preservePaths = [],
  entries,
  write = (text) => process.stdout.write(text),
  verbose = false,
} = {}) {
  const resolvedLimitGb = resolveLocalCacheLimitGb(limitGb, env);
  const limitBytes = Math.round(resolvedLimitGb * 1024 * 1024 * 1024);
  const collected = entries ?? collectLocalCacheEntries({ repoRoot });
  const plan = planLocalCachePruning(collected, { limitBytes, preservePaths });

  let deletedCount = 0;
  let failedCount = 0;
  if (prune && plan.toDelete.length > 0) {
    for (const { entry, reason } of plan.toDelete) {
      const relativeLabel = entry.relativePath || entry.path;
      if (dryRun) {
        write(
          `[cache] would remove local cache ${formatMib(entry.sizeBytes)} (${reason}) ${relativeLabel}\n`,
        );
        deletedCount += 1;
        continue;
      }
      try {
        const stat = localDirectoryStat(resolve(repoRoot), entry.path);
        if (!stat) {
          throw new Error('Cache directory moved or is no longer local');
        }
        if (entry.identity !== measurePath(entry.path).identity) {
          throw new Error('Cache directory changed since measurement');
        }
        rmSync(entry.path, { recursive: true, force: true });
        write(
          `[cache] removed local cache ${formatMib(entry.sizeBytes)} (${reason}) ${relativeLabel}\n`,
        );
        deletedCount += 1;
      } catch (err) {
        failedCount += 1;
        write(`[cache] failed to remove ${relativeLabel}: ${err?.message || err}\n`);
      }
    }
  }

  writeCacheReport(write, plan, {
    limitGb: resolvedLimitGb,
    deletedCount,
    failedCount,
    dryRun,
    prune,
    maxEntries: verbose ? 50 : 0,
  });

  return { ...plan, limitGb: resolvedLimitGb, limitBytes, deletedCount, failedCount, dryRun };
}

export function enforceLocalCacheBudget({
  repoRoot = REPO_ROOT,
  env = process.env,
  limitGb,
  preservePaths = [],
  dryRun = false,
  write = (text) => process.stdout.write(text),
} = {}) {
  if (!dryRun && isCi(env)) return null;
  const resolvedLimitGb = resolveLocalCacheLimitGb(limitGb, env);
  const limitBytes = Math.round(resolvedLimitGb * 1024 * 1024 * 1024);
  const entries = collectLocalCacheEntries({ repoRoot });
  const totalBefore = entries.reduce((sum, entry) => sum + Number(entry.sizeBytes || 0), 0);
  if (totalBefore <= limitBytes) {
    return { totalBefore, retainedBytes: totalBefore, limitGb: resolvedLimitGb, limitBytes, toDelete: [], retained: entries };
  }

  write(
    `[cache] Local build cache ${formatGib(totalBefore)} exceeds ${formatGib(limitBytes)}; pruning least-recently-used entries\n`,
  );
  return pruneLocalCaches({
    repoRoot,
    env,
    limitGb: resolvedLimitGb,
    prune: true,
    dryRun,
    preservePaths,
    entries,
    write,
  });
}
