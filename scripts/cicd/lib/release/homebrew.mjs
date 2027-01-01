import { readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT, ensureScratchDir, resolveRepository, runCommand, writeStepSummary } from '../context.mjs';
import { parseReleaseTag } from '../version.mjs';
import { sha256File } from './manifest.mjs';

const channels = {
  stable: { caskFile: 'Casks/openless.rb', prBranch: 'automation/homebrew-cask' },
  beta: { caskFile: 'Casks/openless@beta.rb', prBranch: 'automation/homebrew-cask-beta' },
};

function channelFor(tag) {
  if (!/^v\d+\.\d+\.\d+(?:-Beta\.\d+)?-tauri$/.test(tag)) return null;
  return parseReleaseTag(tag).channel;
}

export function latestBetaTag(tags) {
  const beta = tags.filter(tag => channelFor(tag) === 'beta');
  // GitHub orders by creation time. An older Beta can be republished later.
  return beta.sort((a, b) => b.localeCompare(a, 'en', { numeric: true }))[0];
}

export function resolveCaskVersionFromDmgs(tag, filenames) {
  if (!channelFor(tag)) throw new Error(`Unsupported Homebrew release tag "${tag}".`);
  const base = parseReleaseTag(tag).releaseCore;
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
    throw new Error(`DMG version "${fullVersion}" does not match tag "${tag}"`);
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

function latestTag(channel, repository, env, run) {
  const args = channel === 'beta'
    ? ['api', '--paginate', `repos/${repository}/releases?per_page=100`, '--jq',
      '.[] | select(.draft == false and .prerelease == true) | .tag_name']
    : ['api', `repos/${repository}/releases/latest`, '--jq', '.tag_name'];
  const output = run('gh', args, { capture: true, env }).stdout.trim();
  return channel === 'beta' ? latestBetaTag(output.split(/\r?\n/)) : output;
}

function updateCaskBranch(api, baseCommit, nextCask, message, { caskFile, prBranch }) {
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

function proposeCaskUpdate({ repository, env, dmgDir, tag, channel, version, armSha256, intelSha256, run }) {
  const { caskFile, prBranch } = channels[channel];
  const requestPath = join(dmgDir, 'github-request.json');
  function api(path, method = 'GET', body) {
    const args = ['api', `repos/${repository}${path}`, '--method', method];
    if (body) {
      writeFileSync(requestPath, JSON.stringify(body));
      args.push('--input', requestPath);
    }
    return JSON.parse(run('gh', args, { capture: true, env }).stdout);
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
  if (latestTag(channel, repository, env, run) !== tag) {
    return { skipped: true, reason: `not-latest-${channel}` };
  }

  if (next === current) {
    if (pr) api(`/pulls/${pr.number}`, 'PATCH', { state: 'closed' });
    process.stdout.write(`[homebrew] ${caskFile} already at ${version}\n`);
    return { updated: false, version };
  }

  const title = `chore(homebrew): 更新配方至 ${version}`;
  updateCaskBranch(api, commit, next, title, channels[channel]);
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
  channel = tag === 'latest' ? 'stable' : channelFor(tag),
  repository = resolveRepository(),
  repoRoot = REPO_ROOT,
  commitAndPush = false,
  createPullRequest = commitAndPush,
  dryRun = false,
  env = process.env,
  run = runCommand,
}) {
  if (tag !== 'latest' && !channelFor(tag)) {
    process.stdout.write(`[homebrew] skipping unsupported tag ${tag}\n`);
    return { skipped: true, reason: 'unsupported-tag' };
  }
  if (!Object.hasOwn(channels, channel) || (tag !== 'latest' && channelFor(tag) !== channel)) {
    throw new Error(`Invalid Homebrew channel ${channel} for ${tag}`);
  }
  if (dryRun) {
    process.stdout.write(`[dry-run] syncHomebrewCask(${tag}, ${channel})\n`);
    return { dryRun: true };
  }

  const latest = latestTag(channel, repository, env, run);
  if (tag === 'latest') tag = latest;
  if (!tag || latest !== tag || channelFor(tag) !== channel) {
    process.stdout.write(`[homebrew] skipping ${tag}: latest ${channel} release is ${latest}.\n`);
    return { skipped: true, reason: `not-latest-${channel}` };
  }

  const release = JSON.parse(run('gh', ['api', `repos/${repository}/releases/tags/${tag}`],
    { capture: true, env }).stdout);
  if (release.tag_name !== tag || release.draft !== false || release.prerelease !== (channel === 'beta')) {
    throw new Error(`Expected a published ${channel} release for ${tag}`);
  }
  const assets = release.assets.filter(asset => asset.state === 'uploaded');
  const version = resolveCaskVersionFromDmgs(tag, assets.map(asset => asset.name));
  const dmgDir = ensureScratchDir('openless-cask-dmg-');
  try {
    const names = ['aarch64', 'x64'].map(arch => `OpenLess_${version}_${arch}.dmg`);
    run('gh', ['release', 'download', tag, '--repo', repository, '--dir', dmgDir,
      ...names.flatMap(name => ['--pattern', name])],
    { env, title: `Download ${channel} macOS DMGs from ${tag}` });
    const files = readdirSync(dmgDir);
    if (resolveCaskVersionFromDmgs(tag, files) !== version) throw new Error('Downloaded DMG version changed');
    const [armSha256, intelSha256] = names.map(name => {
      const digest = sha256File(join(dmgDir, name));
      const asset = assets.find(item => item.name === name);
      if (asset.digest && asset.digest !== `sha256:${digest}`) throw new Error(`Digest mismatch for ${name}`);
      return digest;
    });
    const update = { version, armSha256, intelSha256 };
    if (createPullRequest) {
      return proposeCaskUpdate({ repository, env, dmgDir, tag, channel, ...update, run });
    }
    const caskPath = join(repoRoot, channels[channel].caskFile);
    const current = readFileSync(caskPath, 'utf8');
    const next = renderUpdatedCask(current, update);
    if (next === current) {
      process.stdout.write(`[homebrew] ${channels[channel].caskFile} already at ${version}\n`);
      return { updated: false, version };
    }
    writeFileSync(caskPath, next, 'utf8');
    process.stdout.write(`[homebrew] updated ${channels[channel].caskFile} -> ${version}\n`);
    return { updated: true, pushed: false, ...update };
  } finally {
    rmSync(dmgDir, { recursive: true, force: true });
  }
}
