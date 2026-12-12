import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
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
  assert.doesNotMatch(source, /\bcurrent_host_transitional\b/, file);
  assert.doesNotMatch(source, /\b(?:is_retired_macos_asr_provider|retire_macos_local_asr|retired_macos_view|retire_macos_local_models)\b/, file);
  assert.doesNotMatch(source, /\bstd::os\s*::/, `${file}: native APIs belong to hosts`);
  assert.doesNotMatch(source, /\bFile::(?:open|create|create_new|options)\s*\(/, `${file}: open handles through the filesystem port`);
  if (file !== join(core, 'fs_ops.rs')) {
    assert.doesNotMatch(source, /\bstd::fs::(?:OpenOptions|DirBuilder)::/, `${file}: open handles through the filesystem port`);
    assert.doesNotMatch(source, /\buse\s+std::(?:fs\b|\{[^;]*\bfs\b)/s, `${file}: import filesystem operations through the port`);
  }
  assert.doesNotMatch(source, /\bstd::fs::(?:File::(?:open|create)|(?:read|write|rename|metadata|symlink_metadata|create_dir|create_dir_all|remove_file|remove_dir|remove_dir_all|copy|hard_link|canonicalize|read_dir|read_to_string|set_permissions|exists)\s*\()/, `${file}: filesystem effects must use the port`);
  // No exemptions: native filesystem and security fixtures belong to host adapters.
  for (const selector of selectors(source)) {
    assert.doesNotMatch(selector, /\b(target_os|target_env|target_arch|mobile|desktop|unix|windows)\b/, file);
  }
}
// Every composition root must explicitly install the native adapter. Standalone
// test binaries opt into a local adapter only via dev-dependencies, never in production.
for (const [host, entry] of [
  ['macos/src-tauri', 'lib.rs'],
  ['windows/src-tauri', 'lib.rs'],
  ['ios/CoreHost', 'lib.rs'],
  ['android/rust', 'lib.rs'],
  ['harmony/rust', 'lib.rs'],
  ['linux/host', 'backend.rs'],
]) {
  const source = read(join(all, host, 'src', entry));
  const adapterName = host === 'ios/CoreHost' ? 'host_filesystem' : 'filesystem';
  assert.ok(source.includes(`${adapterName}::install()`), host);
  if (host === 'linux/host') {
    assert.ok(source.indexOf('filesystem::install()') < source.indexOf('UsageLedger::at_data_dir'), 'Linux must install before the shared-provider factory opens stores');
  }
  const adapter = source.match(/#\[path = "([^"]*hosts\/filesystem\.rs)"\]\s*mod (\w+);/);
  assert.ok(adapter, `${host}: missing explicit native filesystem adapter`);
  assert.equal(adapter[2], adapterName, host);
  assert.ok(existsSync(join(all, host, 'src', adapter[1])), host);
}
// linux-web tests also open Core directly, without running the host entry point.
for (const host of ['macos/src-tauri', 'windows/src-tauri', 'android/rust', 'harmony/rust', 'linux/host', 'linux/web']) {
  const manifest = read(join(all, host, 'Cargo.toml'));
  const dev = manifest.split('[dev-dependencies]')[1]?.split(/\n\[/)[0];
  assert.match(dev ?? '', /features = \[[^\]]*"test-filesystem"[^\]]*\]/, host);
  assert.equal((manifest.match(/"test-filesystem"/g) ?? []).length, 1, `${host}: test adapter must not be a production feature`);
}

// Cross-platform expectations must also run in Core integration tests on every OS.
for (const file of rustFiles(join(all, 'app/crates/openless-core/tests'))) {
  const source = read(file);
  assert.doesNotMatch(source, /\bcurrent_host_transitional\b/, file);
  for (const selector of selectors(source)) {
    assert.doesNotMatch(selector, /\b(target_os|target_env|target_arch|mobile|desktop)\b/, file);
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
