import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { load } from 'js-yaml';
import { AREAS } from './ci-impact.mjs';

const scratch = mkdtempSync(join(tmpdir(), 'openless-changed-areas-'));
const script = fileURLToPath(new URL('./ci-changed-areas.sh', import.meta.url));
const git = (args) => execFileSync('git', args, { cwd: scratch, encoding: 'utf8' }).trim();
const decide = (area, base) =>
  execFileSync('bash', [script, area, base], { cwd: scratch, encoding: 'utf8' }).trim();

try {
  git(['init', '--quiet']);
  git(['config', 'user.email', 'ci@example.invalid']);
  git(['config', 'user.name', 'CI Contract']);
  git(['config', 'commit.gpgsign', 'false']);
  git(['commit', '--quiet', '--allow-empty', '-m', 'base']);
  const samples = [
    ['docs/architecture.md', []],
    ['aoci.code.txt', []],
    ['.aoci/baseline.json', []],
    ['.aoci/config.json', AREAS],
    ['.github/workflows/ci.yml', AREAS],
    ['openless-all/app/scripts/new-contract.test.mjs', AREAS],
    ['openless-all/app/assets/vocab-presets.json', AREAS],
    ['openless-all/app/Cargo.lock', AREAS],
    ['openless-all/macos/Info.plist', ['macos']],
    ['openless-all/macos/src-tauri/Cargo.lock', ['macos', 'macos-msrv']],
    ['openless-all/macos/native-capsule/src/main.rs', ['macos', 'macos-msrv', 'macos-capsule']],
    ['openless-all/windows/nsis/installer.nsh', ['windows']],
    ['openless-all/windows/src-tauri/Cargo.toml', ['windows', 'windows-msrv']],
    [
      'openless-all/windows/native-capsule/Cargo.toml',
      ['windows', 'windows-msrv', 'windows-capsule'],
    ],
    ['openless-all/linux/egui/Cargo.toml', ['linux']],
    ['openless-all/linux/egui/package-revision', ['linux']],
    ['openless-all/linux/fcitx5-plugin/openless.cpp', ['linux']],
    [
      'openless-all/app/crates/openless-tauri-shared/Cargo.lock',
      ['core_browser', 'macos', 'windows', 'macos-msrv', 'windows-msrv'],
    ],
    [
      'openless-all/app/crates/openless-core/src/lib.rs',
      [
        'core_browser',
        'macos',
        'windows',
        'macos-msrv',
        'windows-msrv',
        'linux',
        'harmony',
        'android',
        'ios-device',
      ],
    ],
    [
      'openless-all/app/vendor/cpal/src/lib.rs',
      ['core_browser', 'macos', 'windows', 'macos-msrv', 'windows-msrv', 'android'],
    ],
    [
      'openless-all/app/vendor/tauri-runtime-wry/src/lib.rs',
      ['macos', 'windows', 'macos-msrv', 'windows-msrv', 'android'],
    ],
    ['openless-all/app/src-tauri/src/lib.rs', ['android']],
    ['openless-all/app/src-tauri/Cargo.toml', ['android']],
    ['openless-all/android/kotlin/OpenLessImeService.kt', ['android']],
    ['openless-all/app/mobile-ime/openless_rime.cpp', ['android', 'harmony']],
    ['openless-all/ios/Packages/File.swift', ['ios-device']],
    ['openless-all/harmony/entry/src/main/ets/pages/Index.ets', ['harmony']],
    ['openless-all/harmony/rust/src/lib.rs', ['harmony']],
    [
      'openless-all/app/package.json',
      ['core_browser', 'macos', 'windows', 'android', 'frontend', 'harmony'],
    ],
    [
      'openless-all/app/src/features/style-packs/Style.tsx',
      ['core_browser', 'macos', 'windows', 'frontend', 'harmony'],
    ],
    [
      'openless-all/android/frontend/components/AndroidPermissionsPanel.tsx',
      ['core_browser', 'macos', 'windows', 'frontend', 'harmony'],
    ],
  ];
  for (const [file, expected] of samples) {
    const base = git(['rev-parse', 'HEAD']);
    mkdirSync(dirname(join(scratch, file)), { recursive: true });
    writeFileSync(join(scratch, file), 'change\n');
    git(['add', '--', file]);
    git(['commit', '--quiet', '-m', file]);
    for (const area of AREAS)
      assert.equal(decide(area, base), String(expected.includes(area)), `${file} → ${area}`);
  }
  for (const area of AREAS) {
    for (const base of ['', 'deadbeefdeadbeef', git(['rev-parse', 'HEAD'])]) {
      assert.equal(decide(area, base), 'true', `fail open: ${area}`);
    }
  }
  assert.equal(decide('unknown', git(['rev-parse', 'HEAD^'])), 'true');
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

const { jobs } = load(
  readFileSync(new URL('../../../.github/workflows/ci.yml', import.meta.url), 'utf8'),
);
const detector = jobs.changes.steps.find((step) => step.id === 'detect');
for (const area of AREAS) {
  const output = area === 'ios-device' ? 'ios' : area;
  assert.equal(jobs.changes.outputs[output], '${{ steps.detect.outputs.' + area + ' }}');
  assert.ok(
    detector.run
      .match(/for area in (.*); do/)[1]
      .split(' ')
      .includes(area),
  );
}
for (const [name, area] of Object.entries({
  macos: 'macos',
  windows: 'windows',
  'macos-msrv': 'macos-msrv',
  'windows-msrv': 'windows-msrv',
  'macos-capsule': 'macos-capsule',
  'windows-capsule': 'windows-capsule',
  'desktop-shared': 'core_browser',
  'linux-validation': 'linux',
  'android-check': 'android',
  'harmony-check': 'harmony',
  'ui-motion-browsers': 'frontend',
})) {
  assert.ok(jobs[name].needs.includes('changes'));
  assert.ok(jobs[name].if.includes(`needs.changes.outputs.${area} != 'false'`));
}

console.log('CI changed-area routing and fail-open gates passed');
