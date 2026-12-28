// Bind renderer and target in minisign's authenticated file field, while keeping
// the canonical artifact names used by the release index and older clients.
import { spawnSync } from 'node:child_process';
import { copyFileSync, linkSync, mkdtempSync, readFileSync, renameSync, rmSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { REPO_ROOT, resolveTauriCliInvocation } from '../../../scripts/cicd/lib/context.mjs';

const [platform, arch, path] = process.argv.slice(2);
if (!['darwin-aarch64', 'darwin-x86_64', 'windows-x86_64'].includes(`${platform}-${arch}`) || !path) {
  throw new Error('Pass the platform, target architecture and updater package');
}
const version = readFileSync(join(REPO_ROOT, 'VERSION'), 'utf8').trim();
const file = resolve(path);
const suffix = platform === 'darwin' ? '.app.tar.gz' : '.exe';
if (!file.endsWith(suffix)) throw new Error('Unexpected installer type');
const name = `OpenLess-gpui-${platform}-${arch}${suffix}`;
const dir = mkdtempSync(join(dirname(file), '.openless-sign-'));
const signed = join(dir, name);
try {
  try { linkSync(file, signed); } catch { copyFileSync(file, signed); }
  const { command, prefixArgs } = resolveTauriCliInvocation();
  const args = [
    ...prefixArgs,
    'signer', 'sign', '--app-version', version, signed,
  ];
  const result = spawnSync(command, args, { stdio: 'pipe', timeout: 120_000 });
  if (result.status !== 0) throw new Error('Could not sign the desktop update. Check the signing key configuration.');
  const signature = readFileSync(signed + '.sig', 'utf8').trim();
  const comment = Buffer.from(signature, 'base64').toString('utf8').split(/\r?\n/)[2];
  const fields = comment?.split('\t') ?? [];
  if (!fields.includes('file:' + name) || !fields.includes('version:' + version)) {
    throw new Error('The signer did not bind the expected target and version');
  }
  renameSync(signed + '.sig', file + '.sig');
} finally {
  rmSync(dir, { recursive: true, force: true });
}
