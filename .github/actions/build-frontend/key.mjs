import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync } from 'node:fs';

// Run on the dedicated, freshly checked-out web builder. The sparse checkout
// also constrains file discovery by Vite, Tailwind, and npm's prebuild hooks.
const tracked = execFileSync('git', ['ls-files', '--stage', '-t', '-z'], { encoding: 'utf8', maxBuffer: 32 * 1024 ** 2 });
const hash = createHash('sha256');
for (const entry of tracked.split('\0')) {
  if (entry.startsWith('H ')) hash.update(entry).update('\0');
}
const environment = Object.entries(process.env).filter(([name]) => /^(VITE_|TAURI_|NODE_ENV$|NODE_OPTIONS$|TZ$|LANG$|LC_)/.test(name));
environment.sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0);
hash.update(JSON.stringify([process.versions, execFileSync('npm', ['--version'], { encoding: 'utf8' }).trim(),
  process.platform, process.arch, process.env.ImageOS, process.env.ImageVersion, process.env.BUNDLE_FLAVOR, environment]));
appendFileSync(process.env.GITHUB_OUTPUT, `digest=${hash.digest('hex')}\n`);
