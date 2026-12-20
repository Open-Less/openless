import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { computeImpact } from './lib/impact.mjs';
import { REPO_ROOT } from './lib/context.mjs';

function assertAreas(plan, expected, message) {
  for (const area of expected) assert.equal(plan[area], true, `${message}: ${area}`);
  for (const area of ['android', 'android_emulator', 'harmony', 'frontend', 'ios']) {
    assert.equal(Object.hasOwn(plan, area), false, `${message}: stale area ${area}`);
  }
}

assertAreas(computeImpact({ platformFilter: 'all' }), ['macos', 'windows', 'linux', 'capsule'], 'full impact');
assertAreas(
  computeImpact({ changedFiles: ['openless-all/app/crates/openless-core/src/api.rs'] }),
  ['macos', 'windows', 'linux'],
  'core impact',
);
assertAreas(
  computeImpact({
    changedFiles: ['openless-all/app/crates/openless-platform-profile/src/linux.rs'],
  }),
  ['macos', 'windows', 'linux'],
  'platform profile impact',
);

const stalePattern = /android|harmony|ohos|appgallery|setup-node-deps|frontend-dist/i;
const workflowDir = join(REPO_ROOT, '.github', 'workflows');
for (const name of readdirSync(workflowDir).filter((entry) => entry.endsWith('.yml'))) {
  const source = readFileSync(join(workflowDir, name), 'utf8');
  assert.equal(stalePattern.test(source), false, `${name} still contains a retired platform path`);
}

for (const relativePath of [
  'scripts/cicd/cli.mjs',
  'scripts/cicd/lib/impact.mjs',
  'scripts/cicd/lib/version.mjs',
  'scripts/cicd/lib/release/manifest.mjs',
  'scripts/cicd/lib/installer-deps.mjs',
]) {
  const source = readFileSync(join(REPO_ROOT, relativePath), 'utf8');
  assert.equal(stalePattern.test(source), false, `${relativePath} still contains a retired platform path`);
}

console.log('remaining-platform-contract.test.mjs passed');
