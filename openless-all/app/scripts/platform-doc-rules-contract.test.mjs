import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { extname, join, relative } from 'node:path';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';

const OPENLESS_ALL = join(REPO_ROOT, 'openless-all');

function* walkFiles(dir, { skipDirs = new Set() } = {}) {
  if (!existsSync(dir)) return;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (skipDirs.has(entry.name)) continue;
      yield* walkFiles(join(dir, entry.name), { skipDirs });
    } else if (entry.isFile()) {
      yield join(dir, entry.name);
    }
  }
}

function stripRustTestsAndComments(source) {
  const testIndex = source.indexOf('#[cfg(test)]');
  const production = testIndex >= 0 ? source.slice(0, testIndex) : source;
  return production.replace(/^\s*\/\/.*$/gm, '');
}

// 1. iOS Keyboard & Materials spec rules (docs/design/ios-spec.md):
//    - KeyboardKit must never be reintroduced in iOS code or manifests.
//    - Private KVC `controlsStyle` must never appear in iOS source code.
const IOS_ROOT = join(OPENLESS_ALL, 'ios');
const IOS_CODE_EXTENSIONS = new Set([
  '.swift',
  '.m',
  '.mm',
  '.h',
  '.yml',
  '.yaml',
  '.xcconfig',
  '.pbxproj',
]);
const IOS_SKIP_DIRS = new Set(['.build', '.swiftpm', '.vendor', 'DerivedData', 'Frameworks', 'NativeDeps']);

for (const file of walkFiles(IOS_ROOT, { skipDirs: IOS_SKIP_DIRS })) {
  const ext = extname(file).toLowerCase();
  const base = file.split(/[\\/]/).pop() ?? '';
  if (!IOS_CODE_EXTENSIONS.has(ext) && base !== 'Package.swift') continue;
  const content = readFileSync(file, 'utf8');
  const rel = relative(REPO_ROOT, file);
  assert.doesNotMatch(
    content,
    /\bKeyboardKit\b/,
    `${rel}: deprecated KeyboardKit dependency must not be reintroduced (see docs/design/ios-spec.md)`,
  );
  if (['.swift', '.m', '.mm', '.h'].includes(ext)) {
    const codeOnly = content.replace(/^\s*\/\/.*$/gm, '');
    assert.doesNotMatch(
      codeOnly,
      /\bcontrolsStyle\b/,
      `${rel}: private KVC controlsStyle is forbidden (see docs/design/ios-spec.md)`,
    );
  }
}

// 2. Android standalone native Rust host rules (openless-all/android/README.md):
//    - No Tauri/Wry/Tao/AppHandle dependency or imports in Cargo.toml or production Rust code.
//    - No hardcoded /data/user/0/ or /data/local/tmp paths in production Rust code.
//    - `read_credential` is never exposed; `writableSettingFields` matches update_setting_fields allowlist.
const ANDROID_RUST_ROOT = join(OPENLESS_ALL, 'android/rust');
const androidCargoToml = readFileSync(join(ANDROID_RUST_ROOT, 'Cargo.toml'), 'utf8');
assert.doesNotMatch(
  androidCargoToml,
  /^\s*(?:tauri|wry|tao)(?:[-_][A-Za-z0-9_-]+)?\s*=/m,
  'openless-all/android/rust/Cargo.toml must not depend on tauri/wry/tao',
);

for (const file of walkFiles(join(ANDROID_RUST_ROOT, 'src'))) {
  if (!file.endsWith('.rs')) continue;
  const rel = relative(REPO_ROOT, file);
  if (rel.endsWith('tests.rs') || rel.endsWith('_tests.rs')) continue;
  const prod = stripRustTestsAndComments(readFileSync(file, 'utf8'));
  assert.doesNotMatch(
    prod,
    /\b(?:tauri|wry|tao)\s*::|\bAppHandle\b/,
    `${rel}: standalone Android native host must not link Tauri/Wry/Tao or AppHandle`,
  );
  assert.doesNotMatch(
    prod,
    /\/data\/user\/0\/|\/data\/local\/tmp/,
    `${rel}: standalone Android native host must not hardcode /data/user/0/ or /data/local/tmp`,
  );
}

const androidLibRs = readFileSync(join(ANDROID_RUST_ROOT, 'src/lib.rs'), 'utf8');
const supportedMatch = androidLibRs.match(/const SUPPORTED:\s*&\[&str\]\s*=\s*&\[([\s\S]*?)\];/);
assert.ok(supportedMatch, 'openless-all/android/rust/src/lib.rs must declare SUPPORTED commands');
const supportedCommands = [...supportedMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
assert.ok(
  !supportedCommands.includes('read_credential'),
  'Android native host SUPPORTED commands must never expose read_credential',
);

const capFieldsMatch = androidLibRs.match(/"writableSettingFields"\s*:\s*\[([^\]]+)\]/);
assert.ok(capFieldsMatch, 'native_capabilities() must declare writableSettingFields');
const declaredWritableFields = [...capFieldsMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

const updateBlockMatch = androidLibRs.match(
  /"update_setting_fields"\s*=>\s*\{[\s\S]*?!matches!\(\s*key\.as_str\(\),([\s\S]*?)\)/,
);
assert.ok(updateBlockMatch, 'update_setting_fields must guard allowed setting paths');
const enforcedWritableFields = [...updateBlockMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

assert.deepEqual(
  declaredWritableFields,
  enforcedWritableFields,
  'Android native host writableSettingFields capability must match update_setting_fields allowlist',
);

// 3. Pinned local-asr-test.wav provenance across all host copies (openless-all/android/README.md).
const PINNED_WAV_SHA256 = '9d10e65c03be8cb3c4236f3f33fd6a76d9d341093aaec9e4423c132b44e09a38';
const WAV_COPIES = [
  'openless-all/app/shared/local-asr/local-asr-test.wav',
  'openless-all/android/rust/src/asr/local-asr-test.wav',
  'openless-all/macos/src-tauri/assets/local-asr-test.wav',
  'openless-all/windows/src-tauri/assets/local-asr-test.wav',
];
for (const rel of WAV_COPIES) {
  const abs = join(REPO_ROOT, rel);
  assert.ok(existsSync(abs), `Missing pinned local ASR test fixture: ${rel}`);
  const actual = createHash('sha256').update(readFileSync(abs)).digest('hex');
  assert.equal(actual, PINNED_WAV_SHA256, `SHA-256 mismatch for ${rel}`);
}

console.log('platform-doc-rules-contract.test.mjs passed');
