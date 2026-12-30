import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import process from 'node:process';
import { mock } from 'node:test';
import {
  discoverContractTests,
  runContractTestFiles,
  selectPlatformSensitive,
} from '../cicd/lib/contracts.mjs';

const discovered = discoverContractTests();
if (process.platform !== 'win32') {
  for (const suite of ['textstream/test_worker.py', 'scripts/test-harmony-packaging.py']) {
    assert(discovered.some(file => file.endsWith('/' + suite)), `missing contract suite: ${suite}`);
  }
}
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

const scratch = mkdtempSync(resolve(tmpdir(), 'openless-contracts-timeout-'));
try {
  const trace = resolve(scratch, 'visited');
  const files = ['passes.test.mjs', 'fails.test.mjs', 'also-fails.test.mjs', 'still-runs.test.mjs'];
  for (const [i, file] of files.entries()) {
    writeFileSync(resolve(scratch, file), `
      import { appendFileSync } from 'node:fs';
      appendFileSync('visited', JSON.stringify([process.execPath, process.argv[1]]) + '\\n');
      console.error('diagnostic ' + ${i});
      process.exitCode = ${[0, 7, 3, 0][i]};
    `);
  }
  const output = [];
  const options = {
    contractsRoot: scratch, cwd: scratch, concurrency: 1,
    log: () => {}, writeOutput: message => output.push(message),
  };
  assert.equal(await runContractTestFiles(files, options), 7);
  const calls = readFileSync(trace, 'utf8').trim().split('\n').map(line => JSON.parse(line));
  assert.deepEqual(calls, files.map(file => [process.execPath, resolve(scratch, file)]));
  assert.deepEqual(output.map(line => line.trim()), ['diagnostic 1', 'diagnostic 2']);
  if (process.platform !== 'win32') {
    writeFileSync(resolve(scratch, 'probe.py'), 'import sys\nprint("python contract error", file=sys.stderr)\nsys.exit(5)\n');
    assert.equal(await runContractTestFiles(['probe.py'], options), 5);
    assert.equal(output.at(-1).trim(), 'python contract error');
  }

  for (const reason of ['invalid-argument', 'start-error', 'signal']) {
    let launches = 0;
    const status = await runContractTestFiles(files.slice(0, 2), {
      ...options,
      spawn(command, args, opts) {
        launches++;
        if (launches > 1) return spawn(command, ['-e', 'process.exit(0)'], opts);
        if (reason === 'invalid-argument') throw new Error('spawn failed');
        if (reason === 'start-error') return spawn(resolve(scratch, 'does-not-exist'), [], opts);
        return spawn(command, ['-e', 'process.kill(process.pid, "SIGTERM")'], opts);
      },
    });
    assert.equal(status, 1);
    assert.equal(launches, 2, 'a failed start or signal must not hide later tests');
  }
  writeFileSync(resolve(scratch, 'windows-only.test.mjs'), 'console.log("ok");\n');
  writeFileSync(resolve(scratch, 'platform-aware.test.mjs'), 'console.log(process.platform);\n');
  writeFileSync(resolve(scratch, 'portable.test.mjs'), 'console.log("portable");\n');

  assert.deepEqual(
    selectPlatformSensitive(
      scratch,
      [files[0], 'windows-only.test.mjs', 'platform-aware.test.mjs', 'portable.test.mjs'],
      'windows',
    ),
    ['windows-only.test.mjs', 'platform-aware.test.mjs'],
  );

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
    "process.on('SIGTERM', () => {}); setInterval(() => {}, 1000); console.log('ready');",
  );

  const parallelLogs = [];
  writeFileSync(resolve(parallelScratch, 'later.test.mjs'),
    "import {writeFileSync} from 'node:fs'; writeFileSync('later', 'ran');");
  assert.equal(
    await runContractTestFiles(['first.test.mjs', 'second.test.mjs'], {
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
    await runContractTestFiles(['fail-a.test.mjs', 'fail-b.test.mjs'], {
      contractsRoot: parallelScratch,
      cwd: parallelScratch,
      concurrency: 2,
      log: () => {},
      writeOutput: () => {},
    }),
    3,
    'the first failing file in discovery order must set the exit status',
  );
  // A grandchild inheriting the output pipe keeps the Node close event pending.
  writeFileSync(resolve(parallelScratch, 'tree.test.mjs'), `
    import { spawn } from 'node:child_process';
    import { writeFileSync } from 'node:fs';
    const child = spawn(process.execPath, ['-e',
      'setTimeout(() => require("node:fs").writeFileSync("late", "leaked"), 1800)',
    ], { stdio: 'inherit' });
    writeFileSync('launched', String(child.pid));
  `);
  assert.equal(await runContractTestFiles(['tree.test.mjs'], {
    contractsRoot: parallelScratch, cwd: parallelScratch, timeout: 1000, log: () => {},
  }), 124);
  assert.match(readFileSync(resolve(parallelScratch, 'launched'), 'utf8'), /^[1-9][0-9]*$/);
  assert.ok(!existsSync(resolve(parallelScratch, 'late')), 'timeout left a child process running');
  const timeoutOptions = {
    contractsRoot: parallelScratch,
    cwd: parallelScratch,
    concurrency: 1,
    timeout: 250,
    log: (message) => parallelLogs.push(message),
    writeOutput: () => {},
  };
  const started = performance.now();
  assert.equal(await runContractTestFiles(['hang.test.mjs'], timeoutOptions), 124);
  assert.ok(performance.now() - started < 5000, 'a hung test must not hold the suite');
  assert.ok(parallelLogs.some((message) => /timed out after 250ms: hang\.test\.mjs/.test(message)));

  // Advance only the hung task's clock. Starting the next Node process can itself
  // take more than 250 ms on a busy host. Both children still run real scripts.
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    const queueStarted = performance.now();
    const status = await runContractTestFiles(['hang.test.mjs', 'later.test.mjs'], {
      ...timeoutOptions,
      spawn(command, args, options) {
        const child = spawn(command, args, options);
        if (args[0] === resolve(parallelScratch, 'hang.test.mjs')) {
          child.stdout.once('data', () => mock.timers.tick(timeoutOptions.timeout));
        }
        return child;
      },
    });
    assert.equal(status, 124);
    assert.ok(performance.now() - queueStarted < 5000, 'the next task must finish promptly');
    assert.equal(readFileSync(resolve(parallelScratch, 'later'), 'utf8'), 'ran');
    assert.ok(parallelLogs.some(message => message.includes('PASS later.test.mjs')));
  } finally {
    mock.timers.reset();
  }
} finally {
  rmSync(parallelScratch, { recursive: true, force: true });
}

console.log('contracts-runner.test.mjs passed');
