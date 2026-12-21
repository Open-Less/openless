import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
  computeRustTargetIdentity,
  normalizeSourceTimestamps,
  parseWorkspaces,
  rustInputPaths,
} from '../cicd/lib/rust-cache.mjs';

const sandbox = mkdtempSync(join(tmpdir(), 'openless-rust-cache-test-'));
try {
  const git = (args) =>
    execFileSync('git', args, {
      cwd: sandbox,
      encoding: 'utf8',
      env: {
        ...process.env,
        GIT_AUTHOR_NAME: 'OpenLess Test',
        GIT_AUTHOR_EMAIL: 'test@example.invalid',
        GIT_COMMITTER_NAME: 'OpenLess Test',
        GIT_COMMITTER_EMAIL: 'test@example.invalid',
      },
    });
  git(['init', '-q']);
  mkdirSync(join(sandbox, 'crates/core/src'), { recursive: true });
  mkdirSync(join(sandbox, 'apps/desktop/src'), { recursive: true });
  writeFileSync(join(sandbox, 'Cargo.toml'), '[workspace]\n');
  writeFileSync(join(sandbox, 'Cargo.lock'), 'version = 4\n');
  writeFileSync(join(sandbox, 'crates/core/src/lib.rs'), 'pub fn a() {}\n');
  writeFileSync(join(sandbox, 'apps/desktop/Cargo.toml'), '[package]\nname = "desktop"\n');
  writeFileSync(join(sandbox, 'apps/desktop/src/main.rs'), 'fn main() {}\n');
  git(['add', '.']);
  git(['commit', '-q', '-m', 'initial']);

  const env = { ...process.env, RUNNER_OS: 'Linux', RUNNER_ARCH: 'X64' };
  const first = computeRustTargetIdentity({
    workspacesInput: '. -> target',
    cacheKey: 'unit test',
    repoRoot: sandbox,
    env,
  });
  assert.match(first.key, /^rust-target-unit-test-Linux-X64-[0-9a-f]{16}-[0-9a-f]{16}$/);
  assert.equal(first.key.startsWith(first.prefix), true);
  assert.deepEqual(first.paths, [join(sandbox, 'target')]);
  assert.ok(first.inputPaths.includes('crates'));
  assert.ok(first.inputPaths.includes('Cargo.toml'));
  assert.ok(first.inputPaths.includes('Cargo.lock'));
  assert.ok(!first.inputPaths.includes('apps/desktop/src'));

  writeFileSync(join(sandbox, 'crates/core/src/lib.rs'), 'pub fn b() {}\n');
  git(['add', '.']);
  git(['commit', '-q', '-m', 'core change']);
  const second = computeRustTargetIdentity({
    workspacesInput: '. -> target',
    cacheKey: 'unit test',
    repoRoot: sandbox,
    env,
  });
  assert.equal(second.prefix, first.prefix);
  assert.notEqual(second.sourceHash, first.sourceHash);
  assert.notEqual(second.key, first.key);

  writeFileSync(join(sandbox, 'apps/desktop/src/main.rs'), 'fn main() { println!("x"); }\n');
  git(['add', '.']);
  git(['commit', '-q', '-m', 'desktop change']);
  const third = computeRustTargetIdentity({
    workspacesInput: '. -> target',
    cacheKey: 'unit test',
    repoRoot: sandbox,
    env,
  });
  assert.equal(third.sourceHash, second.sourceHash);

  const desktop = computeRustTargetIdentity({
    workspacesInput: 'apps/desktop -> target',
    cacheKey: 'desktop',
    repoRoot: sandbox,
    env,
  });
  assert.deepEqual(desktop.paths, [join(sandbox, 'apps/desktop/target')]);
  assert.ok(desktop.inputPaths.includes('apps/desktop/src'));

  const touched = normalizeSourceTimestamps({
    workspacesInput: '. -> target',
    repoRoot: sandbox,
  });
  assert.ok(touched.touched >= 3);
  assert.equal(
    statSync(join(sandbox, 'crates/core/src/lib.rs')).mtime.getUTCFullYear(),
    2000,
  );

  assert.deepEqual(
    parseWorkspaces('. -> apps/desktop/linux/target', sandbox).map((item) => item.target),
    [join(sandbox, 'apps/desktop/linux/target')],
  );
  assert.deepEqual(
    rustInputPaths(parseWorkspaces('. -> target', sandbox), sandbox),
    [
      'Cargo.lock',
      'Cargo.toml',
      'crates',
    ],
  );
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('rust-cache.test.mjs passed');
