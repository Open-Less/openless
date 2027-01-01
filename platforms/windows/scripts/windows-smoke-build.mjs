import { randomUUID } from 'node:crypto';
import { join } from 'node:path';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';
import { buildLocal } from '../../../scripts/cicd/lib/platforms/local.mjs';

// Match verify-desktop's identity contract without touching package or installer outputs.
const id = randomUUID();
const env = { ...process.env };
for (const key of Object.keys(env)) {
  if (key.startsWith('OPENLESS_') || key === 'CARGO_BUILD_TARGET') delete env[key];
}
buildLocal({
  platform: 'windows',
  env: {
    ...env,
    CARGO_BUILD_JOBS: '1',
    CARGO_TARGET_DIR: join(REPO_ROOT, 'target/verify-openless/windows-smoke'),
    OPENLESS_APP_DIR_NAME: 'OpenLess Verify ' + id,
    OPENLESS_BUNDLE_ID: 'com.openless.verify.' + id,
  },
});
