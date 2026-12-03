import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

if (process.platform === 'win32') {
  const runtime = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      fileURLToPath(
        new URL('../../windows/scripts/windows-ime-install-smoke.test.ps1', import.meta.url),
      ),
    ],
    { encoding: 'utf8' },
  );
  assert.equal(runtime.status, 0, runtime.stdout + runtime.stderr);
  console.log(runtime.stdout.trim());
}
const schema = JSON.parse(
  readFileSync(
    new URL('../node_modules/@tauri-apps/cli/config.schema.json', import.meta.url),
    'utf8',
  ),
);
assert.ok(schema.definitions.WixConfig.properties.version.type.includes('string'));
console.log('windows-msi-release-contract.test.mjs passed');
