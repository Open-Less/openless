import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { REPO_ROOT } from '../context.mjs';

const root = mkdtempSync(join(tmpdir(), 'openless-runtime-'));
function source(file, text) {
  const path = join(root, 'crates/core/src', file);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
}
function check() {
  return spawnSync('pwsh', ['-NoProfile', '-File', 'scripts/check-core-runtime-seam.ps1'],
    { cwd: root, encoding: 'utf8' });
}

try {
  const script = 'scripts/check-core-runtime-seam.ps1';
  mkdirSync(join(root, 'scripts'));
  copyFileSync(join(REPO_ROOT, script), join(root, script));
  const spawn = 'fn launch() { tokio::spawn(async {}); }';
  source('engine.rs', `#[cfg(test)]
mod tests {
    mod startup;
}
mod startup;`);
  source('engine/tests/startup.rs', spawn);
  source('engine/startup.rs', '');
  source('service/mod.rs', '#[cfg(test)]\nmod tests;');
  source('service/tests.rs', 'mod nested;');
  source('service/tests/nested.rs', spawn);
  const valid = check();
  assert.equal(valid.status, 0, valid.stdout + valid.stderr);

  // Same file name, different module. Also keep checking production code
  // after a test declaration and in files that merely end in _tests.rs.
  source('engine/startup.rs', spawn);
  source('service/mod.rs', '#[cfg(test)]\nmod tests;\n' + spawn);
  source('live_tests.rs', spawn);
  source('after.rs', '#[cfg(test)]\nmod helpers {}\nfn launch() {\n    tokio::spawn(async {});\n}');
  const invalid = check();
  assert.equal(invalid.status, 1, invalid.stdout + invalid.stderr);
  for (const file of ['engine/startup.rs', 'service/mod.rs', 'live_tests.rs', 'after.rs']) {
    assert.ok(invalid.stdout.includes(`crates/core/src/${file}: production tokio::spawn`), invalid.stdout);
  }
  assert.match(invalid.stdout, /failed: 4 violation/);
} finally {
  rmSync(root, { recursive: true, force: true });
}
