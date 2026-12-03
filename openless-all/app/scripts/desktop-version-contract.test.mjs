import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

const app = new URL('../', import.meta.url);
const read = async (path) => (await readFile(new URL(path, app), 'utf8')).replace(/\r\n/g, '\n');
const pkg = JSON.parse(await read('package.json'));
// A release smoke test can pass an exact expected version; ordinary CI ensures
// all consumers agree with the package manifest across release channels.
const version = process.argv[2] ?? pkg.version;
assert.match(
  version,
  /^\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/,
  'desktop version must be a SemVer string',
);
const lock = JSON.parse(await read('package-lock.json'));
for (const actual of [pkg.version, lock.version, lock.packages[''].version]) {
  assert.equal(
    actual,
    version,
    'desktop version must preserve the requested case and build suffix',
  );
}
for (const platform of ['macos', 'windows']) {
  const host = `../${platform}/src-tauri`;
  const name = `openless-${platform}`;
  const tauri = JSON.parse(await read(`${host}/tauri.conf.json`));
  const cargo = await read(`${host}/Cargo.toml`);
  const cargoLock = await read(`${host}/Cargo.lock`);
  assert.equal(tauri.version, version, `${platform} Tauri version`);
  const manifest = cargo.split(/^\[/m)[1];
  assert.equal(manifest.match(/^name = "([^"]+)"$/m)?.[1], name);
  assert.equal(manifest.match(/^version = "([^"]+)"$/m)?.[1], version);
  const locked = cargoLock
    .split('[[package]]\n')
    .find((entry) => entry.startsWith(`name = "${name}"\n`));
  assert.equal(locked?.match(/^version = "([^"]+)"$/m)?.[1], version, `${platform} lock version`);
}
const trialOverlay = JSON.parse(await read('../macos/src-tauri/tauri.trial.conf.json'));
assert.equal(
  trialOverlay.version,
  undefined,
  'macOS trial Tauri overlay must inherit version from tauri.conf.json',
);
console.log('desktop-version-contract.test.mjs passed: ' + version);
