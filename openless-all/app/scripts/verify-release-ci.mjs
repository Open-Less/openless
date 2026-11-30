import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

// These platform gates distinguish a full source run from a single-platform dispatch.
// Every other job defined by that immutable source must have succeeded unless it is
// an explicit mutually-exclusive dispatch, optional acceptance, or opt-in Linux job.
export const REQUIRED_RELEASE_GATES = ['macOS checks', 'Windows checks', 'Android cargo check'];

export const ALLOWED_SKIPPED_JOBS = new Set([
  'core-browser-validation',
  'desktop-shared',
  'dictation-material-hosts',
  'linux-clipboard-validation',
  'linux-validation',
  'Optional secretless intent preflight',
  'Optional official-provider live acceptance',
]);

export function verifyReleaseCi(report) {
  if (!Array.isArray(report.jobs) || report.total_count !== report.jobs.length)
    throw new Error('CI job report is incomplete');
  for (const name of REQUIRED_RELEASE_GATES) {
    if (
      !report.jobs.some(
        (job) => job.name === name && job.status === 'completed' && job.conclusion === 'success',
      )
    )
      throw new Error(`Required release gate did not pass: ${name}`);
  }
  for (const job of report.jobs) {
    if (job.status === 'completed' && job.conclusion === 'success') continue;
    if (
      job.status === 'completed' &&
      job.conclusion === 'skipped' &&
      (job.name.endsWith(' / publish-linux-egui') || ALLOWED_SKIPPED_JOBS.has(job.name))
    )
      continue;
    throw new Error(`CI job did not pass: ${job.name}`);
  }
  return true;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  verifyReleaseCi(JSON.parse(readFileSync(process.argv[2], 'utf8')));
  console.log('Exact-source release CI gates passed');
}
