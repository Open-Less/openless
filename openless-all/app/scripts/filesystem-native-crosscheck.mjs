// Type-check the exact native adapter/fixtures against the actual Core port on
// every supported host target, without requiring a foreign linker or native SDK.
// This is not a substitute for each host's full CI integration suite.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const hostOnly = process.argv.includes('--host-only');
const app = fileURLToPath(new URL('../', import.meta.url));
const source = readFileSync(join(app, 'crates/openless-core/src/ports.rs'), 'utf8');
const start = source.indexOf('pub trait FileSystemPort:');
assert.ok(start >= 0);
let end = source.indexOf('{', start) + 1;
let depth = 1;
for (; depth > 0 && end < source.length; end++) {
  if (source[end] === '{') depth++;
  if (source[end] === '}') depth--;
}
assert.equal(depth, 0);
const port = source.slice(start, end);
const adapter = JSON.stringify(join(app, 'hosts/filesystem.rs'));
const dispatch = JSON.stringify(join(app, 'crates/openless-core/src/fs_ops.rs'));
const filesystem = JSON.stringify(join(app, 'crates/openless-core/src/filesystem.rs'));
const directory = mkdtempSync(join(tmpdir(), 'openless-fs-crosscheck-'));
try {
  const file = join(directory, 'filesystem_crosscheck.rs');
  const harness = `
extern crate self as openless_core;
#[path = ${filesystem}]
pub mod filesystem;
pub mod ports {
    use crate::filesystem::{File, Metadata, OpenOptions, ReadDir};
    use std::path::{Path, PathBuf};
    ${port}
}
#[path = ${dispatch}]
pub mod fs_ops;
#[path = ${adapter}]
mod native;

// The standalone harness omits the model loader that normally uses this port.
#[cfg_attr(test, test)]
fn check_installation_stamp() {
    native::install();
    let path = std::env::current_exe().unwrap();
    let file = fs_ops::open_file(&path).unwrap();
    let stamp = file.installation_stamp();
    assert_eq!(stamp, fs_ops::open_file(&path).unwrap().installation_stamp());
    #[cfg(unix)]
    assert_eq!(stamp.unwrap()[2], std::fs::metadata(&path).unwrap().len());
    #[cfg(not(unix))]
    assert!(stamp.is_none());
}
`;
  writeFileSync(file, harness);
  if (hostOnly) {
    const result = spawnSync(
      'rustc',
      ['--edition=2021', '--test', '--emit=metadata', '--deny=warnings', '--out-dir', directory, file],
      { encoding: 'utf8' },
    );
    assert.equal(result.status, 0, `host: ${result.error ?? result.stderr}`);
    console.log('host: native filesystem adapter, dispatch and fixtures type-check passed');
  } else {
    for (const target of [
      'x86_64-unknown-linux-gnu',
      'aarch64-apple-darwin',
      'x86_64-pc-windows-msvc',
      'aarch64-linux-android',
      'aarch64-unknown-linux-ohos',
    ]) {
      const result = spawnSync('rustc', [
        '--edition=2021', '--test', '--emit=metadata', '--deny=warnings',
        '--target', target, '--out-dir', directory, file,
      ], { encoding: 'utf8' });
      assert.equal(result.status, 0, `${target}: ${result.error ?? result.stderr}`);
      console.log(`${target}: native filesystem adapter, dispatch and fixtures type-check passed`);
    }
  }
  // Compile WITHOUT cfg(test) or test-filesystem: a forgotten production
  // injection must fail closed, even though a local test fallback exists.
  writeFileSync(file, harness + `
fn main() {
    let path = std::env::temp_dir();
    assert_eq!(fs_ops::metadata(&path).unwrap_err().kind(), std::io::ErrorKind::NotConnected);
    check_installation_stamp();
    assert!(fs_ops::metadata(&path).unwrap().is_dir());
    assert!(fs_ops::install(std::sync::Arc::new(native::LocalFileSystem)).is_err());
}
`);
  const executable = join(directory, process.platform === 'win32' ? 'production.exe' : 'production');
  const compiled = spawnSync('rustc', ['--edition=2021', '--deny=warnings', '-o', executable, file], { encoding: 'utf8' });
  assert.equal(compiled.status, 0, compiled.error ?? compiled.stderr);
  const executed = spawnSync(executable, [], { encoding: 'utf8' });
  assert.equal(executed.status, 0, executed.error ?? executed.stderr);
  console.log('Production dispatch: missing installation fails closed; host injection succeeds');
} finally {
  rmSync(directory, { recursive: true, force: true });
}
