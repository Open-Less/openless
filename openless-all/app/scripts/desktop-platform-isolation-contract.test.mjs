import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { load } from 'js-yaml';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const all = join(root, 'openless-all');
const read = (file) => readFileSync(file, 'utf8');
function* rustFiles(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const file = join(dir, entry.name);
    if (entry.isDirectory()) yield* rustFiles(file);
    else if (entry.name.endsWith('.rs')) yield file;
  }
}

const selectors = (source) => source.match(/\bcfg(?:_attr)?!?\s*\([^\]]*?\)/gs) ?? [];
const core = join(all, 'app/crates/openless-core/src');
for (const file of rustFiles(core)) {
  let source = read(file);
  const name = relative(core, file);
  if (name === 'fs_ops.rs') continue;
  if (name === 'platform_profile.rs') {
    source = source.replace(
      /^[ \t]*pub fn current_host_transitional\([^\n]*\{\n[\s\S]*?^    }/m,
      '',
    );
  }
  if (name === 'shared_types.rs') {
    // These target checks exercise platform expectations within the unit tests.
    source = source.replace(/^#\[cfg\(test\)\]\nmod tests \{\n[\s\S]*?^}/m, '');
  }
  for (const selector of selectors(source)) {
    assert.doesNotMatch(selector, /\b(target_os|mobile)\b/, file);
  }
}
for (const sharedCrate of ['openless-tauri-shared', 'openless-desktop-tauri']) {
  for (const file of rustFiles(join(all, 'app/crates', sharedCrate, 'src'))) {
    for (const selector of selectors(read(file))) {
      assert.doesNotMatch(selector, /\b(target_os|mobile|desktop|unix|windows)\b/, file);
    }
  }
}

for (const platform of ['macos', 'windows']) {
  for (const crate of ['src-tauri']) {
    const src = join(all, platform, crate, 'src');
    for (const file of rustFiles(src)) {
      let source = read(file);
      if (['lib.rs', 'main.rs'].some((name) => file === join(src, name))) {
        source = source.replace(
          new RegExp(
            `^#\\[cfg\\(not\\(target_os = "${platform}"\\)\\)\\]\\s*compile_error!\\([^;]*;`,
            'm',
          ),
          '',
        );
      }
      for (const selector of selectors(source)) {
        assert.doesNotMatch(selector, /\b(target_os|mobile|desktop|unix|windows)\b/, file);
      }
      const other =
        platform === 'macos'
          ? /\b(?:windows(?:_sys|_core)?|android|mobile_stubs)\s*::/
          : /\b(?:objc2(?:_app_kit|_foundation)?|android|mobile_stubs)\s*::|\b(?:std|os)::(?:macos|unix)\s*::/;
      const code = source.replace(/^\s*\/\/.*$/gm, '');
      assert.doesNotMatch(code, other, file);
      if (crate === 'src-tauri') {
        assert.doesNotMatch(
          code,
          /\b(?:android_types|Android(?:Overlay|Accessibility|Shizuku|InsertStrategy)\w*)\b/,
          file,
        );
        assert.doesNotMatch(
          code,
          /\b(?:\w+_)?android_\w+\b|\bopen_shizuku_app\b/,
          `${file}: desktop source must not declare or register Android IPC`,
        );
      }
    }
  }
}

const retired = ['app', 'native-capsule'].join('/');
const androidShell = ['app', 'src-tauri'].join('/');
for (const directory of [
  retired,
  'macos/native-capsule',
  'windows/native-capsule',
  `${androidShell}/src`,
  `${androidShell}/Cargo.toml`,
  `${androidShell}/backend-tests`,
]) {
  assert.ok(!existsSync(join(all, directory)), `${directory} must stay retired`);
}
for (const [os, forbidden] of [
  ['macos', /\bwindows(?:_sys|_core)?\s*::/],
  ['windows', /\bobjc2(?:_app_kit|_foundation)?\s*::/],
]) {
  for (const sub of ['platform', 'frost']) {
    const file = join(all, 'app/crates/openless-native-capsule/src', sub, `${os}.rs`);
    assert.doesNotMatch(read(file).replace(/^\s*\/\/.*$/gm, ''), forbidden, file);
  }
}
for (const name of ['ci', 'build', 'release', 'distribute']) {
  const workflow = load(read(join(root, '.github/workflows', `${name}.yml`)));
  for (const [id, job] of Object.entries(workflow.jobs)) {
    const steps = job.steps ?? [];
    for (const step of steps) {
      const definition = JSON.stringify(step).replaceAll('\\\\', '/');
      assert.ok(
        !definition.includes(retired),
        `${name}/${id}/${step.name ?? step.uses} references ${retired}`,
      );
      assert.ok(
        !definition.includes(androidShell),
        `${name}/${id}/${step.name ?? step.uses} references ${androidShell}`,
      );
    }
  }
}

for (const platform of ['macos', 'windows']) {
  const cicdSource = read(join(root, 'scripts/cicd/lib/platforms', `${platform}.mjs`));
  assert.ok(
    !cicdSource.includes(androidShell) && !/\bTAURI_ROOT\b/.test(cicdSource),
    `scripts/cicd/lib/platforms/${platform}.mjs must not reference ${androidShell} or TAURI_ROOT`,
  );
}

console.log('Desktop platform isolation contract passed');
