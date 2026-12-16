import { execFile } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { promisify } from 'node:util';
import { gitBranch, resolveRepository, runCommand } from './context.mjs';

export const pausedPlatforms = new Set(['android', 'harmony']);

export function requireActivePlatform(platform) {
  if (pausedPlatforms.has(platform)) {
    throw new Error(`Builds and distribution are paused for ${platform}.`);
  }
}

const VALID_CLOUD_PLATFORMS = new Set([
  'macos',
  'macos-aarch64',
  'macos-x86_64',
  'windows',
  'ios',
  'linux',
  'all',
]);

function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

const LINUX_PACKAGE = 'openless-linux-x86_64';
const execFileAsync = promisify(execFile);

// Linux Build produces one release configuration for both dispatch modes.
async function findLinuxPackage(repository, ref, env) {
  const branch = ref.replace(/^refs\/heads\//, '');
  const encoded = encodeURIComponent(branch);
  const api = async (path, filter) => {
    const args = ['api', `repos/${repository}/${path}`, '--jq', filter];
    try {
      return await execFileAsync('gh', args, { env, timeout: 15000 });
    } catch (error) {
      if (/HTTP 404/.test(error.stderr ?? '')) throw error;
      return execFileAsync('gh', args, { env, timeout: 30000 });
    }
  };
  // Fetch only metadata. A miss (including expired packages, lookup errors or
  // history outside these bounded pages) falls through to an ordinary build.
  const lookups = await Promise.allSettled([
    api(`branches/${encoded}`, '.commit.sha'),
    api(`actions/workflows/build.yml/runs?branch=${encoded}&event=workflow_dispatch&status=success&per_page=100`,
      '[.workflow_runs[] | select(.head_repository.id == .repository.id) | {id, head_sha, head_branch, html_url}]'),
    api(`actions/artifacts?name=${LINUX_PACKAGE}&per_page=100`,
      `[.artifacts[] | select(.name == "${LINUX_PACKAGE}" and .expired == false and .size_in_bytes > 0) | .workflow_run.id]`),
  ]);
  const failure = lookups.find(result => result.status === 'rejected');
  if (failure) {
    process.stderr.write(`[cloud] Package lookup unavailable: ${failure.reason.message}\n`);
    return null;
  }
  const [sha, runs, artifactRuns] = lookups.map(result => result.value.stdout.trim());
  if (!/^[0-9a-f]{40}$/.test(sha)) return null;
  const available = new Set(JSON.parse(artifactRuns));
  const run = JSON.parse(runs).find(r => r.head_sha === sha && r.head_branch === branch && available.has(r.id));
  return run ? { databaseId: run.id, url: run.html_url, headSha: sha, headBranch: branch } : null;
}

function downloadArtifacts(runId, repository, downloadDir, pattern, env) {
  const out = resolve(downloadDir);
  mkdirSync(out, { recursive: true });
  runCommand('gh', [
    'run', 'download', String(runId), '--repo', repository, '--dir', out,
    ...(pattern ? ['--pattern', pattern] : []),
  ], { env, title: `Download cloud build artifacts to ${out}` });
}

export async function triggerCloudBuild({
  platform = 'macos',
  ref = '',
  mode = 'fast',
  macosRunner = '',
  smoke = false,
  wait = false,
  reuse = false,
  downloadDir = '',
  workflow = 'build.yml',
  repository = resolveRepository(),
  dryRun = false,
  env = process.env,
} = {}) {
  requireActivePlatform(platform);
  if (!VALID_CLOUD_PLATFORMS.has(platform)) {
    throw new Error(
      `Unsupported cloud platform "${platform}". Expected one of: ${[...VALID_CLOUD_PLATFORMS].join(', ')}`,
    );
  }
  const targetRef = ref || gitBranch() || 'beta';
  const linuxBuild = platform === 'linux' && workflow === 'build.yml';
  if (reuse && (!linuxBuild || smoke || !['fast', 'release'].includes(mode))) {
    throw new Error('--reuse requires a Linux cloud package build without --smoke.');
  }
  if (reuse && !dryRun) {
    const previous = await findLinuxPackage(repository, targetRef, env);
    if (previous) {
      if (downloadDir) downloadArtifacts(previous.databaseId, repository, downloadDir, LINUX_PACKAGE, env);
      process.stdout.write(`[cloud] Reusing verified Linux packages from ${previous.url} (commit=${previous.headSha})\n`);
      return { ...previous, platform, ref: targetRef, mode, reused: true };
    }
  }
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
  if (macosRunner && (platform === 'macos' || platform === 'macos-aarch64' || platform === 'all')) {
    args.push('-f', `macos_arm_runner=${macosRunner}`);
  }
  if (smoke) {
    args.push('-f', 'smoke=true');
  }

  const dispatch = runCommand('gh', args, {
    env,
    dryRun,
    capture: true,
    title: `Dispatch cloud build (${platform}, ref=${targetRef}, mode=${mode})`,
  });

  if (dryRun) {
    return { dryRun: true, platform, ref: targetRef, mode };
  }

  const dispatchedRun = dispatch.stdout.match(/(https:\/\/[^\s]+\/actions\/runs\/(\d+))\s*$/);
  let runInfo = dispatchedRun ? { databaseId: Number(dispatchedRun[2]), url: dispatchedRun[1] } : null;
  for (let attempt = 0; !runInfo && attempt < 10; attempt += 1) {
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
      `[cloud] Run #${runInfo.databaseId}: ${runInfo.url}\n`,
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

  if (wait || downloadDir) {
    runCommand('gh', ['run', 'watch', String(runInfo.databaseId), '--repo', repository, '--exit-status'], {
      env,
      title: `Wait for cloud build run #${runInfo.databaseId}`,
    });
  }

  if (downloadDir) {
    downloadArtifacts(runInfo.databaseId, repository, downloadDir, linuxBuild ? LINUX_PACKAGE : '', env);
  }

  return { ...runInfo, platform, ref: targetRef, mode };
}
