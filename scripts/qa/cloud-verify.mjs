#!/usr/bin/env node
/**
 * Agent-reusable Cloud E2E Verification CLI.
 *
 * Dispatches `.github/workflows/qa-e2e.yml` on GitHub Actions cloud runners (zero local compilation),
 * polls until completion, downloads standardized `qa-evidence-*` artifacts to a dedicated directory,
 * prints a structured pass/fail + metric table, and exits non-zero if any platform/journey failed.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

function parseArgs(argv) {
  const args = {
    platform: 'all',
    suite: 'full',
    macosRunner: 'macos-15-intel',
    ref: '',
    download: '',
    keepDir: false,
    runId: '',
  };
  for (let i = 0; i < argv.length; i += 1) {
    const k = argv[i];
    const v = argv[i + 1];
    if (k === '--platform' && v) { args.platform = v; i += 1; }
    else if (k === '--suite' && v) { args.suite = v; i += 1; }
    else if (k === '--macos-runner' && v) { args.macosRunner = v; i += 1; }
    else if (k === '--ref' && v) { args.ref = v; i += 1; }
    else if (k === '--download' && v) { args.download = resolve(v); i += 1; }
    else if (k === '--run-id' && v) { args.runId = v; i += 1; }
    else if (k === '--keep') { args.keepDir = true; }
  }
  return args;
}

function gh(args, { allowFail = false } = {}) {
  try {
    return execFileSync('gh', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
  } catch (err) {
    if (allowFail) return '';
    const stderr = err.stderr ? err.stderr.toString('utf8') : err.message;
    throw new Error(`gh ${args.join(' ')} failed: ${stderr}`);
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  const ref = opts.ref || execFileSync('git', ['rev-parse', '--abbrev-ref', 'HEAD'], { encoding: 'utf8' }).trim();
  const headSha = execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
  let runId = opts.runId;

  if (!runId) {
    // Prefer an existing run for HEAD (e.g., auto-triggered by push on a feature branch before merge to default branch).
    const existing = JSON.parse(
      gh(['run', 'list', '--workflow', 'qa-e2e.yml', '--branch', ref, '--limit', '10', '--json', 'databaseId,headSha,status']) || '[]',
    );
    const matching = existing.find((r) => r.headSha === headSha && r.status !== 'completed');
    if (matching) {
      runId = String(matching.databaseId);
      console.log(`[cloud-verify] attached to active qa-e2e.yml run ${runId} for ${headSha.slice(0, 9)}`);
    } else {
      console.log(`[cloud-verify] dispatching qa-e2e.yml on ref=${ref} (${headSha.slice(0, 9)}) platform=${opts.platform} suite=${opts.suite}`);
      const beforeIds = new Set(existing.map((r) => String(r.databaseId)));
      gh([
        'workflow', 'run', 'qa-e2e.yml',
        '--ref', ref,
        '-f', `platform=${opts.platform}`,
        '-f', `suite=${opts.suite}`,
        '-f', `macos_runner=${opts.macosRunner}`,
      ]);

      for (let attempt = 0; attempt < 30; attempt += 1) {
        await sleep(2_000);
        const runs = JSON.parse(
          gh(['run', 'list', '--workflow', 'qa-e2e.yml', '--branch', ref, '--limit', '10', '--json', 'databaseId,headSha,status']) || '[]',
        );
        const created = runs.find((r) => !beforeIds.has(String(r.databaseId)));
        if (created) {
          runId = String(created.databaseId);
          break;
        }
      }
      if (!runId) throw new Error('could not locate dispatched qa-e2e.yml run ID');
    }
  }

  console.log(`[cloud-verify] watching run ${runId} ...`);
  while (true) {
    const view = JSON.parse(gh(['run', 'view', runId, '--json', 'status,conclusion,url,jobs']));
    const jobSummary = (view.jobs || []).map((j) => `${j.name}:${j.conclusion || j.status}`).join(' | ');
    console.log(`[cloud-verify] status=${view.status} conclusion=${view.conclusion || '-'} :: ${jobSummary}`);
    if (view.status === 'completed') {
      const outDir = opts.download || join(tmpdir(), `openless-qa-cloud-${runId}`);
      mkdirSync(outDir, { recursive: true });
      gh(['run', 'download', runId, '--dir', outDir], { allowFail: true });
      console.log(`\n=== Downloaded Cloud QA Evidence (${outDir}) ===`);
      let allSummariesOk = view.conclusion === 'success';
      for (const entry of readdirSync(outDir).sort()) {
        const sumPath = join(outDir, entry, 'summary.json');
        if (!existsSync(sumPath)) continue;
        const summary = JSON.parse(readFileSync(sumPath, 'utf8'));
        if (!summary.passed) allSummariesOk = false;
        const rss = summary.metrics?.peakRssKiB ? `${(summary.metrics.peakRssKiB / 1024).toFixed(1)}MiB` : 'n/a';
        const passed = (summary.journeys || []).filter((j) => j.passed).length;
        const total = (summary.journeys || []).length;
        console.log(`  ${entry}: ${summary.passed ? 'PASS' : 'FAIL'} (${passed}/${total} journeys, peakRSS=${rss}, consoleErr=${summary.errors?.consoleErrors?.length ?? 0}, pageErr=${summary.errors?.pageErrors?.length ?? 0}, panics=${summary.errors?.rustPanics?.length ?? 0})`);
        for (const j of summary.journeys || []) {
          if (!j.passed) {
            console.log(`    FAIL ${j.name}: ${(j.error || '').split('\n')[0]}`);
          }
        }
      }
      if (!opts.download && !opts.keepDir) {
        rmSync(outDir, { recursive: true, force: true });
      }
      if (!allSummariesOk || view.conclusion !== 'success') {
        console.error(`[cloud-verify] run ${runId} failed: ${view.url}`);
        process.exit(1);
      }
      console.log(`[cloud-verify] run ${runId} PASSED: ${view.url}`);
      return;
    }
    await sleep(15_000);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
