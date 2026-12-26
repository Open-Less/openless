import { resolveRepository, runCommand, writeStepSummary } from '../context.mjs';

export function extractCacheFamily(key) {
  const k = String(key ?? '');
  if (k.startsWith('node-cache-')) {
    // node-cache-macOS-arm64-npm-<sha> -> node-cache-macOS-arm64-npm
    return k.replace(/-[0-9a-f]{32,64}$/, '');
  }
  if (k.startsWith('frontend-dist-') || k.startsWith('windows-ime-')) {
    return k.replace(/-(?:[0-9a-f]{40}|[0-9a-f]{64})$/, '');
  }
  if (k.startsWith('node-modules-')) {
    return k.replace(/-[0-9a-f]{32,64}$/, '');
  }
  if (k.startsWith('rpm-cache-')) {
    return k.replace(/-[0-9a-f]{16,64}$/, '');
  }
  if (k.startsWith('rust-target-')) {
    return k.replace(/-[0-9a-f]{16}$/, '');
  }
  if (k.startsWith('cloud-sync-bin-')) {
    return k.replace(/-[0-9a-f]{40}-[0-9a-f]{16}$/, '');
  }
  if (k.startsWith('gradle-home-v1|')) {
    return k.replace(/-[0-9a-f]{40}$/, '');
  }
  if (/^gradle-[a-z-]+-v\d+-/.test(k)) {
    return k.replace(/-[0-9a-f]{16,64}$/, '');
  }
  if (/^(?:v\d+-rust-)/.test(k)) {
    return k.replace(/-[0-9a-f]{8}-[0-9a-f]{8}$/, '');
  }
  if (k.startsWith('ios-native-') || k.startsWith('ios-device-core-') || k.startsWith('harmony-rime-') || k.startsWith('mobile-rime-') || k.startsWith('rime-android-stage-')) {
    return k.replace(/-[0-9a-f]{16,64}$/, '');
  }
  return k;
}

export function planCachePruning(
  caches,
  {
    openPrNumbers = new Set(),
    keepPerFamily = 2,
    limitBytes = 8 * 1024 * 1024 * 1024,
  } = {},
) {
  const sorted = [...caches].sort(
    (a, b) => new Date(b.created_at || 0).getTime() - new Date(a.created_at || 0).getTime(),
  );

  const toDelete = [];
  const retained = [];
  const familyCounts = new Map();

  for (const entry of sorted) {
    const ref = entry.ref || '';
    const key = entry.key || '';
    const size = Number(entry.size_in_bytes || 0);

    const prMatch = /^refs\/pull\/(\d+)\//.exec(ref);
    if (prMatch && openPrNumbers !== null && !openPrNumbers.has(Number(prMatch[1]))) {
      toDelete.push({ entry, reason: 'closed-pr' });
      continue;
    }

    if (
      size === 0 ||
      key.includes('macos-msrv') ||
      key.includes('windows-msrv')
    ) {
      toDelete.push({ entry, reason: 'retired-or-empty' });
      continue;
    }

    const familyKey = `${ref}::${extractCacheFamily(key)}`;
    const seen = familyCounts.get(familyKey) ?? 0;
    if (seen >= keepPerFamily) {
      toDelete.push({ entry, reason: `superseded-generation(>${keepPerFamily})` });
      continue;
    }
    familyCounts.set(familyKey, seen + 1);
    retained.push(entry);
  }

  // 4. Keep the newest generation of shared branch caches ahead of older or isolated entries.
  let retainedBytes = retained.reduce((sum, c) => sum + Number(c.size_in_bytes || 0), 0);
  if (retainedBytes > limitBytes) {
    const byAge = (a, b) =>
      new Date(a.last_accessed_at || a.created_at || 0).getTime() -
      new Date(b.last_accessed_at || b.created_at || 0).getTime();
    const sharedFamilies = new Set();
    const sharedLatest = new Set();
    for (const entry of retained) {
      if (entry.ref !== 'refs/heads/main' && entry.ref !== 'refs/heads/beta') continue;
      const family = `${entry.ref}::${extractCacheFamily(entry.key)}`;
      if (sharedFamilies.has(family)) continue;
      sharedFamilies.add(family);
      sharedLatest.add(entry.id);
    }
    // A cold Android build can exhaust Maven Central's shared runner quota.
    // Evict the latest shared dependency snapshot last, still within budget.
    const priority = (entry) => {
      if (!sharedLatest.has(entry.id)) return 0;
      return entry.key.startsWith('gradle-android-v1-') ? 2 : 1;
    };
    const evictable = [...retained].sort((a, b) => priority(a) - priority(b) || byAge(a, b));
    const evictedIds = new Set();
    for (const candidate of evictable) {
      if (retainedBytes <= limitBytes) break;
      evictedIds.add(candidate.id);
      retainedBytes -= Number(candidate.size_in_bytes || 0);
      toDelete.push({ entry: candidate, reason: 'budget-lru' });
    }
    return {
      toDelete,
      retained: retained.filter((c) => !evictedIds.has(c.id)),
      retainedBytes,
    };
  }

  return { toDelete, retained, retainedBytes };
}

export function manageCaches({
  repository = resolveRepository(),
  prune = false,
  keepPerFamily = 2,
  limitGb = 8,
  dryRun = false,
  env = process.env,
} = {}) {
  const cachesRes = runCommand(
    'gh',
    ['api', '--paginate', `repos/${repository}/actions/caches?per_page=100`, '--jq', '.actions_caches[]'],
    { capture: true, env },
  );
  const caches = cachesRes.stdout
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => JSON.parse(line));

  const prsRes = runCommand(
    'gh',
    ['api', '--paginate', `repos/${repository}/pulls?state=open&per_page=100`, '--jq', '.[].number'],
    { capture: true, allowFailure: true, env },
  );
  const openPrNumbers =
    prsRes.status === 0
      ? new Set(
          prsRes.stdout
            .split('\n')
            .map((s) => Number(s.trim()))
            .filter((n) => Number.isInteger(n) && n > 0),
        )
      : null;

  const totalBefore = caches.reduce((s, c) => s + Number(c.size_in_bytes || 0), 0);
  const limitBytes = Math.round(Number(limitGb) * 1024 * 1024 * 1024);
  const plan = planCachePruning(caches, {
    openPrNumbers,
    keepPerFamily,
    limitBytes,
  });

  const formatMb = (bytes) => `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
  const formatGb = (bytes) => `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GiB`;

  const lines = [
    `### GitHub Actions Cache Report (${repository})`,
    `- Active entries before: **${caches.length}** (${formatGb(totalBefore)})`,
    `- Planned deletions: **${plan.toDelete.length}**`,
    `- Retained after plan: **${plan.retained.length}** (${formatGb(plan.retainedBytes)} / ${limitGb} GiB target)`,
    '',
  ];

  if (prune && plan.toDelete.length > 0) {
    let deletedCount = 0;
    let failedCount = 0;
    for (const { entry, reason } of plan.toDelete) {
      process.stdout.write(
        `[cache] deleting id=${entry.id} (${formatMb(entry.size_in_bytes)}, ${reason}) ${entry.ref} ${entry.key}\n`,
      );
      if (!dryRun) {
        const del = runCommand(
          'gh',
          ['api', '--method', 'DELETE', `repos/${repository}/actions/caches/${entry.id}`],
          { capture: true, allowFailure: true, env },
        );
        if (del.status === 0) {
          deletedCount += 1;
        } else {
          failedCount += 1;
        }
      } else {
        deletedCount += 1;
      }
    }
    lines.push(
      `- Deleted entries: **${deletedCount}**${failedCount ? ` (failed: ${failedCount})` : ''}${dryRun ? ' (dry-run)' : ''}`,
    );
  }

  const summary = lines.join('\n');
  process.stdout.write(`${summary}\n`);
  writeStepSummary(summary, env);
  return { totalBefore, ...plan };
}
