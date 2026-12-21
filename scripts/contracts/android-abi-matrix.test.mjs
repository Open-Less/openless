import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  ANDROID_ABI_MATRIX,
  entryForAbi,
  entryForGradleAbi,
  parseAndroidAbis,
} from '../../openless-all/android/scripts/android-abi-matrix.mjs';

const scriptDir = fileURLToPath(new URL('.', import.meta.url));
const matrixScript = join(scriptDir, '../../openless-all/android/scripts/android-abi-matrix.mjs');

assert.equal(ANDROID_ABI_MATRIX.length, 4);
assert.equal(
  parseAndroidAbis('')
    .map((entry) => entry.abi)
    .join(','),
  'aarch64',
);
assert.equal(parseAndroidAbis('all').length, 4);
assert.equal(
  parseAndroidAbis('aarch64,armv7')
    .map((entry) => entry.abi)
    .join(','),
  'aarch64,armv7',
);
assert.equal(
  parseAndroidAbis('aarch64 aarch64,armv7')
    .map((entry) => entry.abi)
    .join(','),
  'aarch64,armv7',
);
assert.throws(() => parseAndroidAbis('riscv'), /Unknown Android ABI/);
assert.equal(entryForAbi('x86_64').gradleAbi, 'x86_64');
assert.equal(entryForGradleAbi('arm64-v8a').abi, 'aarch64');

const cli = spawnSync(process.execPath, [matrixScript, 'rust-targets', 'aarch64,x86_64'], {
  encoding: 'utf8',
});
assert.equal(cli.status, 0, cli.stderr);
assert.equal(cli.stdout, 'aarch64-linux-android,x86_64-linux-android');

console.log('android-abi-matrix checks passed');
