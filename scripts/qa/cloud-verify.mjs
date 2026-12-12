#!/usr/bin/env node
/**
 * Agent-reusable Cloud E2E Verification CLI.
 *
 * Dispatches `.github/workflows/qa-e2e.yml` on GitHub Actions cloud runners (zero local compilation),
 * polls until completion, downloads standardized `qa-evidence-*` artifacts to a dedicated directory,
 * prints a structured pass/fail + metric table, and exits non-zero if any platform/journey failed.
 */
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const desktopJobs = {
  linux: /^Linux Real-App E2E$/,
  windows: /^Windows Real-App E2E$/,
  macos: /^macOS Real-App E2E$/,
};
const platformJobs = {
  ...desktopJobs,
  android: /^Android /,
  harmony: /^HarmonyOS /,
};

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

function gh(args) {
  try {
    return execFileSync('gh', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
  } catch (err) {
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
    console.log(`[cloud-verify] dispatching qa-e2e.yml on ref=${ref} platform=${opts.platform} suite=${opts.suite}`);
    const dispatch = gh([
      'workflow', 'run', 'qa-e2e.yml',
      '--ref', ref,
      '-f', `platform=${opts.platform}`,
      '-f', `suite=${opts.suite}`,
      '-f', `macos_runner=${opts.macosRunner}`,
    ]);
    runId = dispatch.match(/\/actions\/runs\/(\d+)/)?.[1];
    if (!runId) throw new Error('GitHub CLI did not return a run URL; select the dispatched run with --run-id');
  }

  console.log(`[cloud-verify] watching run ${runId} ...`);
  while (true) {
    const view = JSON.parse(gh(['run', 'view', runId, '--json', 'status,conclusion,url,jobs,headSha']));
    if (!opts.runId && !opts.ref && view.headSha !== headSha) {
      throw new Error(`Dispatched run ${view.url} targets ${view.headSha}, not local HEAD ${headSha}`);
    }
    const jobSummary = (view.jobs || []).map((j) => `${j.name}:${j.conclusion || j.status}`).join(' | ');
    console.log(`[cloud-verify] status=${view.status} conclusion=${view.conclusion || '-'} :: ${jobSummary}`);
    if (view.status === 'completed') {
      const platforms = opts.runId
        ? Object.keys(platformJobs).filter((platform) => view.jobs.some(
            (job) => platformJobs[platform].test(job.name) && job.conclusion !== 'skipped',
          ))
        : opts.platform === 'all' ? Object.keys(desktopJobs) : [opts.platform];
      const outDir = opts.download || mkdtempSync(join(tmpdir(), `openless-qa-cloud-${runId}-`));
      try {
        if (opts.download) {
          mkdirSync(outDir, { recursive: true });
          if (readdirSync(outDir).length) throw new Error(`QA evidence directory must be empty: ${outDir}`);
        }
        gh(['run', 'download', runId, '--pattern', 'qa-evidence-*', '--dir', outDir]);
        console.log(`\n=== Downloaded Cloud QA Evidence (${outDir}) ===`);
        let allSummariesOk = view.conclusion === 'success' && platforms.length > 0;
        for (const platform of platforms) {
          const entry = `qa-evidence-${platform}`;
          const sumPath = join(outDir, entry, 'summary.json');
          if (!existsSync(sumPath)) {
            console.error(`  ${entry}: missing summary.json`);
            allSummariesOk = false;
            continue;
          }
          const summary = JSON.parse(readFileSync(sumPath, 'utf8'));
          const journeys = summary.journeys ?? [];
          const passed = journeys.filter((j) => j.passed === true).length;
          const desktopSuite = !opts.runId && Object.hasOwn(desktopJobs, platform);
          const ok = summary.platform === platform && summary.passed === true &&
            journeys.length > 0 && passed === journeys.length && (!desktopSuite || summary.suite === opts.suite);
          if (!ok) allSummariesOk = false;
          const rss = summary.metrics?.peakRssKiB ? `${(summary.metrics.peakRssKiB / 1024).toFixed(1)}MiB` : 'n/a';
          console.log(`  ${entry}: ${ok ? 'PASS' : 'FAIL'} (${summary.suite}, ${passed}/${journeys.length} journeys, peakRSS=${rss}, consoleErr=${summary.errors?.consoleErrors?.length ?? 0}, pageErr=${summary.errors?.pageErrors?.length ?? 0}, panics=${summary.errors?.rustPanics?.length ?? 0})`);
          for (const j of journeys) {
            if (!j.passed) console.log(`    FAIL ${j.name}: ${(j.error || '').split('\n')[0]}`);
          }
        }
        if (!allSummariesOk) throw new Error(`run ${runId} failed verification: ${view.url}`);
        console.log(`[cloud-verify] run ${runId} PASSED: ${view.url}`);
        return;
      } finally {
        if (!opts.download && !opts.keepDir) rmSync(outDir, { recursive: true, force: true });
      }
    }
    await sleep(15_000);
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
