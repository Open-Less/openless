import { readdirSync, readFileSync } from 'node:fs';
import { spawn, spawnSync } from 'node:child_process';
import { availableParallelism } from 'node:os';
import { dirname, join, relative, resolve, sep } from 'node:path';
import process from 'node:process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const DEFAULT_APP_ROOT = dirname(dirname(fileURLToPath(import.meta.url)));

function collectFiles(directory, predicate, files = []) {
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

export function discoverTestFiles(appRoot = DEFAULT_APP_ROOT) {
  return [
    ...collectFiles(join(appRoot, 'src'), (name) => name.endsWith('.test.ts')),
    ...collectFiles(
      join(appRoot, 'scripts'),
      (name) => name.endsWith('.test.mjs') || (name.startsWith('check-') && name.endsWith('.mjs')),
    ),
  ]
    .map((file) => relative(appRoot, file).split(sep).join('/'))
    .sort();
}

function resolveTestInvocation(testFile, appRoot, tsxImport) {
  if (testFile.endsWith('.test.ts')) {
    return {
      args: ['--import', tsxImport, resolve(appRoot, testFile)],
      env: {
        ...process.env,
        TSX_TSCONFIG_PATH: resolve(DEFAULT_APP_ROOT, 'tsconfig.runtime.json'),
      },
    };
  }
  if (testFile.endsWith('.mjs')) {
    return {
      args: [resolve(appRoot, testFile)],
      env: process.env,
    };
  }
  return null;
}

export function runTestFiles(
  testFiles,
  {
    appRoot = DEFAULT_APP_ROOT,
    log = console.log,
    spawn = spawnSync,
    tsxImport,
    timeout = 120_000,
  } = {},
) {
  let resolvedTsxImport = tsxImport;
  let exitCode = 0;

  for (const testFile of testFiles) {
    if (testFile.endsWith('.test.ts')) resolvedTsxImport ??= import.meta.resolve('tsx');
    const invocation = resolveTestInvocation(testFile, appRoot, resolvedTsxImport);
    if (!invocation) {
      log(`[frontend-tests] unsupported test file: ${testFile}`);
      exitCode ||= 1;
      continue;
    }

    log(`[frontend-tests] ${testFile}`);
    const started = performance.now();
    const result = spawn(process.execPath, invocation.args, {
      cwd: appRoot,
      env: invocation.env,
      stdio: 'inherit',
      timeout,
      killSignal: 'SIGKILL',
    });
    const passed = !result.error && result.status === 0;
    log(`[frontend-tests] ${passed ? 'PASS' : 'FAIL'} ${testFile}: ${((performance.now() - started) / 1000).toFixed(1)}s`);
    if (result.error) {
      if (result.error.code === 'ETIMEDOUT') {
        log(`[frontend-tests] timed out after ${timeout}ms: ${testFile}`);
        exitCode ||= 124;
        continue;
      }
      log(`[frontend-tests] failed to start ${testFile}: ${result.error.message}`);
      exitCode ||= 1;
      continue;
    }
    if (result.status !== 0) {
      exitCode ||= result.status ?? 1;
    }
  }

  return exitCode;
}

function runOneTest(testFile, appRoot, tsxImport, timeout, spawnImpl) {
  return new Promise((resolveResult) => {
    const started = performance.now();
    const invocation = resolveTestInvocation(testFile, appRoot, tsxImport);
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
      cwd: appRoot,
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
 * Run test files with a bounded worker pool. Every test still runs in its own
 * process, and the exit code keeps the first failing result in discovery order.
 */
export async function runTestFilesParallel(
  testFiles,
  {
    appRoot = DEFAULT_APP_ROOT,
    log = console.log,
    writeOutput = (text) => process.stdout.write(text),
    spawn: spawnImpl = spawn,
    tsxImport,
    timeout = 120_000,
    concurrency = Math.min(8, Math.max(1, availableParallelism())),
  } = {},
) {
  let resolvedTsxImport = tsxImport;
  if (testFiles.some((file) => file.endsWith('.test.ts'))) {
    resolvedTsxImport ??= import.meta.resolve('tsx');
  }

  const results = new Array(testFiles.length);
  let nextIndex = 0;
  const workerCount = Math.min(Math.max(1, concurrency), testFiles.length);
  const workers = Array.from({ length: workerCount }, async () => {
    while (true) {
      const index = nextIndex;
      nextIndex += 1;
      if (index >= testFiles.length) return;
      results[index] = await runOneTest(
        testFiles[index],
        appRoot,
        resolvedTsxImport,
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
    log(`[frontend-tests] ${passed ? 'PASS' : 'FAIL'} ${file}: ${seconds.toFixed(1)}s`);
    if (!passed) {
      if (timedOut) {
        log(`[frontend-tests] timed out after ${timeout}ms: ${file}`);
      } else if (error) {
        log(`[frontend-tests] failed to start ${file}: ${error.message}`);
      }
      if (stdout) writeOutput(stdout);
      if (stderr) writeOutput(stderr);
      exitCode ||= status || 1;
    }
  }
  return exitCode;
}

/** Filter test files to the platform-sensitive subset for Windows CI. */
export function selectPlatformSensitive(appRoot, testFiles, platform) {
  const marked = new RegExp(`(^|[/-])${platform}([-.]|$)`, 'i');
  return testFiles.filter((file) => {
    if (marked.test(file)) return true;
    const source = readFileSync(join(appRoot, file), 'utf8');
    return /process\.platform/.test(source);
  });
}

const invokedPath = process.argv[1] ? pathToFileURL(resolve(process.argv[1])).href : '';
if (invokedPath === import.meta.url) {
  const platformOnlyIndex = process.argv.indexOf('--platform-only');
  const platformOnly = platformOnlyIndex > -1 ? process.argv[platformOnlyIndex + 1] : null;
  const concurrencyIndex = process.argv.indexOf('--concurrency');
  const concurrencyArg = concurrencyIndex > -1 ? process.argv[concurrencyIndex + 1] : null;
  const concurrency = Number(concurrencyArg || process.env.OPENLESS_TEST_CONCURRENCY || 0) || undefined;
  let testFiles = discoverTestFiles();
  if (platformOnly) {
    const all = testFiles;
    testFiles = selectPlatformSensitive(DEFAULT_APP_ROOT, all, platformOnly);
    console.log(
      `[frontend-tests] --platform-only ${platformOnly}: ${testFiles.length}/${all.length} tests`,
    );
  }
  if (testFiles.length === 0) {
    console.error('[frontend-tests] no tests discovered');
    process.exitCode = 1;
  } else {
    console.log(`[frontend-tests] discovered ${testFiles.length} tests`);
    process.exitCode = await runTestFilesParallel(testFiles, { concurrency });
  }
}
