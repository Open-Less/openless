import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT, ensureScratchDir, resolveRepository, runCommand, writeStepSummary } from '../context.mjs';
import { sha256File } from './manifest.mjs';

const caskFile = 'Casks/openless.rb';
const prBranch = 'automation/homebrew-cask';

export function resolveCaskVersionFromDmgs(tag, filenames) {
  const match = /^v(\d+\.\d+\.\d+)-tauri$/.exec(tag);
  if (!match) {
    throw new Error(`Homebrew cask requires a stable vX.Y.Z-tauri tag (got "${tag}").`);
  }
  const base = match[1];
  const versions = ['aarch64', 'x64'].map((arch) => {
    const suffix = `_${arch}.dmg`;
    const hits = filenames.filter(
      (n) => n.startsWith('OpenLess_') && n.endsWith(suffix) && !n.startsWith('OpenLess_macos_'),
    );
    if (hits.length !== 1) {
      throw new Error(`Expected exactly one ${arch} DMG, found ${hits.length}`);
    }
    return hits[0].slice('OpenLess_'.length, -suffix.length);
  });

  if (versions[0] !== versions[1]) {
    throw new Error(`macOS DMG version mismatch: aarch64=${versions[0]} vs x64=${versions[1]}`);
  }
  const fullVersion = versions[0];
  const [releasePart, metadata, ...extra] = fullVersion.split('+');
  if (
    releasePart !== base ||
    extra.length > 0 ||
    (metadata !== undefined && !/^[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*$/.test(metadata))
  ) {
    throw new Error(`DMG version "${fullVersion}" does not match stable tag "${tag}"`);
  }
  return fullVersion;
}

export function renderUpdatedCask(caskSource, { version, armSha256, intelSha256 }) {
  let updated = caskSource;
  updated = updated.replace(/version\s+"[^"]*"/, `version "${version}"`);
  updated = updated.replace(/sha256\s+arm:\s+"[^"]*"/, `sha256 arm:   "${armSha256}"`);
  updated = updated.replace(/^(\s*)intel:\s+"[^"]*"/m, `$1intel: "${intelSha256}"`);

  if (!updated.includes('arch arm: "aarch64", intel: "x64"')) {
    throw new Error('Cask arch declaration was unexpectedly modified.');
  }
  if (!updated.includes(`version "${version}"`)) {
    throw new Error('Cask version was not updated.');
  }
  if (!updated.includes(`"${armSha256}"`) || !updated.includes(`"${intelSha256}"`)) {
    throw new Error('Cask SHA-256 values were not updated.');
  }
  return updated;
}

function isLatestRelease(tag, repository, env) {
  const { stdout } = runCommand(
    'gh',
    ['api', `repos/${repository}/releases/latest`, '--jq', '.tag_name'],
    { capture: true, env },
  );
  const latest = stdout.trim();
  if (latest === tag) return true;
  process.stdout.write(`[homebrew] skipping ${tag}: latest stable release is ${latest}.\n`);
  return false;
}

function updateCaskBranch(api, baseCommit, nextCask, message) {
  // Rebuild the proposal from the current default branch, changing only the cask.
  const tree = api('/git/trees', 'POST', {
    base_tree: baseCommit.commit.tree.sha,
    tree: [{ path: caskFile, mode: '100644', type: 'blob', content: nextCask }],
  });
  const ref = `refs/heads/${prBranch}`;
  const refs = api(`/git/matching-refs/heads/${prBranch}`);
  const existing = refs.find((item) => item.ref === ref);
  let parents = [baseCommit.sha];
  if (existing && existing.object.sha !== baseCommit.sha) {
    const tip = api(`/git/commits/${existing.object.sha}`);
    const { status } = api(`/compare/${baseCommit.sha}...${tip.sha}?per_page=1`);
    if (status === 'ahead') {
      if (tip.tree.sha === tree.sha) return;
      parents = [tip.sha];
    } else if (status === 'diverged') {
      // After a squash merge, retain both histories for a fast-forward update.
      parents = [tip.sha, baseCommit.sha];
    }
  }
  const { sha } = api('/git/commits', 'POST', { message, tree: tree.sha, parents });
  if (existing) api(`/git/refs/heads/${prBranch}`, 'PATCH', { sha, force: false });
  else api('/git/refs', 'POST', { ref, sha });
}

// The branch already exists when this runs. A repository may intentionally forbid
// the job token from opening PRs. Preserve that policy and distinguish it from a failed API call.
export function openCaskPullRequest(api, proposal, compare, env) {
  try {
    return api('/pulls', 'POST', proposal).html_url;
  } catch (error) {
    writeStepSummary(`Homebrew branch ready. [Open the pull request manually](${compare}).`, env);
    if (/GitHub Actions is not permitted to create or approve pull requests/i.test(error.message)) {
      process.stdout.write(`::warning title=Homebrew PR needs a maintainer::Open the prepared pull request: ${compare}\n`);
      return null;
    }
    throw new Error(`${error.message}\nHomebrew branch ready. Open the pull request manually: ${compare}`, { cause: error });
  }
}

function proposeCaskUpdate({ repository, env, dmgDir, tag, version, armSha256, intelSha256 }) {
  const requestPath = join(dmgDir, 'github-request.json');
  function api(path, method = 'GET', body) {
    const args = ['api', `repos/${repository}${path}`, '--method', method];
    if (body) {
      writeFileSync(requestPath, JSON.stringify(body));
      args.push('--input', requestPath);
    }
    return JSON.parse(runCommand('gh', args, { capture: true, env }).stdout);
  }

  const base = api('').default_branch;
  if (base === prBranch) throw new Error('The cask PR branch must differ from the default branch.');
  const { commit } = api(`/branches/${encodeURIComponent(base)}`);
  const file = api(`/contents/${caskFile}?ref=${commit.sha}`);
  const current = Buffer.from(file.content, 'base64').toString('utf8');
  const next = renderUpdatedCask(current, { version, armSha256, intelSha256 });
  const head = `${repository.split('/')[0]}:${prBranch}`;
  const query = new URLSearchParams({ state: 'open', head, base });
  const pr = api(`/pulls?${query}`).find((pull) => pull.head.repo?.id === pull.base.repo.id);
  if (!isLatestRelease(tag, repository, env)) return { skipped: true, reason: 'not-latest-stable' };

  if (next === current) {
    if (pr) api(`/pulls/${pr.number}`, 'PATCH', { state: 'closed' });
    process.stdout.write(`[homebrew] ${caskFile} already at ${version}\n`);
    return { updated: false, version };
  }

  const title = `chore(homebrew): 更新配方至 ${version}`;
  updateCaskBranch(api, commit, next, title);
  const body = `同步 [${tag}](https://github.com/${repository}/releases/tag/${tag}) 的 macOS 安装包版本和 SHA-256。`;
  let url = pr?.html_url;
  if (!pr) {
    const compare = `https://github.com/${repository}/compare/${encodeURIComponent(base)}...${prBranch}?expand=1`;
    url = openCaskPullRequest(api, { title, body, head: prBranch, base }, compare, env);
    if (!url) return { updated: true, pullRequest: null, manualUrl: compare, version, armSha256, intelSha256 };
  } else if (pr.title !== title || pr.body !== body) {
    api(`/pulls/${pr.number}`, 'PATCH', { title, body });
  }
  process.stdout.write(`[homebrew] ${version} ready for review: ${url}\n`);
  writeStepSummary(`[Review Homebrew cask ${version}](${url})`, env);
  return { updated: true, pullRequest: url, version, armSha256, intelSha256 };
}

export function syncHomebrewCask({
  tag,
  repository = resolveRepository(),
  repoRoot = REPO_ROOT,
  commitAndPush = false,
  createPullRequest = commitAndPush,
  dryRun = false,
  env = process.env,
}) {
  if (!/^v\d+\.\d+\.\d+-tauri$/.test(tag)) {
    process.stdout.write(`[homebrew] skipping non-stable tag ${tag}\n`);
    return { skipped: true, reason: 'non-stable-tag' };
  }

  if (dryRun) {
    process.stdout.write(`[dry-run] syncHomebrewCask(${tag})\n`);
    return { dryRun: true };
  }

  const relRes = runCommand(
    'gh',
    ['release', 'view', tag, '--repo', repository, '--json', 'isDraft,isPrerelease'],
    { capture: true, env },
  );
  const relMeta = JSON.parse(relRes.stdout);
  if (relMeta.isDraft || relMeta.isPrerelease) {
    process.stdout.write(`[homebrew] skipping ${tag}: ${relMeta.isDraft ? 'draft' : 'prerelease'}.\n`);
    return { skipped: true, reason: 'not-latest-stable' };
  }
  if (!isLatestRelease(tag, repository, env)) {
    return { skipped: true, reason: 'not-latest-stable' };
  }

  const dmgDir = ensureScratchDir('openless-cask-dmg-');
  runCommand(
    'gh',
    [
      'release',
      'download',
      tag,
      '--repo',
      repository,
      '--dir',
      dmgDir,
      '--pattern',
      'OpenLess_[0-9]*_aarch64.dmg',
      '--pattern',
      'OpenLess_[0-9]*_x64.dmg',
    ],
    { env, title: `Download stable macOS DMGs from ${tag}` },
  );

  const filenames = readdirSync(dmgDir);
  const version = resolveCaskVersionFromDmgs(tag, filenames);
  const armSha256 = sha256File(join(dmgDir, `OpenLess_${version}_aarch64.dmg`));
  const intelSha256 = sha256File(join(dmgDir, `OpenLess_${version}_x64.dmg`));

  if (createPullRequest) {
    return proposeCaskUpdate({ repository, env, dmgDir, tag, version, armSha256, intelSha256 });
  }

  const caskPath = join(repoRoot, caskFile);
  const currentCask = readFileSync(caskPath, 'utf8');
  const nextCask = renderUpdatedCask(currentCask, { version, armSha256, intelSha256 });

  if (nextCask === currentCask) {
    process.stdout.write(`[homebrew] Casks/openless.rb already at ${version}\n`);
    return { updated: false, version };
  }

  writeFileSync(caskPath, nextCask, 'utf8');
  process.stdout.write(`[homebrew] updated Casks/openless.rb -> ${version}\n`);
  return { updated: true, pushed: false, version, armSha256, intelSha256 };
}
