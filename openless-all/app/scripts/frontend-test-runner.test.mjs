import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import process from 'node:process';
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';

import { discoverTestFiles, runTestFiles, runTestFilesParallel } from './frontend-test-runner.mjs';

const discovered = discoverTestFiles();
for (const expected of [
  'scripts/check-android-updater-pubkey.mjs',
  'scripts/macos-audio-usage-description-contract.test.mjs',
  'scripts/build-version-sync.test.mjs',
  'src/lib/hotkeySideModifiers.test.ts',
  'src/features/settings/shell/navigation.test.ts',
]) {
  assert(discovered.includes(expected), `aggregate discovery omitted ${expected}`);
}
assert.equal(
  new Set(discovered).size,
  discovered.length,
  'aggregate discovery must not duplicate tests',
);

const invocations = [];
const statuses = [0, 7, 3, 0];
const exitCode = runTestFiles(
  ['src/lib/passes.test.ts', 'scripts/fails.test.mjs', 'scripts/also-fails.test.mjs', 'scripts/still-runs.test.mjs'],
  {
    appRoot: '/app',
    log: () => {},
    spawn(command, args, options) {
      invocations.push({ command, args, options });
      return { status: statuses[invocations.length - 1] };
    },
    tsxImport: 'file:///tools/tsx-loader.mjs',
  },
);

assert.equal(exitCode, 7, 'the aggregate runner must preserve the first failing child status');
assert.equal(invocations.length, 4, 'the aggregate runner must execute every test despite failures');
assert.deepEqual(invocations[0].args, [
  '--import',
  'file:///tools/tsx-loader.mjs',
  resolve('/app', 'src/lib/passes.test.ts'),
]);
assert.deepEqual(invocations[1].args, [resolve('/app', 'scripts/fails.test.mjs')]);
assert.equal(invocations[0].command, process.execPath);
assert.equal(invocations[1].command, process.execPath);
assert.equal(invocations[0].options.stdio, 'inherit');
assert.equal(invocations[0].options.timeout, 120_000);

for (const failure of [{ error: { code: 'ETIMEDOUT' } }, { error: new Error('spawn failed') }, { status: null }]) {
  let calls = 0;
  const result = runTestFiles(['scripts/fails.test.mjs', 'scripts/still-runs.test.mjs'], {
    appRoot: '/app', log: () => {},
    spawn: () => (++calls === 1 ? failure : { status: 0 }),
  });
  assert.equal(result, failure.error?.code === 'ETIMEDOUT' ? 124 : 1);
  assert.equal(calls, 2, 'startup failures and timeouts must not hide later tests');
}

const scratch = mkdtempSync(resolve(tmpdir(), 'openless-test-timeout-'));
try {
  writeFileSync(
    resolve(scratch, 'hang.mjs'),
    "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);",
  );
  const messages = [];
  const started = performance.now();
  assert.equal(
    runTestFiles(['hang.mjs'], {
      appRoot: scratch,
      timeout: 250,
      log: (message) => messages.push(message),
    }),
    124,
  );
  assert.ok(performance.now() - started < 5000, 'a hung test must not hold the suite');
  assert.ok(messages.some((message) => /timed out after 250ms: hang.mjs/.test(message)));

  const marker = resolve(scratch, 'orphan.txt');
  writeFileSync(
    resolve(scratch, 'hang.test.ts'),
    `import { writeFileSync } from 'node:fs';
const marker: string = ${JSON.stringify(marker)};
process.on('SIGTERM', () => {});
setTimeout(() => writeFileSync(marker, 'orphan'), 2500);
setInterval(() => {}, 1000);`,
  );
  assert.equal(
    runTestFiles(['hang.test.ts'], { appRoot: scratch, timeout: 1500, log: () => {} }),
    124,
  );
  await new Promise((done) => setTimeout(done, 3000));
  assert.equal(existsSync(marker), false, 'timing out must terminate the TypeScript test');
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

// Parallel execution must run independent files concurrently while keeping
// the first failing result in discovery order and the same timeout contract.
const parallelScratch = mkdtempSync(resolve(tmpdir(), 'openless-test-parallel-'));
try {
  const barrier = (mine, other) =>
    `import { existsSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
const root = ${JSON.stringify(parallelScratch)};
writeFileSync(join(root, ${JSON.stringify(mine)}), '');
const deadline = Date.now() + 1500;
while (!existsSync(join(root, ${JSON.stringify(other)})) && Date.now() < deadline) {
  await new Promise((done) => setTimeout(done, 10));
}
if (!existsSync(join(root, ${JSON.stringify(other)}))) process.exit(2);`;
  writeFileSync(resolve(parallelScratch, 'first.mjs'), barrier('first.started', 'second.started'));
  writeFileSync(resolve(parallelScratch, 'second.mjs'), barrier('second.started', 'first.started'));
  writeFileSync(resolve(parallelScratch, 'fail-a.mjs'), 'process.exit(3);');
  writeFileSync(resolve(parallelScratch, 'fail-b.mjs'), 'process.exit(7);');
  writeFileSync(
    resolve(parallelScratch, 'hang.mjs'),
    "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);",
  );

  const parallelLogs = [];
  assert.equal(
    await runTestFilesParallel(['first.mjs', 'second.mjs'], {
      appRoot: parallelScratch,
      concurrency: 2,
      timeout: 2000,
      log: (message) => parallelLogs.push(message),
    }),
    0,
    'two files that wait for each other must complete concurrently',
  );
  assert.equal(
    await runTestFilesParallel(['fail-a.mjs', 'fail-b.mjs'], {
      appRoot: parallelScratch,
      concurrency: 2,
      log: () => {},
      writeOutput: () => {},
    }),
    3,
    'the first failing file in discovery order must set the exit status',
  );
  assert.equal(
    await runTestFilesParallel(['hang.mjs'], {
      appRoot: parallelScratch,
      concurrency: 1,
      timeout: 250,
      log: (message) => parallelLogs.push(message),
      writeOutput: () => {},
    }),
    124,
  );
  assert.ok(parallelLogs.some((message) => /timed out after 250ms: hang\.mjs/.test(message)));
} finally {
  rmSync(parallelScratch, { recursive: true, force: true });
}

console.log('frontend-test-runner.test.mjs passed');
