import { spawnSync } from 'node:child_process';
import { appendFileSync, existsSync, mkdirSync } from 'node:fs';
import os from 'node:os';
import { dirname, join, resolve } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const LIB_DIR = dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = resolve(LIB_DIR, '../../..');
export const OPENLESS_ALL_ROOT = join(REPO_ROOT, 'openless-all');
export const APP_ROOT = join(OPENLESS_ALL_ROOT, 'app');
export const ANDROID_TAURI_ROOT = join(APP_ROOT, 'src-tauri');
export const TAURI_ROOT = ANDROID_TAURI_ROOT;
export const MACOS_ROOT = join(OPENLESS_ALL_ROOT, 'macos');
export const MACOS_TAURI_ROOT = join(MACOS_ROOT, 'src-tauri');
export const WINDOWS_ROOT = join(OPENLESS_ALL_ROOT, 'windows');
export const WINDOWS_TAURI_ROOT = join(WINDOWS_ROOT, 'src-tauri');
export const LINUX_ROOT = join(OPENLESS_ALL_ROOT, 'linux');
export const ANDROID_ROOT = join(OPENLESS_ALL_ROOT, 'android');
export const IOS_ROOT = process.env.OPENLESS_IOS_SOURCE_DIR || join(OPENLESS_ALL_ROOT, 'ios');
export const HARMONY_ROOT = join(OPENLESS_ALL_ROOT, 'harmony');

export const PINNED_RUST_TOOLCHAIN = '1.99.0';
export const PINNED_NODE_MAJOR = '22';
export const PINNED_ANDROID_NDK = '26.1.10909125';
export const PINNED_ANDROID_API = '36';
export const PINNED_ANDROID_BUILD_TOOLS = '36.0.0';
export const DEFAULT_CDN_BASE_URL = 'https://dl.aeoform.com';
export const DEFAULT_GITHUB_REPO = 'Open-Less/openless';

export function isCi(env = process.env) {
  return env.CI === 'true' || env.GITHUB_ACTIONS === 'true';
}

export function detectHostPlatform() {
  switch (process.platform) {
    case 'darwin':
      return 'macos';
    case 'win32':
      return 'windows';
    case 'linux':
      return 'linux';
    default:
      return process.platform;
  }
}

export function detectHostArch() {
  switch (process.arch) {
    case 'arm64':
      return 'aarch64';
    case 'x64':
      return 'x86_64';
    default:
      return process.arch;
  }
}

export function beginGroup(title) {
  if (process.env.GITHUB_ACTIONS === 'true') {
    process.stdout.write(`::group::${title}\n`);
  } else {
    process.stdout.write(`\n==> ${title}\n`);
  }
}

export function endGroup() {
  if (process.env.GITHUB_ACTIONS === 'true') {
    process.stdout.write('::endgroup::\n');
  }
}

export function writeGithubOutput(entries, env = process.env) {
  const outputPath = env.GITHUB_OUTPUT;
  if (!outputPath) return;
  const lines = [];
  for (const [key, rawValue] of Object.entries(entries)) {
    const value = String(rawValue ?? '');
    if (value.includes('\n')) {
      const delimiter = `OPENLESS_EOF_${Math.random().toString(36).slice(2, 10)}`;
      lines.push(`${key}<<${delimiter}`, value, delimiter);
    } else {
      lines.push(`${key}=${value}`);
    }
  }
  if (lines.length > 0) {
    appendFileSync(outputPath, `${lines.join('\n')}\n`, 'utf8');
  }
}

export function writeGithubEnv(entries, env = process.env) {
  const envPath = env.GITHUB_ENV;
  if (!envPath) return;
  const lines = [];
  for (const [key, rawValue] of Object.entries(entries)) {
    const value = String(rawValue ?? '');
    if (value.includes('\n')) {
      const delimiter = `OPENLESS_ENV_${Math.random().toString(36).slice(2, 10)}`;
      lines.push(`${key}<<${delimiter}`, value, delimiter);
    } else {
      lines.push(`${key}=${value}`);
    }
  }
  if (lines.length > 0) {
    appendFileSync(envPath, `${lines.join('\n')}\n`, 'utf8');
  }
}

export function writeStepSummary(markdown, env = process.env) {
  const summaryPath = env.GITHUB_STEP_SUMMARY;
  if (!summaryPath) return;
  appendFileSync(summaryPath, `${markdown.trimEnd()}\n\n`, 'utf8');
}

export function formatDuration(ms) {
  if (ms < 1000) return `${Math.round(ms)}ms`;
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(1)}s`;
  const mins = Math.floor(seconds / 60);
  const rem = Math.round(seconds % 60);
  return `${mins}m${String(rem).padStart(2, '0')}s`;
}

const REDACT_VALUE_FLAGS = new Set([
  '-p',
  '-P',
  '--password',
  '--key-password',
  '--keystore-password',
]);

function redactCommandParts(command, args) {
  const out = [command];
  for (let i = 0; i < args.length; i += 1) {
    const cur = String(args[i]);
    const prev = i > 0 ? String(args[i - 1]) : '';
    if (REDACT_VALUE_FLAGS.has(prev)) {
      out.push('[REDACTED]');
    } else if (/^--(password|key-password|keystore-password)=/i.test(cur)) {
      out.push(`${cur.split('=')[0]}=[REDACTED]`);
    } else {
      out.push(cur);
    }
  }
  return out;
}

export function resolveTauriCliInvocation(appRoot = APP_ROOT) {
  const jsEntry = join(appRoot, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
  if (existsSync(jsEntry)) {
    return { command: process.execPath, prefixArgs: [jsEntry] };
  }
  const binName = process.platform === 'win32' ? 'tauri.cmd' : 'tauri';
  return { command: join(appRoot, 'node_modules', '.bin', binName), prefixArgs: [] };
}

export function runCommand(
  command,
  args = [],
  {
    cwd = REPO_ROOT,
    env = process.env,
    dryRun = false,
    capture = false,
    allowFailure = false,
    shell = false,
    title = '',
    timeoutMs,
  } = {},
) {
  const rendered = redactCommandParts(command, args)
    .map((part) => (/[\s"'$&|<>]/.test(part) ? JSON.stringify(part) : part))
    .join(' ');
  const label = title || rendered;

  if (dryRun) {
    process.stdout.write(`[dry-run] (cwd=${cwd}) ${rendered}\n`);
    return { status: 0, stdout: '', stderr: '', durationMs: 0, dryRun: true };
  }

  const started = performance.now();
  if (title) beginGroup(title);
  try {
    const useShell =
      shell || (process.platform === 'win32' && /\.(cmd|bat)$/i.test(command));
    const result = spawnSync(command, args, {
      cwd,
      env,
      encoding: 'utf8',
      stdio: capture ? ['ignore', 'pipe', 'pipe'] : 'inherit',
      shell: useShell,
      timeout: timeoutMs,
      maxBuffer: 64 * 1024 * 1024,
    });
    const durationMs = performance.now() - started;
    if (result.error) {
      if (allowFailure) {
        return {
          status: 1,
          stdout: result.stdout ?? '',
          stderr: result.stderr ?? result.error.message,
          error: result.error,
          durationMs,
        };
      }
      throw new Error(
        `Failed to execute "${label}": ${result.error.message}`,
      );
    }
    const status = result.status ?? 1;
    if (status !== 0 && !allowFailure) {
      const detail = capture && result.stderr ? `\n${result.stderr.trim()}` : '';
      throw new Error(
        `Command failed with exit code ${status} after ${formatDuration(durationMs)}: ${rendered}${detail}`,
      );
    }
    return {
      status,
      stdout: result.stdout ?? '',
      stderr: result.stderr ?? '',
      durationMs,
    };
  } finally {
    if (title) endGroup();
  }
}

export function gitSha(cwd = REPO_ROOT) {
  const res = runCommand('git', ['rev-parse', 'HEAD'], {
    cwd,
    capture: true,
    allowFailure: true,
  });
  return res.status === 0 ? res.stdout.trim() : '';
}

export function gitBranch(cwd = REPO_ROOT) {
  if (process.env.GITHUB_HEAD_REF) return process.env.GITHUB_HEAD_REF;
  if (process.env.GITHUB_REF_NAME && !process.env.GITHUB_REF?.startsWith('refs/tags/')) {
    return process.env.GITHUB_REF_NAME;
  }
  const res = runCommand('git', ['rev-parse', '--abbrev-ref', 'HEAD'], {
    cwd,
    capture: true,
    allowFailure: true,
  });
  return res.status === 0 ? res.stdout.trim() : '';
}

export function resolveRepository(env = process.env) {
  if (env.GITHUB_REPOSITORY && /^[\w.-]+\/[\w.-]+$/.test(env.GITHUB_REPOSITORY)) {
    return env.GITHUB_REPOSITORY;
  }
  const remote = runCommand('git', ['remote', 'get-url', 'origin'], {
    capture: true,
    allowFailure: true,
  });
  if (remote.status === 0) {
    const match = /github\.com[:/]([\w.-]+\/[\w.-]+?)(?:\.git)?$/i.exec(
      remote.stdout.trim(),
    );
    if (match) return match[1];
  }
  return DEFAULT_GITHUB_REPO;
}

export function ensureScratchDir(prefix = 'openless-build-') {
  const base = process.env.RUNNER_TEMP || os.tmpdir();
  const dir = join(
    base,
    `${prefix}${process.pid}-${Date.now().toString(36)}`,
  );
  mkdirSync(dir, { recursive: true });
  return dir;
}

export function commandExists(name, env = process.env) {
  const probe =
    process.platform === 'win32'
      ? spawnSync('where.exe', [name], { stdio: 'ignore', env })
      : spawnSync('sh', ['-c', 'command -v "$1" >/dev/null 2>&1', '--', name], {
          stdio: 'ignore',
          env,
        });
  return !probe.error && probe.status === 0;
}

export function resolvePythonCommand(env = process.env) {
  if (env.PYTHON?.trim() && existsSync(env.PYTHON.trim())) {
    return { command: env.PYTHON.trim(), prefixArgs: [] };
  }
  const candidates =
    process.platform === 'win32'
      ? [
          { command: 'python', prefixArgs: [] },
          { command: 'py', prefixArgs: ['-3'] },
          { command: 'python3', prefixArgs: [] },
        ]
      : [
          { command: 'python3', prefixArgs: [] },
          { command: 'python', prefixArgs: [] },
        ];
  for (const candidate of candidates) {
    const probe = spawnSync(
      candidate.command,
      [...candidate.prefixArgs, '--version'],
      { stdio: 'ignore', env },
    );
    if (!probe.error && probe.status === 0) {
      return candidate;
    }
  }
  throw new Error('Python 3 interpreter not found on PATH.');
}
