// Build the actual adapter and application contract together. Cargo owns
// feature resolution and cross-target checks do not require a foreign linker.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const targets = process.argv.includes('--host-only') ? [] : [
  'x86_64-unknown-linux-gnu',
  'aarch64-apple-darwin',
  'aarch64-apple-ios',
  'x86_64-pc-windows-msvc',
  'aarch64-linux-android',
  'aarch64-unknown-linux-ohos',
];

function cargo(...args) {
  const result = spawnSync('cargo', args, { cwd: root, stdio: 'inherit' });
  assert.equal(result.status, 0, result.error?.message ?? 'cargo ' + args.join(' '));
}

cargo('test', '--locked', '-p', 'openless-adapters-storage', '--lib');
cargo('test', '--locked', '-p', 'openless-core', '--test', 'filesystem_virtual_contract',
  '--test', 'filesystem_port_contract');
for (const target of targets) {
  cargo('check', '--locked', '-p', 'openless-adapters-storage', '--all-targets', '--target', target);
}
