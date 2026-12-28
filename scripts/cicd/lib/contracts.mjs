import { spawn, spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join, relative, resolve, sep } from 'node:path';
import process from 'node:process';
import { pathToFileURL } from 'node:url';
import { CONTRACTS_ROOT, REPO_ROOT, SCRIPTS_ROOT } from './context.mjs';
import { ensureNodeModules } from './installer.mjs';

function collectFiles(directory, predicate, files = []) {
  if (!existsSync(directory)) return files;
  for (const entry of readdirSync(directory, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  )) {
    const entryPath = join(directory, entry.name);
    if (entry.isDirectory()) {
      collectFiles(entryPath, predicate, files);
    } else if (entry.isFile() && predicate(entry.name)) {
      files.push(entryPath);
    }
  }
  return files;
}

export function discoverContractTests(contractsRoot = CONTRACTS_ROOT) {
  return collectFiles(contractsRoot, (name) => name.endsWith('.test.mjs'))
    .map((file) => relative(contractsRoot, file).split(sep).join('/'))
    .sort();
}

function resolveContractInvocation(testFile, contractsRoot, env = process.env) {
  if (!testFile.endsWith('.mjs')) return null;
  return {
    args: [resolve(contractsRoot, testFile)],
    env,
  };
}

export function runContractTestFiles(
  testFiles,
  {
    contractsRoot = CONTRACTS_ROOT,
    cwd = REPO_ROOT,
    env = process.env,
    log = console.log,
    spawn: spawnImpl = spawnSync,
    timeout = 120_000,
  } = {},
) {
  let exitCode = 0;

  for (const testFile of testFiles) {
    const invocation = resolveContractInvocation(testFile, contractsRoot, env);
    if (!invocation) {
      log(`[contracts] unsupported test file: ${testFile}`);
      exitCode ||= 1;
      continue;
    }

    log(`[contracts] ${testFile}`);
    const started = performance.now();
    const result = spawnImpl(process.execPath, invocation.args, {
      cwd,
      env: invocation.env,
      stdio: 'inherit',
      timeout,
      killSignal: 'SIGKILL',
    });
    const passed = !result.error && result.status === 0;
    log(`[contracts] ${passed ? 'PASS' : 'FAIL'} ${testFile}: ${((performance.now() - started) / 1000).toFixed(1)}s`);
    if (result.error) {
      if (result.error.code === 'ETIMEDOUT') {
        log(`[contracts] timed out after ${timeout}ms: ${testFile}`);
        exitCode ||= 124;
        continue;
      }
      log(`[contracts] failed to start ${testFile}: ${result.error.message}`);
      exitCode ||= 1;
      continue;
    }
    if (result.status !== 0) {
      exitCode ||= result.status ?? 1;
    }
  }

  return exitCode;
}

function runOneContractTest(testFile, contractsRoot, cwd, env, timeout, spawnImpl) {
  return new Promise((resolveResult) => {
    const started = performance.now();
    const invocation = resolveContractInvocation(testFile, contractsRoot, env);
    if (!invocation) {
      resolveResult({
        file: testFile,
        status: 1,
        error: new Error(`unsupported test file: ${testFile}`),
        stdout: '',
        stderr: '',
        seconds: 0,
      });
      return;
    }

    const child = spawnImpl(process.execPath, invocation.args, {
      cwd,
      env: invocation.env,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    let timedOut = false;
    let settled = false;
    const finish = (result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolveResult({
        file: testFile,
        seconds: (performance.now() - started) / 1000,
        stdout,
        stderr,
        ...result,
      });
    };
    const timer = setTimeout(() => {
      timedOut = true;
      child.kill('SIGKILL');
    }, timeout);
    if (typeof timer.unref === 'function') timer.unref();

    child.stdout?.on('data', (chunk) => {
      stdout += chunk.toString();
    });
    child.stderr?.on('data', (chunk) => {
      stderr += chunk.toString();
    });
    child.on('error', (error) => {
      finish({ status: 1, error });
    });
    child.on('close', (status) => {
      if (timedOut) {
        finish({ status: 124, timedOut: true });
      } else if (status === null) {
        finish({ status: 1 });
      } else {
        finish({ status });
      }
    });
  });
}

/**
 * Run contract test files with a bounded worker pool. Every test runs in its
 * own Node process, and the exit code preserves the first failure in discovery
 * order.
 */
export async function runContractTestFilesParallel(
  testFiles,
  {
    contractsRoot = CONTRACTS_ROOT,
    cwd = REPO_ROOT,
    env = process.env,
    log = console.log,
    writeOutput = (text) => process.stdout.write(text),
    spawn: spawnImpl = spawn,
    timeout = 120_000,
    concurrency = Math.min(8, Math.max(1, availableParallelism())),
  } = {},
) {
  const results = new Array(testFiles.length);
  let nextIndex = 0;
  const workerCount = Math.min(Math.max(1, concurrency), testFiles.length);
  const workers = Array.from({ length: workerCount }, async () => {
    while (true) {
      const index = nextIndex;
      nextIndex += 1;
      if (index >= testFiles.length) return;
      results[index] = await runOneContractTest(
        testFiles[index],
        contractsRoot,
        cwd,
        env,
        timeout,
        spawnImpl,
      );
    }
  });
  await Promise.all(workers);

  let exitCode = 0;
  for (const result of results) {
    const { file, status, seconds, error, timedOut, stdout, stderr } = result;
    const passed = status === 0;
    log(`[contracts] ${passed ? 'PASS' : 'FAIL'} ${file}: ${seconds.toFixed(1)}s`);
    if (!passed) {
      if (timedOut) {
        log(`[contracts] timed out after ${timeout}ms: ${file}`);
      } else if (error) {
        log(`[contracts] failed to start ${file}: ${error.message}`);
      }
      if (stdout) writeOutput(stdout);
      if (stderr) writeOutput(stderr);
      exitCode ||= status || 1;
    }
  }
  return exitCode;
}

/** Filter contract test files to the platform-sensitive subset. */
export function selectPlatformSensitive(contractsRoot, testFiles, platform) {
  const escaped = String(platform).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const marked = new RegExp(`(^|[/-])${escaped}([-.]|$)`, 'i');
  return testFiles.filter((file) => {
    if (marked.test(file)) return true;
    const source = readFileSync(join(contractsRoot, file), 'utf8');
    return /process\.platform/.test(source);
  });
}

export async function runContractChecks({
  contractsRoot = CONTRACTS_ROOT,
  scriptsRoot = SCRIPTS_ROOT,
  platformOnly = '',
  concurrency,
  dryRun = false,
  env = process.env,
} = {}) {
  ensureNodeModules({ appRoot: scriptsRoot, label: 'contracts', dryRun, env });

  let testFiles = discoverContractTests(contractsRoot);
  if (platformOnly) {
    const all = testFiles;
    testFiles = selectPlatformSensitive(contractsRoot, all, platformOnly);
    process.stdout.write(
      `[contracts] --platform-only ${platformOnly}: ${testFiles.length}/${all.length} tests\n`,
    );
  }
  if (testFiles.length === 0) {
    throw new Error(`[contracts] no contract tests discovered under ${contractsRoot}`);
  }

  const resolvedConcurrency =
    Number(concurrency || env.OPENLESS_TEST_CONCURRENCY || 0) || undefined;
  if (dryRun) {
    process.stdout.write(
      `[dry-run] Run ${testFiles.length} contract test(s) under ${contractsRoot}\n`,
    );
    return { ok: true, dryRun: true, count: testFiles.length, testFiles };
  }

  process.stdout.write(`[contracts] discovered ${testFiles.length} tests\n`);
  const exitCode = await runContractTestFilesParallel(testFiles, {
    contractsRoot,
    cwd: REPO_ROOT,
    env,
    concurrency: resolvedConcurrency,
  });
  if (exitCode !== 0) {
    const err = new Error(`Contract suite failed with exit code ${exitCode}`);
    err.exitCode = exitCode;
    throw err;
  }
  return { ok: true, dryRun: false, count: testFiles.length, testFiles };
}

const invokedPath = process.argv[1] ? pathToFileURL(resolve(process.argv[1])).href : '';
if (invokedPath === import.meta.url) {
  const platformOnlyIndex = process.argv.indexOf('--platform-only');
  const platformOnly = platformOnlyIndex > -1 ? process.argv[platformOnlyIndex + 1] : '';
  const concurrencyIndex = process.argv.indexOf('--concurrency');
  const concurrencyArg = concurrencyIndex > -1 ? process.argv[concurrencyIndex + 1] : '';
  runContractChecks({ platformOnly, concurrency: concurrencyArg }).catch((err) => {
    process.stderr.write(`${err?.message || err}\n`);
    process.exitCode = err?.exitCode || 1;
  });
}
