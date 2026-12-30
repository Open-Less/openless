import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  mkdirSync,
  mkdtempSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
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

  const env = {
    RUNNER_OS: 'Linux',
    RUNNER_ARCH: 'X64',
    CARGO_HOME: join(sandbox, 'cargo-home'),
    RUSTUP_HOME: join(sandbox, 'rustup-home'),
    RUSTUP_AUTO_INSTALL: '0',
    PATH: '',
  };
  const rustcVersion = 'rustc 1.99.0 (stub)\nhost: x86_64-unknown-linux-gnu';
  const cargoVersion = 'cargo 1.99.0 (stub)';
  const toolCalls = [];
  const runCommand = (command, args, options) => {
    toolCalls.push({ command, args, cwd: options?.cwd, env: options?.env });
    if (command === 'rustc') return rustcVersion;
    if (command === 'cargo') return cargoVersion;
    throw new Error(`Unexpected command: ${command}`);
  };
  const first = computeRustTargetIdentity({
    workspacesInput: '. -> target',
    cacheKey: 'unit test',
    repoRoot: sandbox,
    env,
    runCommand,
  });
  assert.match(first.key, /^rust-target-unit-test-Linux-X64-[0-9a-f]{16}-[0-9a-f]{16}$/);
  assert.equal(first.key.startsWith(first.prefix), true);
  assert.deepEqual(first.paths, [join(sandbox, 'target')]);
  assert.ok(first.inputPaths.includes('crates'));
  assert.ok(first.inputPaths.includes('Cargo.toml'));
  assert.ok(first.inputPaths.includes('Cargo.lock'));
  assert.ok(!first.inputPaths.includes('apps/desktop/src'));
  assert.deepEqual(
    toolCalls.map(({ command, args, cwd }) => ({ command, args, cwd })),
    [
      { command: 'rustc', args: ['-vV'], cwd: sandbox },
      { command: 'cargo', args: ['-V'], cwd: sandbox },
    ],
  );
  assert.ok(toolCalls.every((call) => call.env === env));

  writeFileSync(join(sandbox, 'crates/core/src/lib.rs'), 'pub fn b() {}\n');
  git(['add', '.']);
  git(['commit', '-q', '-m', 'core change']);
  const second = computeRustTargetIdentity({
    workspacesInput: '. -> target',
    cacheKey: 'unit test',
    repoRoot: sandbox,
    env,
    runCommand,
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
    runCommand,
  });
  assert.equal(third.sourceHash, second.sourceHash);

  const upgraded = computeRustTargetIdentity({
    workspacesInput: '. -> target',
    cacheKey: 'unit test',
    repoRoot: sandbox,
    env,
    runCommand: (command) =>
      command === 'rustc' ? 'rustc 1.99.1 (stub)\nhost: x86_64-unknown-linux-gnu' : cargoVersion,
  });
  assert.equal(upgraded.sourceHash, third.sourceHash);
  assert.notEqual(upgraded.envHash, third.envHash);
  assert.notEqual(upgraded.prefix, third.prefix);
  assert.notEqual(upgraded.key, third.key);

  const desktop = computeRustTargetIdentity({
    workspacesInput: 'apps/desktop -> target',
    cacheKey: 'desktop',
    repoRoot: sandbox,
    env,
    runCommand,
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
  const linuxNative = 'platforms/linux/native/src/lib.rs';
  const linuxDesktop = 'apps/desktop/linux/main.rs';
  mkdirSync(join(sandbox, linuxNative, '..'), { recursive: true });
  mkdirSync(join(sandbox, linuxDesktop, '..'), { recursive: true });
  writeFileSync(join(sandbox, linuxNative), 'pub fn native() {}\n');
  writeFileSync(join(sandbox, linuxDesktop), 'fn main() {}\n');
  git(['add', linuxNative, linuxDesktop]);
  git(['commit', '-q', '-m', 'Linux workspace inputs']);

  const linuxIdentity = (workspacesInput) =>
    computeRustTargetIdentity({ workspacesInput, repoRoot: sandbox, env, runCommand });
  const rootBefore = linuxIdentity('. -> target');
  const desktopBefore = linuxIdentity('apps/desktop/linux -> target');

  writeFileSync(join(sandbox, linuxNative), 'pub fn native_changed() {}\n');
  git(['add', linuxNative]);
  git(['commit', '-q', '-m', 'Linux native change']);
  const rootAfterNative = linuxIdentity('. -> target');
  const desktopAfterNative = linuxIdentity('apps/desktop/linux -> target');

  writeFileSync(join(sandbox, linuxDesktop), 'fn main() { println!("changed"); }\n');
  git(['add', linuxDesktop]);
  git(['commit', '-q', '-m', 'Linux desktop change']);
  const rootAfterDesktop = linuxIdentity('. -> target');

  assert.deepEqual({
    rootIncludesLinuxNative: rootAfterNative.sourceHash !== rootBefore.sourceHash,
    linuxDesktopIncludesLinuxNative: desktopAfterNative.sourceHash !== desktopBefore.sourceHash,
    rootIncludesLinuxDesktop: rootAfterDesktop.sourceHash !== rootAfterNative.sourceHash,
  }, {
    rootIncludesLinuxNative: true,
    linuxDesktopIncludesLinuxNative: true,
    rootIncludesLinuxDesktop: true,
  });
  assert.equal(rootAfterDesktop.prefix, rootBefore.prefix);
  normalizeSourceTimestamps({ workspacesInput: '. -> target', repoRoot: sandbox });
  for (const path of [linuxNative, linuxDesktop]) {
    assert.equal(statSync(join(sandbox, path)).mtime.getUTCFullYear(), 2000);
  }
} finally {
  rmSync(sandbox, { recursive: true, force: true });
}

console.log('rust-cache.test.mjs passed');
