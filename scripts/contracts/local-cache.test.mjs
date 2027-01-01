import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  DEFAULT_LOCAL_CACHE_LIMIT_GB,
  collectLocalCacheEntries,
  enforceLocalCacheBudget,
  planLocalCachePruning,
  pruneLocalCaches,
  resolveLocalCacheLimitGb,
} from '../cicd/lib/cache/local.mjs';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

const sandbox = mkdtempSync(join(tmpdir(), 'openless-local-cache-test-'));
const GiB = 1024 * 1024 * 1024;
const MiB = 1024 * 1024;

function touchTree(root, mtimeSeconds) {
  if (!existsSync(root)) return;
  const when = new Date(mtimeSeconds * 1000);
  const stack = [root];
  while (stack.length > 0) {
    const current = stack.pop();
    const info = lstatSync(current);
    if (info.isDirectory()) {
      for (const child of readdirSync(current)) stack.push(join(current, child));
    }
    utimesSync(current, when, when);
  }
}

function writeSizedFile(filePath, sizeBytes, mtimeSeconds) {
  mkdirSync(join(filePath, '..'), { recursive: true });
  writeFileSync(filePath, Buffer.alloc(sizeBytes, 1));
  touchTree(join(filePath, '..'), mtimeSeconds);
}

try {
  const repoRoot = join(sandbox, 'repo');
  // Fake tracked cache roots with distinct ages and sizes.
  writeSizedFile(join(repoRoot, 'apps/desktop/target/debug/deps/a.bin'), 4 * MiB, 1000);
  writeSizedFile(join(repoRoot, 'apps/desktop/target/release/deps/b.bin'), 6 * MiB, 3000);
  writeSizedFile(join(repoRoot, 'apps/desktop/linux/target/debug/c.bin'), 3 * MiB, 2000);
  writeSizedFile(join(repoRoot, 'scripts/node_modules/pkg/index.js'), 2 * MiB, 2500);
  writeSizedFile(join(repoRoot, 'target/debug/deps/core.rlib'), 1 * MiB, 3500);
  writeSizedFile(join(repoRoot, 'apps/ios/Packages/OpenLessShared/.build/out/x.bin'), 5 * MiB, 1500);
  writeSizedFile(join(repoRoot, 'apps/ios/DerivedData/Build/Products/x.bin'), 7 * MiB, 500);
  // Dependency sources, settings and a linked build directory must survive pruning.
  writeSizedFile(join(repoRoot, 'apps/ios/.vendor/librime/src/x.c'), 1, 100);
  writeSizedFile(join(repoRoot, 'apps/ios/.build-tools/XcodeGen/x.bin'), 1, 100);
  writeSizedFile(join(repoRoot, 'artifacts/macos/OpenLess.dmg'), 1, 100);
  const settings = join(repoRoot, 'apps/ios/Packages/OpenLessShared/.swiftpm/configuration/mirrors.json');
  const outside = join(sandbox, 'outside');
  const externalFile = join(outside, 'desktop/node_modules/shared/index.js');
  writeSizedFile(settings, 1, 100);
  writeSizedFile(externalFile, 1, 100);
  symlinkSync(outside, join(repoRoot, 'packaging'), process.platform === 'win32' ? 'junction' : 'dir');
  // Normalize each cache root timestamp after creating nested files/directories.
  touchTree(join(repoRoot, 'apps/desktop/target/debug'), 1000);
  touchTree(join(repoRoot, 'apps/ios/Packages/OpenLessShared/.build'), 1500);
  touchTree(join(repoRoot, 'apps/desktop/linux/target/debug'), 2000);
  touchTree(join(repoRoot, 'scripts/node_modules'), 2500);
  touchTree(join(repoRoot, 'apps/desktop/target/release'), 3000);
  touchTree(join(repoRoot, 'target/debug'), 3500);
  touchTree(join(repoRoot, 'apps/ios/DerivedData'), 500);

  const entries = collectLocalCacheEntries({ repoRoot });
  const relativePaths = entries.map((entry) => entry.relativePath).sort();
  assert.deepEqual(relativePaths, [
    'apps/desktop/linux/target/debug',
    'apps/desktop/target/debug',
    'apps/desktop/target/release',
    'apps/ios/DerivedData',
    'apps/ios/Packages/OpenLessShared/.build',
    'scripts/node_modules',
    'target/debug',
  ]);
  assert.equal(entries.reduce((sum, entry) => sum + entry.sizeBytes, 0), 28 * MiB);

  // Under the 30 GiB default nothing is planned.
  const under = planLocalCachePruning(entries, { limitBytes: 30 * GiB });
  assert.equal(under.toDelete.length, 0);
  assert.equal(under.retainedBytes, 28 * MiB);
  assert.equal(DEFAULT_LOCAL_CACHE_LIMIT_GB, 30);

  // Over budget: oldest entries are removed first until under the limit.
  const oldestFirst = planLocalCachePruning(entries, { limitBytes: 20 * MiB });
  assert.deepEqual(
    oldestFirst.toDelete.map(({ entry }) => entry.relativePath),
    [
      'apps/ios/DerivedData',
      'apps/desktop/target/debug',
    ],
  );
  assert.equal(oldestFirst.retainedBytes, 17 * MiB);

  // The active/just-built cache can be preserved even when it is oldest.
  const preserved = planLocalCachePruning(entries, {
    limitBytes: 10 * MiB,
    preservePaths: [join(repoRoot, 'apps/desktop/target/debug')],
  });
  assert.equal(
    preserved.toDelete.some(({ entry }) => entry.relativePath === 'apps/desktop/target/debug'),
    false,
  );
  assert.ok(preserved.retainedBytes <= 10 * MiB);
  assert.ok(preserved.retained.some((entry) => entry.relativePath === 'apps/desktop/target/debug'));

  // Prune executor removes selected directories and reports the result.
  const messages = [];
  const pruned = pruneLocalCaches({
    repoRoot,
    limitGb: 20 / 1024,
    prune: true,
    write: (text) => messages.push(text),
  });
  assert.equal(pruned.deletedCount, 2);
  assert.equal(pruned.failedCount, 0);
  assert.equal(existsSync(join(repoRoot, 'apps/ios/DerivedData')), false);
  assert.equal(existsSync(join(repoRoot, 'apps/desktop/target/debug')), false);
  assert.equal(existsSync(join(repoRoot, 'apps/desktop/target/release')), true);
  assert.equal(existsSync(join(repoRoot, 'scripts/node_modules')), true);
  assert.match(messages.join(''), /Local Build Cache Report/);
  assert.match(messages.join(''), /removed local cache/);

  // Dry-run reports but never deletes.
  const dryRunMessages = [];
  const dryRun = pruneLocalCaches({
    repoRoot,
    limitGb: 1 / 1024,
    prune: true,
    dryRun: true,
    write: (text) => dryRunMessages.push(text),
  });
  assert.ok(dryRun.deletedCount > 0);
  assert.equal(existsSync(join(repoRoot, 'apps/desktop/target/release')), true);
  assert.match(dryRunMessages.join(''), /would remove local cache/);
  assert.match(dryRunMessages.join(''), /\(dry-run\)/);

  // Auto-enforcement is a no-op when under budget and skips CI runs.
  const underMessages = [];
  const underResult = enforceLocalCacheBudget({
    repoRoot,
    env: { OPENLESS_LOCAL_CACHE_LIMIT_GB: '1' },
    write: (text) => underMessages.push(text),
  });
  assert.equal(underResult.totalBefore, 17 * MiB);
  assert.equal(underResult.toDelete.length, 0);
  assert.equal(underMessages.length, 0);
  assert.equal(enforceLocalCacheBudget({ repoRoot, env: { CI: 'true' } }), null);

  const overMessages = [];
  const overResult = enforceLocalCacheBudget({
    repoRoot,
    env: { OPENLESS_LOCAL_CACHE_LIMIT_GB: '0.005' },
    write: (text) => overMessages.push(text),
  });
  assert.ok(overResult.deletedCount > 0);
  assert.match(overMessages.join(''), /exceeds/);
  assert.ok(existsSync(settings));
  assert.ok(existsSync(externalFile));

  // A cache rebuilt between collection and deletion is a different generation.
  const concurrentRepo = join(sandbox, 'concurrent');
  const debugCache = join(concurrentRepo, 'target/debug');
  const originalCache = join(sandbox, 'previous-debug');
  const newArtifact = join(debugCache, 'deps/new.rlib');
  const concurrentMessages = [];
  writeSizedFile(join(debugCache, 'deps/old.rlib'), 2 * MiB, 1000);
  const concurrent = enforceLocalCacheBudget({
    repoRoot: concurrentRepo,
    env: {},
    limitGb: 1 / 1024,
    write: (text) => {
      concurrentMessages.push(text);
      if (text.includes('exceeds')) {
        renameSync(debugCache, originalCache);
        writeSizedFile(newArtifact, 2 * MiB, 3000);
      }
    },
  });
  assert.ok(existsSync(newArtifact));
  assert.ok(existsSync(join(originalCache, 'deps/old.rlib')));
  assert.equal(concurrent.deletedCount, 0);
  assert.equal(concurrent.failedCount, 1);
  assert.match(concurrentMessages.join(''), /cache directory changed since measurement/i);

  for (const product of [
    'target/debug/deps/openless',
    'apps/ios/.build/DerivedData/Build/Products/Debug-iphonesimulator/OpenLess.app/OpenLess',
  ]) {
    const repoRoot = mkdtempSync(join(sandbox, 'active-'));
    const file = join(repoRoot, product);
    writeSizedFile(file, 2 * MiB, 1000);
    const result = enforceLocalCacheBudget({
      repoRoot, env: {}, limitGb: 1 / 1024,
      write(message) {
        if (message.includes('exceeds')) {
          writeFileSync(file, Buffer.alloc(2 * MiB, 2));
          utimesSync(file, 1000, 1000);
        }
      },
    });
    assert.ok(existsSync(file), 'do not remove a newly written ' + product);
    assert.equal(result.deletedCount, 0);
    assert.equal(result.failedCount, 1);
  }

  // Limit resolution.
  assert.equal(resolveLocalCacheLimitGb(undefined, {}), 30);
  assert.equal(resolveLocalCacheLimitGb(12, {}), 12);
  assert.equal(resolveLocalCacheLimitGb(undefined, { OPENLESS_LOCAL_CACHE_LIMIT_GB: '30' }), 30);
  assert.throws(() => resolveLocalCacheLimitGb(0, {}), /Invalid local cache limit/);
  assert.throws(() => resolveLocalCacheLimitGb('nope', {}), /Invalid local cache limit/);

  const cliReport = spawnSync(
    process.execPath,
    ['scripts/cicd/cli.mjs', 'cache', 'local', 'report', '--limit-gb', '30', '--dry-run'],
    { cwd: REPO_ROOT, encoding: 'utf8' },
  );
  assert.equal(cliReport.status, 0, cliReport.stderr);
  assert.match(cliReport.stdout, /Local Build Cache Report/);
  assert.match(cliReport.stdout, /Local limit: \*\*30\.00 GiB\*\*/);
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('local-cache.test.mjs passed');
