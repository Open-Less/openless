import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'darwin') {
  console.log('macOS build cache tests skipped on other platforms');
  process.exit(0);
}

const scripts = dirname(fileURLToPath(import.meta.url));
const sandbox = mkdtempSync(join(tmpdir(), 'openless-macos-build-'));
const root = join(sandbox, 'macos');
const app = join(root, 'src-tauri/target/release/bundle/macos/OpenLess.app');
const dmg = join(root, 'src-tauri/target/release/bundle/dmg/OpenLess_1.2.3_x64.dmg');
const builds = join(root, 'src-tauri/target/release/build');

function put(path, content) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, content);
}

function executable(name, content) {
  const path = join(root, 'bin', name);
  put(path, `#!/usr/bin/env bash\nset -euo pipefail\n${content}\n`);
  chmodSync(path, 0o755);
}

function run(mode = 'success', overrides = {}) {
  const env = { ...process.env };
  for (const name of Object.keys(env)) {
    if (/^(APPLE_|TAURI_SIGNING_|CARGO_PROFILE_RELEASE_|GITHUB_ENV$)/.test(name)) delete env[name];
  }
  return spawnSync('bash', ['scripts/build-mac.sh'], {
    cwd: root,
    encoding: 'utf8',
    env: {
      ...env,
      INSTALL: '0',
      ...overrides,
      BUILD_FIXTURE_MODE: mode,
      TAURI_FIXTURE: join(root, 'bin/fixture-tauri'),
      PATH: `${root}/bin:${env.PATH}`,
    },
  });
}

try {
  mkdirSync(join(root, '../macos/scripts'), { recursive: true });
  for (const name of [
    'build-mac.sh',
    'macos-build-env.sh',
    'check-macos-audio-usage-description.sh',
  ]) {
    copyFileSync(join(scripts, '../../macos/scripts', name), join(root, '../macos/scripts', name));
  }
  put(join(root, '../app/package.json'), '{"version":"1.2.3"}');
  put(
    join(root, 'fixture.plist'),
    `<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>NSMicrophoneUsageDescription</key><string>Microphone</string>
</dict></plist>`,
  );

  executable('uname', 'echo x86_64');
  executable('codesign', 'echo com.apple.security.device.audio-input');
  executable('xattr', 'exit 1');
  put(join(root, '../app/node_modules/.bin/tauri'), '#!/bin/bash\nexec "$TAURI_FIXTURE" "$@"\n');
  chmodSync(join(root, '../app/node_modules/.bin/tauri'), 0o755);
  executable(
    'fixture-tauri',
    `
[[ "$*" == *"-- --locked --timings"* ]]
[[ "$CARGO_PROFILE_RELEASE_CODEGEN_UNITS" == 16 ]]
[[ "$CARGO_PROFILE_RELEASE_STRIP" == debuginfo ]]
app=src-tauri/target/release/bundle/macos/OpenLess.app
dmg=src-tauri/target/release/bundle/dmg/OpenLess_1.2.3_x64.dmg
# Old bundles must be gone before compilation starts, while Cargo stays warm.
[[ ! -e "$app" && ! -e "$dmg" && ! -e "$app.tar.gz" && ! -e "$app.tar.gz.sig" ]]
[[ -f src-tauri/target/release/build/native-helper/build-script-build ]]
if [ "$BUILD_FIXTURE_MODE" = missing ]; then exit 0; fi
mkdir -p "$app/Contents/MacOS" "$(dirname "$dmg")"
cp fixture.plist "$app/Contents/Info.plist"
echo binary > "$app/Contents/MacOS/openless"
cp "$app/Contents/MacOS/openless" "$app/Contents/MacOS/openless-native-capsule"
chmod +x "$app/Contents/MacOS/openless-native-capsule"
# Cargo may reuse a binary compiled before this packaging invocation.
touch -t 200001010000 "$app/Contents/MacOS/openless"
echo dmg > "$dmg"
if [ "$BUILD_FIXTURE_MODE" = failure ]; then exit 23; fi
`,
  );

  put(join(builds, 'native-helper/build-script-build'), 'cached executable');
  put(join(app, 'Contents/MacOS/openless'), 'stale binary');
  put(dmg, 'stale dmg');
  put(`${app}.tar.gz`, 'stale updater');
  put(`${app}.tar.gz.sig`, 'stale signature');

  const protectedBundle = run('success', {
    OPENLESS_BUNDLE_ID: 'com.openless.app.local', OPENLESS_APP_DIR_NAME: 'OpenLess Local', INSTALL: '1',
  });
  assert.notEqual(protectedBundle.status, 0);
  assert.match(protectedBundle.stderr, /personal build/i);
  assert.equal(readFileSync(join(app, 'Contents/MacOS/openless'), 'utf8'), 'stale binary');

  for (let repeat = 0; repeat < 2; repeat += 1) {
    const result = run();
    assert.equal(result.status, 0, result.stdout + result.stderr);
    assert.equal(readFileSync(dmg, 'utf8').trim(), 'dmg');
    assert.equal(
      readFileSync(join(builds, 'native-helper/build-script-build'), 'utf8'),
      'cached executable',
    );
  }
  const failure = run('failure');
  assert.equal(failure.status, 23, failure.stdout + failure.stderr);
  const missing = run('missing');
  assert.notEqual(missing.status, 0, missing.stdout + missing.stderr);
  assert.equal(existsSync(app), false);
  assert.equal(existsSync(dmg), false);
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('macOS warm build and packaging failure tests passed');
