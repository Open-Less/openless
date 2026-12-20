import assert from 'node:assert/strict';
import test from 'node:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { isTransientGradleDownloadFailure, runAndroidGradle } from '../../../scripts/cicd/lib/platforms/android-gradle.mjs';

const downloadFailure = (status) => `Could not GET 'https://repo.maven.apache.org/maven2/org/jetbrains/kotlin/kotlin-stdlib/2.3.21/kotlin-stdlib-2.3.21.jar'. Received status code ${status} from server`;
const failure = (stderr) => ({ status: 1, stdout: '', stderr });
const success = { status: 0, stdout: 'BUILD SUCCESSFUL\n', stderr: '' };

function harness(results) {
  const calls = [];
  const delays = [];
  const logs = [];
  return {
    calls, delays, logs,
    dependencies: {
      run: (...args) => {
        calls.push(args);
        assert.ok(results.length, 'unexpected retry');
        return results.shift();
      },
      wait: async (delay) => { delays.push(delay); },
      log: (text) => { logs.push(text); },
    },
  };
}

test('recognizes Maven Central/plugin portal transient download failures only', () => {
  for (const status of [429, 502, 503, 504]) {
    assert.equal(isTransientGradleDownloadFailure(downloadFailure(status)), true);
  }
  assert.equal(isTransientGradleDownloadFailure("Could not HEAD 'https://plugins.gradle.org/m2/example.jar'. Read timed out"), true);
  for (const output of [
    downloadFailure(401), downloadFailure(403), downloadFailure(404),
    'Compilation error: unresolved reference: Received status code 429',
    'SomeTest > testRateLimit FAILED: HTTP 429',
    'Could not resolve project :missing',
    'Gradle daemon disappeared unexpectedly',
  ]) assert.equal(isTransientGradleDownloadFailure(output), false, output);
});

test('retries the CI 429 failure with unchanged tasks and options, preserving logs', async () => {
  const error = failure(downloadFailure(429));
  const h = harness([error, success]);
  const args = [':app:testX86_64DebugUnitTest', ':app:assembleX86_64DebugAndroidTest', '--no-daemon'];
  const options = { cwd: '/project', env: { JAVA_HOME: '/jdk' }, title: 'Android JVM tests' };
  assert.equal(await runAndroidGradle('gradlew', args, options, h.dependencies), success);
  assert.deepEqual(h.delays, [15_000]);
  assert.equal(h.calls.length, 2);
  for (const call of h.calls) {
    assert.deepEqual(call, ['gradlew', args, { ...options, capture: true, allowFailure: true }]);
  }
  assert.ok(h.logs.includes(error.stderr));
  assert.ok(h.logs.includes(success.stdout));
});

test('persistent rate limiting exhausts bounded exponential backoff and fails', async () => {
  const h = harness(Array.from({ length: 4 }, () => failure(downloadFailure(429))));
  await assert.rejects(runAndroidGradle('gradlew', [], {}, h.dependencies), /exit code 1/);
  assert.deepEqual(h.delays, [15_000, 30_000, 60_000]);
  assert.equal(h.calls.length, 4);
});

test('real compilation/test failures and process errors are not retried', async () => {
  for (const result of [
    failure('e: Main.kt: Unresolved reference: missing'),
    failure('There were failing tests. See the report at: file:///tests/index.html'),
    failure(downloadFailure(404)),
    { ...failure(downloadFailure(429)), error: new Error('spawn ENOENT') },
  ]) {
    const h = harness([result]);
    await assert.rejects(runAndroidGradle('gradlew', [], {}, h.dependencies), /Android Gradle failed/);
    assert.equal(h.calls.length, 1);
    assert.deepEqual(h.delays, []);
  }
});

test('real child-process diagnostics survive a download failure followed by success', async () => {
  const directory = mkdtempSync(join(tmpdir(), 'android-gradle-retry-'));
  try {
    const counter = join(directory, 'attempts');
    const code = `
      const fs = require('node:fs');
      const path = process.argv[1];
      const attempt = fs.existsSync(path) ? Number(fs.readFileSync(path, 'utf8')) + 1 : 1;
      fs.writeFileSync(path, String(attempt));
      if (attempt === 1) {
        console.error(${JSON.stringify(downloadFailure(429))});
        process.exitCode = 1;
      } else console.log('BUILD SUCCESSFUL');
    `;
    const logs = [];
    const delays = [];
    const result = await runAndroidGradle(process.execPath, ['-e', code, counter], {}, {
      wait: async (delay) => { delays.push(delay); },
      log: (text) => { logs.push(text); },
    });
    assert.equal(result.status, 0);
    assert.equal(readFileSync(counter, 'utf8'), '2');
    assert.deepEqual(delays, [15_000]);
    assert.match(logs.join(''), /Received status code 429/);
    assert.match(logs.join(''), /BUILD SUCCESSFUL/);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test('success and dry-run return without retrying', async () => {
  for (const dryRun of [false, true]) {
    const h = harness([success]);
    assert.equal(await runAndroidGradle('gradlew', [], { dryRun }, h.dependencies), success);
    assert.equal(h.calls[0][2].dryRun, dryRun);
    assert.deepEqual(h.delays, []);
  }
});
