import { createHash } from 'node:crypto';
import { parseReleaseTag } from '../version.mjs';

const targets = {
  'macos-aarch64': { name: 'openless-macos-aarch64', output: 'aarch64_id', jobs: ['macos', 'verify-macos-dmg'] },
  'macos-x86_64': { name: 'openless-macos-x86_64', output: 'x86_64_id', jobs: ['macos'] },
  windows: { name: 'openless-windows-x64', jobs: ['windows', 'verify-windows-install'] },
  linux: { name: 'openless-linux-x86_64', jobs: ['linux', 'verify-linux-install'] },
  ios: { name: 'openless-ios-arm64', jobs: ['ios'] },
};

function releaseTargets(tag, platform) {
  if (platform === 'all') {
    const desktop = [...releaseTargets(tag, 'macos'), targets.windows, targets.linux];
    return tag && parseReleaseTag(tag).channel === 'beta' ? [...desktop, targets.ios] : desktop;
  }
  if (platform === 'macos') return [targets['macos-aarch64'], targets['macos-x86_64']];
  if (!Object.hasOwn(targets, platform) || platform === 'ios') throw new Error('Invalid release platform: ' + platform);
  return [targets[platform]];
}

export function candidatePackages(tag, platform = 'all') {
  return releaseTargets(tag, platform).map(target => target.name);
}

export function liveArtifact(artifacts, name) {
  const matches = artifacts.filter(asset => asset.name === name);
  if (matches.length !== 1) return null;
  const [asset] = matches;
  return asset.expired === false && Number.isSafeInteger(asset.id) && asset.id > 0 &&
    asset.size_in_bytes > 0 && /^sha256:[\da-f]{64}$/.test(asset.digest) ? asset : null;
}

// Artifact IDs are immutable. Bind the receipt to this exact run attempt and
// inventory so a retry or replacement upload cannot inherit earlier acceptance.
export function releaseInventory({ sha, tag, runId, attempt, artifacts, platform = 'all', runSha = sha }) {
  if (!/^[0-9a-f]{40}$/.test(sha) || !Number.isSafeInteger(runId) || runId < 1 ||
      !Number.isSafeInteger(attempt) || attempt < 1) return null;
  const packages = candidatePackages(tag, platform).map(name => liveArtifact(artifacts, name));
  // Manual repairs can dispatch the workflow from another ref. The run SHA
  // identifies the producer, while the verified plan pins the package sources.
  if (packages.some(asset => asset?.workflow_run?.id !== runId || asset.workflow_run.head_sha !== runSha)) return null;
  const artifactIds = packages.map(asset => asset.id);
  if (new Set(artifactIds).size !== packages.length) return null;
  const inventory = packages.map(({ name, id, digest }) => [name, id, digest]);
  const body = JSON.stringify({ sha, tag, runId, attempt, inventory });
  const receipt = 'release-candidate-v2-' + createHash('sha256').update(body).digest('hex');
  return { artifactIds, receipt, body };
}

export function acceptRelease({ needs, platform, sourceRef, ...run }) {
  const plan = needs.plan?.outputs ?? {};
  const selected = platform === 'release-candidate' ? 'all' : platform;
  if (plan.cache_only !== 'false' || plan.release_signing !== 'true' || plan.smoke !== 'true' ||
      plan.mode !== 'release' || plan.source_sha !== sourceRef || !plan.release_tag) {
    throw new Error('Expected a signed release plan with smoke checks on the requested commit');
  }
  const selectedTargets = releaseTargets(plan.release_tag, selected);
  const jobs = selectedTargets.flatMap(target => target.jobs);
  for (const job of new Set(['plan', ...jobs])) {
    if (needs[job]?.result !== 'success') throw new Error('Required release job did not succeed: ' + job);
  }
  const inventory = releaseInventory({ ...run, sha: sourceRef, tag: plan.release_tag, platform: selected });
  if (!inventory) throw new Error('Missing or invalid release artifacts');
  for (const [index, target] of selectedTargets.entries()) {
    const producer = needs[target.jobs[0]];
    if (producer.outputs?.[target.output ?? 'artifact_id'] !== String(inventory.artifactIds[index])) {
      throw new Error('Uploaded artifact ID changed before acceptance: ' + target.name);
    }
  }
  return inventory;
}
