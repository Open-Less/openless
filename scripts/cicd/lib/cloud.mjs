import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { gitBranch, resolveRepository, runCommand } from './context.mjs';

const VALID_CLOUD_PLATFORMS = new Set([
  'macos',
  'macos-aarch64',
  'macos-x86_64',
  'windows',
  'android',
  'ios',
  'harmony',
  'linux',
  'all',
]);

function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

export function triggerCloudBuild({
  platform = 'macos',
  ref = '',
  mode = 'fast',
  androidAbis = 'aarch64',
  macosRunner = '',
  smoke = false,
  wait = false,
  downloadDir = '',
  workflow = 'build.yml',
  repository = resolveRepository(),
  dryRun = false,
  env = process.env,
} = {}) {
  if (!VALID_CLOUD_PLATFORMS.has(platform)) {
    throw new Error(
      `Unsupported cloud platform "${platform}". Expected one of: ${[...VALID_CLOUD_PLATFORMS].join(', ')}`,
    );
  }
  const targetRef = ref || gitBranch() || 'beta';
  const startedAfter = new Date(Date.now() - 5000).toISOString();

  const args = [
    'workflow',
    'run',
    workflow,
    '--repo',
    repository,
    '--ref',
    targetRef,
    '-f',
    `platform=${platform}`,
    '-f',
    `mode=${mode}`,
  ];
  if (platform === 'android' || platform === 'all') {
    args.push('-f', `android_abis=${androidAbis}`);
  }
  if (macosRunner && (platform === 'macos' || platform === 'macos-aarch64' || platform === 'all')) {
    args.push('-f', `macos_arm_runner=${macosRunner}`);
  }
  if (smoke) {
    args.push('-f', 'smoke=true');
  }

  runCommand('gh', args, {
    env,
    dryRun,
    title: `Dispatch cloud build (${platform}, ref=${targetRef}, mode=${mode})`,
  });

  if (dryRun) {
    return { dryRun: true, platform, ref: targetRef, mode };
  }

  let runInfo = null;
  for (let attempt = 0; attempt < 10; attempt += 1) {
    sleepSync(2000);
    const listRes = runCommand(
      'gh',
      [
        'run',
        'list',
        '--repo',
        repository,
        '--workflow',
        workflow,
        '--branch',
        targetRef,
        '--event',
        'workflow_dispatch',
        '--limit',
        '10',
        '--json',
        'databaseId,url,status,createdAt,headSha,headBranch',
      ],
      { capture: true, allowFailure: true, env },
    );
    if (listRes.status === 0) {
      const runs = JSON.parse(listRes.stdout || '[]');
      runInfo =
        runs.find(
          (r) =>
            r.createdAt >= startedAfter &&
            (!r.headBranch || r.headBranch === targetRef || `refs/heads/${r.headBranch}` === targetRef),
        ) || null;
      if (runInfo) break;
    }
  }

  if (runInfo) {
    process.stdout.write(
      `[cloud] Run #${runInfo.databaseId}: ${runInfo.url} (commit=${runInfo.headSha?.slice(0, 8)})\n`,
    );
  } else {
    if (wait || downloadDir) {
      throw new Error(
        `Dispatched ${workflow} on ref=${targetRef}, but could not correlate the created workflow run within 20s.`,
      );
    }
    process.stdout.write(
      `[cloud] Dispatched ${workflow} on ref=${targetRef}. Inspect runs via: gh run list --workflow ${workflow}\n`,
    );
    return { platform, ref: targetRef, mode };
  }

  if (wait) {
    runCommand('gh', ['run', 'watch', String(runInfo.databaseId), '--repo', repository, '--exit-status'], {
      env,
      title: `Wait for cloud build run #${runInfo.databaseId}`,
    });
  }

  if (downloadDir) {
    const out = resolve(downloadDir);
    mkdirSync(out, { recursive: true });
    runCommand(
      'gh',
      ['run', 'download', String(runInfo.databaseId), '--repo', repository, '--dir', out],
      { env, title: `Download cloud build artifacts to ${out}` },
    );
  }

  return { ...runInfo, platform, ref: targetRef, mode };
}
