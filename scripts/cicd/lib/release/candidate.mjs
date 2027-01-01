import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { resolveRepository, runCommand, writeGithubOutput } from '../context.mjs';
import { acceptRelease, liveArtifact, releaseInventory } from './acceptance.mjs';

function readApi(path) {
  const result = runCommand('gh', ['api', path], { capture: true, timeoutMs: 15000 });
  return JSON.parse(result.stdout);
}

function runArtifacts(repository, runId, api) {
  const page = api(`repos/${repository}/actions/runs/${runId}/artifacts?per_page=100`);
  if (page.total_count > page.artifacts.length) throw new Error('Incomplete release artifact inventory');
  return page.artifacts;
}

// Only the final signed Build job can issue a receipt, after all required jobs.
export function recordAcceptance(env = process.env, api = readApi) {
  const runId = Number(env.GITHUB_RUN_ID);
  const { artifactIds, receipt, body } = acceptRelease({
    runId, runSha: env.GITHUB_SHA, attempt: Number(env.GITHUB_RUN_ATTEMPT),
    sourceRef: env.SOURCE_REF, platform: env.PLATFORM,
    needs: JSON.parse(env.BUILD_RESULTS), artifacts: runArtifacts(env.GITHUB_REPOSITORY, runId, api),
  });
  writeFileSync(join(env.RUNNER_TEMP, 'release-acceptance.json'), body);
  writeGithubOutput({ artifact_ids: artifactIds.join(','), accepted_sha: env.SOURCE_REF, receipt }, env);
}

export function findReleaseCandidate({ sha, tag, requestedRun = '', repository = resolveRepository(), api = readApi }) {
  if (!/^[0-9a-f]{40}$/.test(sha)) throw new Error('Expected a full release commit SHA');
  if (requestedRun && !/^[1-9]\d*$/.test(requestedRun)) throw new Error('Invalid candidate run ID');
  const actions = `repos/${repository}/actions`;
  const runs = requestedRun ? [api(`${actions}/runs/${requestedRun}`)]
    : api(`${actions}/runs?head_sha=${sha}&status=success&per_page=100`).workflow_runs;
  for (const run of runs) {
    const protectedBuild = ['main', 'beta'].includes(run.head_branch) &&
      run.path === '.github/workflows/build.yml' && run.event === 'workflow_dispatch';
    const releaseTag = tag && run.head_branch === tag &&
      run.path === '.github/workflows/release.yml' && run.event === 'push';
    if ((!protectedBuild && !releaseTag) || (requestedRun && String(run.id) !== requestedRun) ||
        run.status !== 'completed' || run.conclusion !== 'success' || run.head_sha !== sha ||
        run.repository.full_name !== repository || run.head_repository?.id !== run.repository.id) continue;

    const artifacts = runArtifacts(repository, run.id, api);
    const inventory = releaseInventory({ sha, tag, runId: run.id, attempt: run.run_attempt, artifacts });
    if (!inventory) continue;
    const marker = liveArtifact(artifacts, inventory.receipt);
    if (!marker || inventory.artifactIds.includes(marker.id)) continue;
    const accepted = artifacts.filter(asset => asset === marker || inventory.artifactIds.includes(asset.id));
    if (accepted.length !== inventory.artifactIds.length + 1 || !accepted.every(({ workflow_run: source }) =>
      source?.id === run.id && source.head_sha === sha && source.head_branch === run.head_branch &&
      source.repository_id === run.repository.id && source.head_repository_id === run.repository.id)) continue;
    return { runId: run.id, artifactIds: inventory.artifactIds };
  }
  return null;
}
