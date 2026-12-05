import { resolveRepository, runCommand } from '../context.mjs';
import { parseReleaseTag } from '../version.mjs';
import { ANDROID_ABI_TO_ARCH } from './manifest.mjs';

const MARKER = 'release-candidate-v1';
export const CANDIDATE_PACKAGES = [
  'openless-macos-aarch64', 'openless-macos-x86_64', 'openless-windows-x64',
  ...Object.keys(ANDROID_ABI_TO_ARCH).map(abi => `openless-android-${abi}`),
  'openless-harmony-arm64', 'openless-linux-x86_64',
];

export function candidatePackages(tag) {
  return tag && parseReleaseTag(tag).channel === 'beta'
    ? [...CANDIDATE_PACKAGES, 'openless-ios-arm64'] : CANDIDATE_PACKAGES;
}

function readApi(path) {
  const result = runCommand('gh', ['api', path], { capture: true, timeoutMs: 15000 });
  return JSON.parse(result.stdout);
}

export function findReleaseCandidate({ sha, tag, requestedRun = '', repository = resolveRepository(), api = readApi }) {
  if (!/^[0-9a-f]{40}$/.test(sha)) throw new Error('Expected a full release commit SHA');
  const actions = `repos/${repository}/actions`;
  const packages = candidatePackages(tag);
  const { artifacts: markers } = api(`${actions}/artifacts?name=${MARKER}&per_page=100`);
  for (const marker of markers) {
    const source = marker.workflow_run;
    const protectedBuild = ['main', 'beta'].includes(source?.head_branch);
    const releaseTag = tag && source?.head_branch === tag;
    if (marker.name !== MARKER || marker.expired || !source || source.head_sha !== sha ||
        (!protectedBuild && !releaseTag) || source.repository_id !== source.head_repository_id ||
        (requestedRun && String(source.id) !== requestedRun)) continue;

    const run = api(`${actions}/runs/${source.id}`);
    const trustedWorkflow = protectedBuild
      ? run.path === '.github/workflows/build.yml' && run.event === 'workflow_dispatch'
      : run.path === '.github/workflows/release.yml' && run.event === 'push';
    if (!trustedWorkflow ||
        run.status !== 'completed' || run.conclusion !== 'success' || run.head_sha !== sha ||
        run.head_branch !== source.head_branch || run.repository.full_name !== repository ||
        run.head_repository?.id !== run.repository.id) continue;

    const { artifacts } = api(`${actions}/runs/${source.id}/artifacts?per_page=100`);
    const ids = [];
    for (const name of packages) {
      const matches = artifacts.filter(asset => asset.name === name);
      if (matches.length !== 1 || matches[0].expired || !(matches[0].size_in_bytes > 0) ||
          !/^sha256:[\da-f]{64}$/.test(matches[0].digest)) break;
      ids.push(matches[0].id);
    }
    if (ids.length === packages.length) return { runId: source.id, artifactIds: ids };
  }
  return null;
}
