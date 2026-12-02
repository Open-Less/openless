import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = fileURLToPath(new URL('../../..', import.meta.url));
const legacyRepo = 'appergb/openless';

const repositoryReferences = [
  '.github/ISSUE_TEMPLATE/config.yml',
  '.github/workflows/build.yml',
  '.github/workflows/ci.yml',
  '.github/workflows/distribute.yml',
  '.github/workflows/release.yml',
  'Casks/openless.rb',
  'README.md',
  'README.zh.md',
  'USAGE.md',
  'scripts/cicd/lib/release/manifest.mjs',
  'openless-all/app/src-tauri/src/android/updater_logic.rs',
  ...['macos', 'windows'].flatMap((platform) =>
    [
      'src/commands/mod.rs',
      'src/commands/settings.rs',
      'src/update_source.rs',
      'tauri.conf.json',
    ].map((path) => `openless-all/${platform}/src-tauri/${path}`),
  ),
  'openless-all/app/src/components/AutoUpdate.tsx',
  'openless-all/app/src/features/settings/shell/SettingsModal.tsx',
  'openless-all/app/src/features/settings/sections/AboutSection.tsx',
];

for (const relativePath of repositoryReferences) {
  const content = await readFile(join(repoRoot, relativePath), 'utf8');
  assert(
    !content.includes(legacyRepo),
    `${relativePath} still references the pre-transfer repository`,
  );
}

// Updater manifests are served by the project CDN, not by the GitHub Release assets. Both
// halves of that arrangement live in different files, so pin them together here: the endpoint
// in tauri.conf.json must come from the same CDN base that `update_source.rs` declares, and it
// must be the Stable path.
for (const platform of ['macos', 'windows']) {
  const host = join(repoRoot, 'openless-all', platform, 'src-tauri');
  const updateSource = await readFile(join(host, 'src/update_source.rs'), 'utf8');
  const cdnBase = /CDN_BASE: &str = "(https:\/\/[^"]+)"/.exec(updateSource)?.[1];
  assert(cdnBase, 'update_source.rs must declare the CDN_BASE constant');
  assert(
    updateSource.includes('/updates/{path}/latest-'),
    'update_source.rs must derive manifest URLs from the CDN update path',
  );
  const config = JSON.parse(await readFile(join(host, 'tauri.conf.json'), 'utf8'));
  const endpoints = config.plugins.updater.endpoints;
  assert.ok(endpoints.length, `${platform} updater endpoints are missing`);
  for (const endpoint of endpoints) {
    assert(
      endpoint.startsWith(`${cdnBase}/updates/stable/latest-`),
      `desktop updater endpoint must point at the CDN Stable manifest: ${endpoint}`,
    );
    assert(
      !endpoint.includes('github.com'),
      `desktop updater endpoint must not read GitHub Release assets: ${endpoint}`,
    );
    assert(
      endpoint.includes('{{target}}') && endpoint.includes('{{arch}}'),
      `desktop updater endpoint must keep the {{target}}/{{arch}} placeholders: ${endpoint}`,
    );
  }
}

console.log('repository-owner-contract.test.mjs passed');
