import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync, mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';

const script = readFileSync(new URL('../../harmony/scripts/build-harmony-app.sh', import.meta.url), 'utf8');
test('staging ships the freshly compiled custom CARGO_TARGET_DIR host, never a stale default cache', () => {
  const dir = mkdtempSync(join(tmpdir(), 'harmony-host-staging-'));
  try {
    const target = join(dir, 'harmony', 'openless-project');
    const libs = join(target, 'libs');
    const custom = join(dir, 'custom-target');
    const suffix = 'aarch64-unknown-linux-ohos/release';
    mkdirSync(join(custom, suffix), { recursive: true });
    mkdirSync(join(dir, 'harmony', 'rust-target', suffix), { recursive: true });
    mkdirSync(libs, { recursive: true });
    writeFileSync(join(custom, suffix, 'libopenless_harmony_host.so'), 'fresh translation commands');
    writeFileSync(join(dir, 'harmony', 'rust-target', suffix, 'libopenless_harmony_host.so'), 'obsolete no translation');
    const start = script.indexOf('host_library =');
    const staging = script.slice(start, script.indexOf('\nPY\n', start));
    const result = spawnSync('python3', ['-c', 'from pathlib import Path\nimport os, shutil\ntarget = Path(os.environ["TEST_TARGET"])\nlibs = target / "libs"\n' + staging], {
      env: { ...process.env, CARGO_TARGET_DIR: custom, TEST_TARGET: target }, encoding: 'utf8',
    });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(readFileSync(join(libs, 'libopenless_harmony_host.so'), 'utf8'), 'fresh translation commands');
    assert.match(script, /export CARGO_TARGET_DIR=.*\n[\s\S]*?build-harmony-backend\.sh/);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('both themes use fully opaque dock gradient stops, independent of backdrop readiness', () => {
  for (const mode of ['base', 'dark']) {
    const colors = JSON.parse(readFileSync(new URL('../../harmony/entry/src/main/resources/' + mode + '/element/color.json', import.meta.url), 'utf8')).color;
    for (const name of ['c_dock_surface_hi', 'c_dock_surface_lo']) {
      assert.match(colors.find((entry) => entry.name === name).value, /^#[0-9A-F]{6}$/);
    }
  }
});
