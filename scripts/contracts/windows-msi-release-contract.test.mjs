import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DESKTOP_ROOT, PACKAGING_ROOT, WINDOWS_ROOT } from '../cicd/lib/context.mjs';
import { prepareWixOverlay } from '../cicd/lib/platforms/windows.mjs';

if (process.platform === 'win32') {
  const runtime = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      join(WINDOWS_ROOT, 'scripts', 'windows-ime-install-smoke.test.ps1'),
    ],
    { encoding: 'utf8' },
  );
  assert.equal(runtime.status, 0, runtime.stdout + runtime.stderr);
  console.log(runtime.stdout.trim());
}

// Verify installer tooling locks @tauri-apps/cli 2.x cleanly in desktop/packaging.
const pkg = JSON.parse(readFileSync(join(PACKAGING_ROOT, 'package.json'), 'utf8'));
const lock = JSON.parse(readFileSync(join(PACKAGING_ROOT, 'package-lock.json'), 'utf8'));
assert.match(String(pkg.dependencies?.['@tauri-apps/cli'] ?? ''), /^2\./);
assert.equal(
  lock.packages?.['node_modules/@tauri-apps/cli']?.version,
  pkg.dependencies['@tauri-apps/cli'],
  'desktop/packaging/package-lock.json must lock the exact @tauri-apps/cli version',
);

// Verify WiX schema contract when installer node_modules is materialized.
const schemaPath = join(PACKAGING_ROOT, 'node_modules/@tauri-apps/cli/config.schema.json');
if (existsSync(schemaPath)) {
  const schema = JSON.parse(readFileSync(schemaPath, 'utf8'));
  assert.ok(schema.definitions.WixConfig.properties.version.type.includes('string'));
}

// Verify prepareWixOverlay renders a string 4-part WiX version against desktop/tauri.conf.json.
assert.ok(existsSync(join(WINDOWS_ROOT, 'wix', 'openless-ime.wxs')));
const sandbox = mkdtempSync(join(tmpdir(), 'openless-wix-contract-'));
try {
  copyFileSync(join(DESKTOP_ROOT, 'tauri.conf.json'), join(sandbox, 'tauri.conf.json'));
  const { overlayPath, parsed } = prepareWixOverlay({ bundleRoot: sandbox });
  const overlay = JSON.parse(readFileSync(overlayPath, 'utf8'));
  assert.equal(typeof overlay.bundle.windows.wix.version, 'string');
  assert.equal(overlay.bundle.windows.wix.version, parsed.wixVersion);
  assert.match(overlay.bundle.windows.wix.version, /^\d+\.\d+\.\d+\.0$/);
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('windows-msi-release-contract.test.mjs passed');
