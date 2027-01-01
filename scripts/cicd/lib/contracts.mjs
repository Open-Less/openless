import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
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
  const tests = collectFiles(contractsRoot, (name) => name.endsWith('.test.mjs'));
  // These fixtures live with their hosts. Both run on the Linux contracts job.
  if (resolve(contractsRoot) === CONTRACTS_ROOT && process.platform !== 'win32') {
    tests.push(
      join(REPO_ROOT, 'apps/desktop/src/asr/macos/local/experimental/textstream/test_worker.py'),
      join(REPO_ROOT, 'platforms/harmony/scripts/test-harmony-packaging.py'),
    );
  }
  return tests
    .map((file) => relative(contractsRoot, file).split(sep).join('/'))
    .sort();
}

function stopContract(child) {
  // Descendants may hold the output pipes open long after the test itself exits.
  if (process.platform === 'win32') {
    const killed = spawnSync('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], {
      windowsHide: true, encoding: 'utf8', timeout: 5000,
    });
    if (killed.status !== 0) throw killed.error ?? new Error(killed.stderr || 'taskkill failed');
  } else {
    process.kill(-child.pid, 'SIGKILL');
  }
}

async function runOneContractTest(file, { contractsRoot, cwd, env, timeout, start }) {
  const started = performance.now();
  const result = { file, stdout: '', stderr: '', status: 1 };
  let timer;
  try {
    const python = file.endsWith('.py');
    if (!python && !file.endsWith('.mjs')) throw new Error('Unsupported contract file: ' + file);
    const path = resolve(contractsRoot, file);
    const child = start(python ? 'python3' : process.execPath, python ? ['-B', path] : [path], {
      cwd, env, stdio: ['ignore', 'pipe', 'pipe'], detached: process.platform !== 'win32',
    });
    for (const key of ['stdout', 'stderr']) {
      child[key].setEncoding('utf8').on('data', chunk => { result[key] += chunk; });
    }
    timer = setTimeout(() => {
      result.timedOut = true;
      try {
        stopContract(child);
      } catch (error) {
        result.stderr += '\nCould not stop the entire test process tree: ' + error.message;
        child.kill('SIGKILL');
        child.stdout.destroy();
        child.stderr.destroy();
      }
    }, timeout);
    timer.unref();
    const [code] = await once(child, 'close');
    result.status = result.timedOut ? 124 : code ?? 1;
  } catch (error) {
    result.error = error;
  } finally {
    clearTimeout(timer);
  }
  return { ...result, seconds: (performance.now() - started) / 1000 };
}

/**
 * Run contract test files with a bounded worker pool. Every test runs in its
 * own process, and the exit code preserves the first failure in discovery
 * order.
 */
export async function runContractTestFiles(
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
  const options = { contractsRoot, cwd, env, timeout, start: spawnImpl };
  const results = new Array(testFiles.length);
  let nextIndex = 0;
  const workerCount = Math.min(Math.max(1, concurrency), testFiles.length);
  const workers = Array.from({ length: workerCount }, async () => {
    while (true) {
      const index = nextIndex;
      nextIndex += 1;
      if (index >= testFiles.length) return;
      results[index] = await runOneContractTest(testFiles[index], options);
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
  const exitCode = await runContractTestFiles(testFiles, {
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
