import assert from 'node:assert/strict';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import process from 'node:process';
import {
  discoverContractTests,
  runContractTestFiles,
  runContractTestFilesParallel,
  selectPlatformSensitive,
} from '../cicd/lib/contracts.mjs';

const discovered = discoverContractTests();
for (const expected of [
  'android-abi-matrix.test.mjs',
  'android-compact-apk-contract.test.mjs',
  'build-impact-graph.test.mjs',
  'build-release-pipeline.test.mjs',
  'build-version-sync.test.mjs',
  'build-workflows-contract.test.mjs',
  'contracts-runner.test.mjs',
  'harmony-editor-compat.test.mjs',
  'macos-audio-usage-description-contract.test.mjs',
  'remote-input-audio-queue.test.mjs',
  'repo-docs-and-boundaries-contract.test.mjs',
  'typography-rules-contract.test.mjs',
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
const exitCode = runContractTestFiles(
  ['passes.test.mjs', 'fails.test.mjs', 'also-fails.test.mjs', 'still-runs.test.mjs'],
  {
    contractsRoot: '/contracts',
    cwd: '/repo',
    log: () => {},
    spawn(command, args, options) {
      invocations.push({ command, args, options });
      return { status: statuses[invocations.length - 1] };
    },
  },
);

assert.equal(exitCode, 7, 'the aggregate runner must preserve the first failing child status');
assert.equal(invocations.length, 4, 'the aggregate runner must execute every test despite failures');
assert.deepEqual(invocations[0].args, [resolve('/contracts', 'passes.test.mjs')]);
assert.deepEqual(invocations[1].args, [resolve('/contracts', 'fails.test.mjs')]);
assert.equal(invocations[0].command, process.execPath);
assert.equal(invocations[0].options.stdio, 'inherit');
assert.equal(invocations[0].options.timeout, 120_000);

for (const failure of [{ error: { code: 'ETIMEDOUT' } }, { error: new Error('spawn failed') }, { status: null }]) {
  let calls = 0;
  const result = runContractTestFiles(['fails.test.mjs', 'still-runs.test.mjs'], {
    contractsRoot: '/contracts',
    cwd: '/repo',
    log: () => {},
    spawn: () => (++calls === 1 ? failure : { status: 0 }),
  });
  assert.equal(result, failure.error?.code === 'ETIMEDOUT' ? 124 : 1);
  assert.equal(calls, 2, 'startup failures and timeouts must not hide later tests');
}

const scratch = mkdtempSync(resolve(tmpdir(), 'openless-contracts-timeout-'));
try {
  writeFileSync(
    resolve(scratch, 'hang.test.mjs'),
    "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);",
  );
  writeFileSync(resolve(scratch, 'windows-only.test.mjs'), 'console.log("ok");\n');
  writeFileSync(resolve(scratch, 'platform-aware.test.mjs'), 'console.log(process.platform);\n');
  writeFileSync(resolve(scratch, 'portable.test.mjs'), 'console.log("portable");\n');

  assert.deepEqual(
    selectPlatformSensitive(
      scratch,
      ['hang.test.mjs', 'windows-only.test.mjs', 'platform-aware.test.mjs', 'portable.test.mjs'],
      'windows',
    ),
    ['windows-only.test.mjs', 'platform-aware.test.mjs'],
  );

  const messages = [];
  const started = performance.now();
  assert.equal(
    runContractTestFiles(['hang.test.mjs'], {
      contractsRoot: scratch,
      cwd: scratch,
      timeout: 250,
      log: (message) => messages.push(message),
    }),
    124,
  );
  assert.ok(performance.now() - started < 5000, 'a hung test must not hold the suite');
  assert.ok(messages.some((message) => /timed out after 250ms: hang\.test\.mjs/.test(message)));
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

// Parallel execution must run independent files concurrently while keeping
// the first failing result in discovery order and the same timeout contract.
const parallelScratch = mkdtempSync(resolve(tmpdir(), 'openless-contracts-parallel-'));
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
  writeFileSync(resolve(parallelScratch, 'first.test.mjs'), barrier('first.started', 'second.started'));
  writeFileSync(resolve(parallelScratch, 'second.test.mjs'), barrier('second.started', 'first.started'));
  writeFileSync(resolve(parallelScratch, 'fail-a.test.mjs'), 'process.exit(3);');
  writeFileSync(resolve(parallelScratch, 'fail-b.test.mjs'), 'process.exit(7);');
  writeFileSync(
    resolve(parallelScratch, 'hang.test.mjs'),
    "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000);",
  );

  const parallelLogs = [];
  assert.equal(
    await runContractTestFilesParallel(['first.test.mjs', 'second.test.mjs'], {
      contractsRoot: parallelScratch,
      cwd: parallelScratch,
      concurrency: 2,
      timeout: 2000,
      log: (message) => parallelLogs.push(message),
    }),
    0,
    'two files that wait for each other must complete concurrently',
  );
  assert.equal(
    await runContractTestFilesParallel(['fail-a.test.mjs', 'fail-b.test.mjs'], {
      contractsRoot: parallelScratch,
      cwd: parallelScratch,
      concurrency: 2,
      log: () => {},
      writeOutput: () => {},
    }),
    3,
    'the first failing file in discovery order must set the exit status',
  );
  assert.equal(
    await runContractTestFilesParallel(['hang.test.mjs'], {
      contractsRoot: parallelScratch,
      cwd: parallelScratch,
      concurrency: 1,
      timeout: 250,
      log: (message) => parallelLogs.push(message),
      writeOutput: () => {},
    }),
    124,
  );
  assert.ok(parallelLogs.some((message) => /timed out after 250ms: hang\.test\.mjs/.test(message)));
} finally {
  rmSync(parallelScratch, { recursive: true, force: true });
}

console.log('contracts-runner.test.mjs passed');
