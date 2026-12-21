import { mkdirSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';
import {
  gitBranch,
  gitSha,
  resolveRepository,
  runCommand,
} from '../context.mjs';
import { organizeDownloadedArtifacts } from '../artifacts.mjs';
import {
  checkVersionConsistency,
  parseReleaseTag,
  parseVersion,
  readVersionState,
  syncVersion,
} from '../version.mjs';

function sleepSync(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

function git(args, { dryRun = false, capture = true, allowFailure = false, env = process.env } = {}) {
  return runCommand('git', args, { dryRun, capture, allowFailure, env });
}

function workingTreeIsClean(env) {
  const status = git(['status', '--porcelain'], { env });
  return !status.stdout.trim();
}

function changedVersionFiles(env) {
  const tracked = git(['diff', '--name-only'], { env });
  const untracked = git(['ls-files', '--others', '--exclude-standard'], { env });
  return [...new Set(
    `${tracked.stdout}\n${untracked.stdout}`
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean),
  )];
}

function nextVersionPlan(initial, { version, revision, iosBuildNumber, bumpRevision, bumpIos }) {
  return {
    version: version || initial.version,
    revision: String(
      revision ?? (bumpRevision ? Number(initial.revision) + 1 : initial.revision),
    ),
    iosBuildNumber: String(
      iosBuildNumber ?? (bumpIos ? Number(initial.iosBuildNumber) + 1 : initial.iosBuildNumber),
    ),
  };
}

function applyVersionChange(plan, { version, revision, iosBuildNumber, bumpRevision, bumpIos }, { dryRun, env }) {
  if (dryRun) {
    process.stdout.write(
      `[dry-run] sync version -> ${plan.version} ` +
        `(revision=${plan.revision}, iosBuild=${plan.iosBuildNumber})\n`,
    );
    return {
      ...plan,
      parsed: parseVersion(plan.version),
      source: 'dry-run',
    };
  }

  const synced = syncVersion({
    newVersion: version || undefined,
    revision,
    iosBuildNumber,
    bumpRevision,
    bumpIos,
  });
  const changed = changedVersionFiles(env);
  if (changed.length > 0) {
    git(['add', '--', ...changed], { capture: false, env });
    git(['commit', '-m', `chore(release): ${synced.version}`], { capture: false, env });
    process.stdout.write(`[release] Committed version sync for ${synced.version}\n`);
  }
  return synced.state;
}

function dispatchReleaseWorkflow({ tag, beta, draft, repository, ref, wait, dryRun, env }) {
  const startedAfter = new Date(Date.now() - 5000).toISOString();
  const args = [
    'workflow',
    'run',
    'release.yml',
    '--repo',
    repository,
    '--ref',
    ref || tag,
    '-f',
    `tag=${tag}`,
    '-f',
    'platforms=all',
    '-f',
    `publish_beta=${beta && !draft}`,
    '-f',
    `skip_candidate=${beta && !draft ? 'true' : 'false'}`,
  ];
  const dispatch = runCommand('gh', args, {
    env,
    dryRun,
    capture: true,
    title: `Dispatch release workflow (${tag}, channel=${beta ? 'beta' : 'stable'})`,
  });
  if (dryRun) return { dryRun: true, databaseId: null, url: '' };

  const dispatchedRun = dispatch.stdout.match(/(https:\/\/[^\s]+\/actions\/runs\/(\d+))\s*$/);
  let runInfo = dispatchedRun ? { databaseId: Number(dispatchedRun[2]), url: dispatchedRun[1] } : null;
  const headSha = gitSha();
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
        'release.yml',
        '--event',
        'workflow_dispatch',
        '--limit',
        '10',
        '--json',
        'databaseId,url,status,createdAt,headSha,headBranch',
      ],
      { capture: true, allowFailure: true, env },
    );
    if (listRes.status !== 0) continue;
    const runs = JSON.parse(listRes.stdout || '[]');
    runInfo =
      runs.find(
        (run) =>
          run.createdAt >= startedAfter &&
          (run.headBranch === tag ||
            run.headBranch === ref ||
            (!run.headBranch && run.headSha === headSha)),
      ) || null;
    if (runInfo) break;
  }
  if (!runInfo) {
    throw new Error(
      `Dispatched release.yml for ${tag}, but could not correlate the created workflow run within 20s.`,
    );
  }
  process.stdout.write(`[release] Run #${runInfo.databaseId}: ${runInfo.url}\n`);
  if (wait) {
    runCommand('gh', ['run', 'watch', String(runInfo.databaseId), '--repo', repository, '--exit-status'], {
      env,
      title: `Wait for release workflow run #${runInfo.databaseId}`,
    });
  }
  return { ...runInfo, ref: ref || tag };
}

function findPushReleaseRun({ tag, headSha, repository, startedAfter, env }) {
  for (let attempt = 0; attempt < 15; attempt += 1) {
    const listRes = runCommand(
      'gh',
      [
        'run',
        'list',
        '--repo',
        repository,
        '--workflow',
        'release.yml',
        '--event',
        'push',
        '--limit',
        '20',
        '--json',
        'databaseId,url,status,conclusion,headSha,headBranch,createdAt',
      ],
      { capture: true, allowFailure: true, env },
    );
    if (listRes.status === 0) {
      const runs = JSON.parse(listRes.stdout || '[]');
      const match = runs.find(
        (run) => run.headSha === headSha && run.createdAt >= startedAfter,
      );
      if (match) return match;
    }
    sleepSync(2000);
  }
  return null;
}

function watchWorkflowRun(run, repository, env) {
  process.stdout.write(`[release] Run #${run.databaseId}: ${run.url}\n`);
  runCommand('gh', ['run', 'watch', String(run.databaseId), '--repo', repository, '--exit-status'], {
    env,
    title: `Wait for release workflow run #${run.databaseId}`,
  });
  return run;
}

function downloadReleaseAssets(tag, repository, downloadDir, env) {
  const root = resolve(downloadDir);
  mkdirSync(root, { recursive: true });
  const staging = join(root, `.release-download-${process.pid}-${Date.now().toString(36)}`);
  mkdirSync(staging, { recursive: true });
  try {
    runCommand(
      'gh',
      ['release', 'download', tag, '--repo', repository, '--dir', staging, '--clobber'],
      { env, title: `Download release assets for ${tag} to ${root}` },
    );
    const organized = organizeDownloadedArtifacts(staging, root, { clean: true });
    process.stdout.write(
      `[release] Artifacts organized into ${root} (${organized.moved} files: ${organized.platforms.join(', ') || 'none'})\n`,
    );
    return organized;
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

function readRelease(tag, repository, env) {
  const res = runCommand(
    'gh',
    ['release', 'view', tag, '--repo', repository, '--json', 'isDraft,isPrerelease,assets,url'],
    { capture: true, allowFailure: true, env },
  );
  if (res.status !== 0) {
    if (/release not found|HTTP 404/i.test(res.stderr ?? '')) return null;
    throw new Error(`Failed to query release ${tag}: ${res.stderr.trim()}`);
  }
  return JSON.parse(res.stdout);
}

function publishStableDraft({ tag, repository, dryRun, env }) {
  if (dryRun) {
    runCommand(
      'gh',
      ['release', 'edit', tag, '--repo', repository, '--draft=false', '--prerelease=false', '--latest'],
      { env, dryRun: true, title: `Publish stable release ${tag}` },
    );
    return { published: true, dryRun: true };
  }
  const release = readRelease(tag, repository, env);
  if (!release) throw new Error(`Release ${tag} does not exist after the release workflow.`);
  if (!release.isDraft) {
    process.stdout.write(`[release] ${tag} is already published: ${release.url}\n`);
    return { published: true, alreadyPublished: true, url: release.url };
  }
  const names = (release.assets ?? []).map((asset) => asset.name);
  const has = (pattern) =>
    names.some((name) => (pattern instanceof RegExp ? pattern.test(name) : name === pattern));
  const required = [
    ['SHA256SUMS', 'SHA256SUMS'],
    ['OpenLess_aarch64.app.tar.gz', 'OpenLess_aarch64.app.tar.gz'],
    ['OpenLess_x86_64.app.tar.gz', 'OpenLess_x86_64.app.tar.gz'],
    ['macOS aarch64 DMG', /^OpenLess_.+_aarch64\.dmg$/],
    ['macOS x64 DMG', /^OpenLess_.+_x64\.dmg$/],
    ['Windows x64 installer', /^OpenLess_.+_x64-setup\.exe$/],
  ];
  const missing = required.filter(([, pattern]) => !has(pattern)).map(([label]) => label);
  if (missing.length > 0) {
    throw new Error(
      `Draft release ${tag} is missing required assets before publication: ${missing.join(', ')}`,
    );
  }
  runCommand(
    'gh',
    ['release', 'edit', tag, '--repo', repository, '--draft=false', '--prerelease=false', '--latest'],
    { env, title: `Publish stable release ${tag}` },
  );
  const published = readRelease(tag, repository, env);
  if (!published || published.isDraft) {
    throw new Error(`GitHub did not publish stable release ${tag}`);
  }
  process.stdout.write(`[release] Published stable release: ${published.url}\n`);
  return { published: true, url: published.url };
}

function createOrVerifyTag({ tag, head, dryRun, env }) {
  if (dryRun) {
    process.stdout.write(`[dry-run] git tag ${tag} <HEAD>\n`);
    return { remoteTagExists: false };
  }
  const localTag = git(['rev-parse', '-q', '--verify', `refs/tags/${tag}^{commit}`], {
    allowFailure: true,
    env,
  });
  const remoteTag = git(
    ['ls-remote', '--tags', 'origin', `refs/tags/${tag}`, `refs/tags/${tag}^{}`],
    { allowFailure: true, env },
  );
  const remoteLines = (remoteTag.stdout || '').trim().split(/\r?\n/).filter(Boolean);
  const remoteSha = remoteLines.length
    ? (remoteLines.find((line) => line.endsWith('^{}')) || remoteLines[remoteLines.length - 1])
        .split(/\s+/)[0]
    : '';
  if (remoteSha && remoteSha !== head) {
    throw new Error(
      `Remote tag ${tag} already exists at ${remoteSha}, expected ${head}. Refusing to move a release tag.`,
    );
  }
  if (localTag.status === 0 && localTag.stdout.trim() !== head) {
    throw new Error(
      `Tag ${tag} already exists at ${localTag.stdout.trim()}, expected ${head}. Refusing to move a release tag.`,
    );
  }
  if (localTag.status !== 0) {
    git(['tag', tag, head], { capture: false, env });
    process.stdout.write(`[release] Tagged ${head} as ${tag}\n`);
  }
  return { remoteTagExists: Boolean(remoteSha) };
}

function pushReleaseRefs({ tag, ref, push, dryRun, env }) {
  if (!push) return;
  const branch = ref || gitBranch();
  if (!branch && !dryRun) {
    throw new Error('Cannot determine the current branch for pushing. Pass --ref <branch>.');
  }
  if (branch && branch !== 'HEAD') {
    git(['push', 'origin', `HEAD:refs/heads/${branch}`], { dryRun, capture: false, env });
  }
  git(['push', 'origin', `refs/tags/${tag}`], { dryRun, capture: false, env });
}

function runReleaseWorkflow({
  tag,
  beta,
  draft,
  head,
  remoteTagExists,
  push,
  pushStartedAfter,
  ref,
  repository,
  wait,
  dryRun,
  env,
}) {
  if (dryRun) {
    return dispatchReleaseWorkflow({
      tag,
      beta,
      draft,
      repository,
      ref: ref || tag,
      wait,
      dryRun,
      env,
    });
  }

  let run = null;
  if (!remoteTagExists && push && wait) {
    // Pushing a new tag triggers release.yml on: push. Correlate that run
    // instead of dispatching a duplicate concurrent workflow.
    const pushRun = findPushReleaseRun({
      tag,
      headSha: head,
      repository,
      startedAfter: pushStartedAfter,
      env,
    });
    if (!pushRun) {
      throw new Error(
        `Pushed tag ${tag}, but could not correlate the release.yml run within 30s.`,
      );
    }
    run = watchWorkflowRun(pushRun, repository, env);
  }

  if (!wait) return null;
  if (!run) {
    return dispatchReleaseWorkflow({
      tag,
      beta,
      draft,
      repository,
      ref: ref || tag,
      wait,
      dryRun,
      env,
    });
  }

  if (beta && !draft) {
    const release = readRelease(tag, repository, env);
    if (release?.isDraft) {
      // A push-triggered run only auto-publishes when the repository variable
      // is enabled. Dispatch the signed full-Beta publisher explicitly.
      return dispatchReleaseWorkflow({
        tag,
        beta,
        draft,
        repository,
        ref: ref || tag,
        wait,
        dryRun,
        env,
      });
    }
  }
  return run;
}

export function runFullRelease({
  tag = '',
  version = '',
  revision,
  iosBuildNumber,
  bumpRevision = false,
  bumpIos = false,
  draft = false,
  push = true,
  commit = true,
  ref = '',
  wait = true,
  downloadDir = '',
  dryRun = false,
  repository = resolveRepository(),
  env = process.env,
} = {}) {
  const initial = readVersionState();
  if (!dryRun && !workingTreeIsClean(env)) {
    throw new Error(
      'Working tree must be clean before "./build release all". Commit or stash local changes first.',
    );
  }

  // 1. Optionally update the single version source and commit synced files.
  const wantsVersionChange =
    Boolean(version) ||
    revision !== undefined ||
    iosBuildNumber !== undefined ||
    bumpRevision ||
    bumpIos;
  let state = initial;
  if (wantsVersionChange) {
    if (!commit) {
      throw new Error('Version changes require --commit (default) so the release tag points at the synced files.');
    }
    const plan = nextVersionPlan(initial, {
      version,
      revision,
      iosBuildNumber,
      bumpRevision,
      bumpIos,
    });
    state = applyVersionChange(
      plan,
      { version, revision, iosBuildNumber, bumpRevision, bumpIos },
      { dryRun, env },
    );
  }

  // 2. Verify version consistency and resolve the immutable release tag.
  const check = checkVersionConsistency({
    releaseTag: tag || undefined,
    ...(dryRun && wantsVersionChange ? { expectedVersion: state.version } : {}),
  });
  if (!check.ok && !dryRun) {
    throw new Error(`Release version gate failed:\n  - ${check.mismatches.join('\n  - ')}`);
  }
  const effectiveVersion = check.version || state.version;
  const parsed = parseVersion(effectiveVersion);
  const targetTag = tag || parsed.releaseTag;
  const tagInfo = parseReleaseTag(targetTag);
  if (tagInfo.releaseCore !== effectiveVersion.split('+')[0]) {
    throw new Error(
      `Release tag ${targetTag} (${tagInfo.releaseCore}) does not match version ${effectiveVersion}.`,
    );
  }
  const beta = tagInfo.isPrerelease;

  // 3. Tag HEAD (never move an existing tag) and push branch + tag.
  const head = gitSha();
  const { remoteTagExists } = createOrVerifyTag({ tag: targetTag, head, dryRun, env });
  const pushStartedAfter = new Date(Date.now() - 5000).toISOString();
  pushReleaseRefs({ tag: targetTag, ref, push, dryRun, env });

  // 4. Run release.yml, waiting for completion when requested.
  const run = runReleaseWorkflow({
    tag: targetTag,
    beta,
    draft,
    head,
    remoteTagExists,
    push,
    pushStartedAfter,
    ref,
    repository,
    wait,
    dryRun,
    env,
  });

  // 5. Download verified release assets into per-platform folders.
  let artifacts = null;
  if (dryRun && downloadDir) {
    process.stdout.write(
      `[dry-run] gh release download ${targetTag} --repo ${repository} --dir ${resolve(downloadDir)}\n`,
    );
  } else if (!dryRun && downloadDir) {
    artifacts = downloadReleaseAssets(targetTag, repository, downloadDir, env);
  }

  // 6. Publish final release: Beta is published by release.yml; Stable
  //    drafts are promoted here after assets are verified.
  let publication = { published: false, draft: true };
  if (dryRun) {
    if (beta && !draft) {
      process.stdout.write(
        `[dry-run] release.yml seals and publishes Beta ${targetTag} to GitHub and OSS\n`,
      );
    } else if (!beta && !draft) {
      publishStableDraft({ tag: targetTag, repository, dryRun: true, env });
    }
    publication = { published: !draft, draft };
  } else if (wait && !draft) {
    if (beta) {
      const release = readRelease(targetTag, repository, env);
      if (!release || release.isDraft) {
        throw new Error(`Beta release ${targetTag} was not published by release.yml.`);
      }
      process.stdout.write(`[release] Published Beta release: ${release.url}\n`);
      publication = { published: true, url: release.url };
    } else {
      publication = publishStableDraft({ tag: targetTag, repository, dryRun, env });
    }
  }

  return {
    tag: targetTag,
    version: effectiveVersion,
    revision: state.revision,
    iosBuildNumber: state.iosBuildNumber,
    channel: tagInfo.channel,
    runId: run?.databaseId ?? null,
    url: run?.url ?? '',
    artifacts,
    ...publication,
  };
}
