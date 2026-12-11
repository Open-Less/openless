import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import { stageAndroidImeHost } from '../../../scripts/cicd/lib/platforms/android-ime-host.mjs';

test('instrumentation stages a built Registry host using Cargo target metadata', () => {
  const calls = [];
  const env = { CARGO_TARGET_DIR: '/inherited/cache' };
  stageAndroidImeHost({
    env,
    run(command, args, options) {
      calls.push({ command, args, options });
      assert.equal(options.env, env);
      return { stdout: JSON.stringify({ target_directory: '/inherited/cache' }) };
    },
    mkdir(path, options) { calls.push({ mkdir: path, options }); },
    copy(source, destination) { calls.push({ source, destination }); },
  });
  assert.deepEqual(calls[0].args.slice(0, 2), ['build', '--locked']);
  assert.ok(calls[0].args.includes('x86_64-linux-android'));
  assert.match(calls[0].args[3], /android\/rust\/Cargo.toml$/);
  assert.equal(calls[1].args[0], 'metadata');
  assert.equal(calls[3].source, '/inherited/cache/x86_64-linux-android/debug/libopenless_lib.so');
  assert.match(calls[3].destination, /gen\/android\/app\/src\/main\/jniLibs\/x86_64\/libopenless_lib.so$/);
  assert.equal(env.CARGO_TARGET_DIR, '/inherited/cache');
});

test('dry-run does not parse missing metadata or stage nonexistent artifacts', () => {
  let commands = 0;
  stageAndroidImeHost({
    dryRun: true,
    run(_command, _args, options) { commands++; assert.equal(options.dryRun, true); },
    mkdir() { assert.fail('dry-run created a directory'); },
    copy() { assert.fail('dry-run copied a library'); },
  });
  assert.equal(commands, 2);
});

test('build failure stops staging instead of reusing an old host', () => {
  assert.throws(() => stageAndroidImeHost({
    run() { throw new Error('build failed'); },
    copy() { assert.fail('must not copy stale library'); },
  }), /build failed/);
});

test('Android checks stage the Registry host before constructing instrumentation APKs', () => {
  const source = readFileSync(new URL('../../../scripts/cicd/lib/platforms/android.mjs', import.meta.url), 'utf8');
  const stage = source.indexOf('stageAndroidImeHost({ env: cargoEnv, dryRun })');
  const assemble = source.indexOf("':app:assembleX86_64DebugAndroidTest'");
  assert.ok(stage > 0 && stage < assemble);
});
