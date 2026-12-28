import {
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  renameSync,
  rmSync,
  statSync,
} from 'node:fs';
import { basename, join, relative, resolve } from 'node:path';
import { IOS_ROOT, REPO_ROOT } from './context.mjs';
import { desktopLayout, linuxPackageLayout, resolveMacosProductName } from './platforms/desktop.mjs';
import { parseVersion } from './version.mjs';

export const DEFAULT_ARTIFACTS_DIR = join(REPO_ROOT, 'artifacts');

const PLATFORM_NAMES = ['macos', 'windows', 'linux', 'ios'];
const KNOWN_PLATFORMS = new Set([...PLATFORM_NAMES, 'manifests', 'release', 'all', 'capsule']);
const MANAGED_FOLDERS = [...PLATFORM_NAMES, 'manifests', 'release', '_other'];

export function artifactsRoot(root = DEFAULT_ARTIFACTS_DIR) {
  return resolve(root);
}

export function platformArtifactDir(platform, root = DEFAULT_ARTIFACTS_DIR) {
  return join(artifactsRoot(root), normalizePlatform(platform));
}

export function normalizePlatform(platform) {
  const value = String(platform ?? '').toLowerCase();
  if (value === 'darwin' || value === 'mac' || value === 'macos-aarch64' || value === 'macos-x86_64' || value === 'macos-arm64') {
    return 'macos';
  }
  if (value === 'win' || value === 'win32') return 'windows';
  if (value === 'ios-simulator') return 'ios';
  return value;
}

export function ensureArtifactDir(platform, root = DEFAULT_ARTIFACTS_DIR) {
  const dir = platformArtifactDir(platform, root);
  mkdirSync(dir, { recursive: true });
  return dir;
}

export function clearArtifactDir(platform, root = DEFAULT_ARTIFACTS_DIR) {
  const dir = platformArtifactDir(platform, root);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  return dir;
}

function copyPath(source, destination) {
  mkdirSync(join(destination, '..'), { recursive: true });
  cpSync(source, destination, { recursive: true, force: true, dereference: true });
}

function resolveTargetPath(raw, source) {
  const target = typeof raw === 'string' ? '' : raw?.target || '';
  if (!target) return basename(source);
  if (target.endsWith('/') || target.endsWith('\\')) return `${target}${basename(source)}`;
  return target;
}

/**
 * Copy resolved output files into `artifacts/<platform>`.
 *
 * Entries are either a source path string or `{ source, target }`. A target
 * ending in `/` receives the file's basename, so `provenance/` becomes
 * `artifacts/windows/provenance/<file>`.
 */
export function copyIntoArtifactDir(platform, sources, root = DEFAULT_ARTIFACTS_DIR) {
  const dir = ensureArtifactDir(platform, root);
  for (const raw of sources) {
    const source = typeof raw === 'string' ? raw : raw?.source;
    if (!source || !existsSync(source)) continue;
    const destination = join(dir, resolveTargetPath(raw, source));
    mkdirSync(join(destination, '..'), { recursive: true });
    rmSync(destination, { recursive: true, force: true });
    copyPath(source, destination);
  }
  return dir;
}

function classifyArtifactName(name = '') {
  const lower = String(name).toLowerCase();
  if (lower.includes('promot')) return { kind: 'container' };
  if (lower.includes('macos') || lower.includes('darwin') || lower.includes('dmg')) return { kind: 'platform', platform: 'macos' };
  if (lower.includes('windows') || lower.includes('win')) return { kind: 'platform', platform: 'windows' };
  if (lower.includes('linux') || lower.includes('deb') || lower.includes('rpm')) return { kind: 'platform', platform: 'linux' };
  if (lower.includes('ios') || lower.includes('ipa')) return { kind: 'platform', platform: 'ios' };
  if (lower.includes('manifest')) return { kind: 'platform', platform: 'manifests' };
  if (lower.includes('release')) return { kind: 'container' };
  return { kind: 'unknown' };
}

export function inferPlatformFromFilename(name = '') {
  const lower = String(name).toLowerCase();
  if (
    lower.endsWith('.dmg') ||
    lower.endsWith('.dmg.sig') ||
    lower.endsWith('.app.tar.gz') ||
    lower.endsWith('.app.tar.gz.sig')
  ) {
    return 'macos';
  }
  if (
    lower.endsWith('-setup.exe') ||
    lower.endsWith('-setup.exe.sig') ||
    lower.endsWith('.msi') ||
    lower.endsWith('.msi.sig') ||
    lower.endsWith('.pdb') ||
    lower === 'openless.exe'
  ) {
    return 'windows';
  }
  if (
    lower.endsWith('.deb') ||
    lower.endsWith('.rpm') ||
    lower.startsWith('sha256sums-linux')
  ) {
    return 'linux';
  }
  if (lower.endsWith('.ipa') || lower.endsWith('.ipa.sha256')) return 'ios';
  return '';
}

/**
 * Reorganize `gh run download` output into one folder per platform.
 *
 * GitHub creates one directory per artifact name (`openless-macos-aarch64/`,
 * `linux-deb-verified/`, ...). Directory and file names are classified into
 * `artifacts/<platform>` (plus `manifests/` and `release/` for non-platform
 * release metadata). Nested files are flattened so local and cloud artifact
 * folders have the same layout.
 *
 * When `defaultPlatform` is set (single-platform cloud builds), files whose
 * names do not reveal a platform are assigned to it instead of `_other`.
 */
export function organizeDownloadedArtifacts(
  stagingDir,
  destinationRoot = DEFAULT_ARTIFACTS_DIR,
  { defaultPlatform = '', clean = false } = {},
) {
  const source = resolve(stagingDir);
  const root = artifactsRoot(destinationRoot);
  if (!existsSync(source)) return { moved: 0, platforms: [], files: [] };

  if (clean) {
    for (const folder of MANAGED_FOLDERS) {
      rmSync(join(root, folder), { recursive: true, force: true });
    }
  }

  const platforms = new Set();
  const files = [];
  let moved = 0;
  const fallback = normalizePlatform(defaultPlatform) || '';

  const moveFile = (file, platform) => {
    const targetPlatform =
      normalizePlatform(platform) ||
      fallback ||
      inferPlatformFromFilename(basename(file)) ||
      '_other';
    const targetDir = join(root, targetPlatform);
    const target = join(targetDir, basename(file));
    mkdirSync(targetDir, { recursive: true });
    if (existsSync(target)) rmSync(target, { recursive: true, force: true });
    try {
      renameSync(file, target);
    } catch {
      cpSync(file, target, { force: true });
      rmSync(file, { force: true });
    }
    moved += 1;
    files.push(target);
    if (KNOWN_PLATFORMS.has(targetPlatform)) platforms.add(targetPlatform);
  };

  const walkFiles = (dir, platform) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) {
        walkFiles(full, platform);
      } else if (entry.isFile()) {
        moveFile(full, platform);
      }
    }
  };

  const walkContainer = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isFile()) {
        moveFile(full, fallback);
        continue;
      }
      const classified = classifyArtifactName(entry.name);
      if (classified.kind === 'platform') {
        walkFiles(full, classified.platform);
      } else if (classified.kind === 'container') {
        walkContainer(full);
      } else {
        walkFiles(full, fallback);
      }
    }
  };

  for (const entry of readdirSync(source, { withFileTypes: true })) {
    const full = join(source, entry.name);
    if (entry.isFile()) {
      moveFile(full, fallback);
      continue;
    }
    const classified = classifyArtifactName(entry.name);
    if (classified.kind === 'platform') {
      walkFiles(full, classified.platform);
    } else if (classified.kind === 'container') {
      walkContainer(full);
    } else {
      walkFiles(full, fallback);
    }
  }
  return { moved, platforms: [...platforms].sort(), files };
}

function expandGlob(pattern) {
  const normalized = pattern.replaceAll('\\', '/');
  const star = normalized.indexOf('*');
  if (star === -1) return existsSync(pattern) ? [pattern] : [];
  const directory = normalized.slice(0, normalized.lastIndexOf('/', star));
  const suffix = normalized.slice(star + 1);
  if (!directory || !existsSync(directory)) return [];
  return readdirSync(directory)
    .filter((name) => name.endsWith(suffix))
    .sort()
    .map((name) => join(directory, name));
}

function outputEntry(pattern, target = '') {
  return { pattern, target };
}

// Keep inventory globbing separate from the named files a build may sign, run or deliver.
export function windowsInstallerPaths({ releaseRoot, version, bundles = 'all' }) {
  const parsed = parseVersion(version);
  const kinds = new Set(bundles === 'all' ? ['nsis', 'msi'] : String(bundles).split(',').map(item => item.trim()));
  const installers = [];
  if (kinds.has('nsis')) {
    installers.push({ kind: 'nsis', path: join(releaseRoot, 'bundle', 'nsis', `OpenLess_${parsed.version}_x64-setup.exe`) });
  }
  if (kinds.has('msi') && parsed.msiSupported && parsed.channel !== 'beta') {
    installers.push({ kind: 'msi', path: join(releaseRoot, 'bundle', 'msi', `OpenLess_${parsed.version}_x64_en-US.msi`) });
  }
  if (!installers.length) throw new Error('No Windows installer selected for ' + version);
  return installers;
}

export function requireWindowsInstaller({ kind, path }) {
  const file = lstatSync(path, { throwIfNoEntry: false });
  if (!file?.isFile() || !file.size) {
    throw new Error(`Missing requested ${kind.toUpperCase()} installer: ${path}`);
  }
}

/**
 * Resolve local build outputs into `{ pattern, target }` entries.
 * `target` is the path relative to `artifacts/<platform>`; empty means the
 * basename. Directory entries are copied recursively to that target.
 */
export function platformOutputEntries(
  platform,
  { mode = 'debug', env = process.env, targetTriple = '', format = 'all', version = '', bundles = 'all' } = {},
) {
  const profile = mode === 'debug' ? 'debug' : 'release';
  const normalized = normalizePlatform(platform);
  if (normalized === 'macos') {
    const base = join(desktopLayout('macos', env).targetDir, profile);
    const appName = resolveMacosProductName(env);
    const app = outputEntry(join(base, 'bundle', 'macos', `${appName}.app`), `${appName}.app`);
    const arch = env.OPENLESS_TARGET_ARCH;
    if (version && arch) {
      // A reused target may contain official and personal builds for several releases.
      if (profile === 'debug') return [app];
      const dmg = `${appName}_${version}_${arch === 'x86_64' ? 'x64' : 'aarch64'}.dmg`;
      const selected = [app, outputEntry(join(base, 'bundle', 'dmg', dmg))];
      if (appName === 'OpenLess' && (env.OPENLESS_BUNDLE_ID || 'com.openless.app') === 'com.openless.app') {
        const archive = join(base, 'bundle', 'macos', `OpenLess_${arch}.app.tar.gz`);
        selected.push(outputEntry(archive), outputEntry(archive + '.sig'));
      }
      return selected;
    }
    return [
      outputEntry(join(base, 'bundle', 'dmg', '*.dmg')),
      outputEntry(join(base, 'bundle', 'dmg', '*.dmg.sig')),
      outputEntry(join(base, 'bundle', 'macos', '*.app.tar.gz')),
      outputEntry(join(base, 'bundle', 'macos', '*.app.tar.gz.sig')),
      app,
    ];
  }
  if (normalized === 'windows') {
    const resolvedTarget = desktopLayout('windows', env).targetDir;
    const base = join(resolvedTarget, targetTriple, profile);
    const installers = version
      ? windowsInstallerPaths({ releaseRoot: base, version, bundles }).flatMap(({ kind, path }) => [
          { ...outputEntry(path), installer: kind },
          outputEntry(path + '.sig'),
        ])
      : ['nsis/*.exe', 'msi/*.msi'].flatMap(name => {
          const pattern = join(base, 'bundle', name);
          return [outputEntry(pattern), outputEntry(pattern + '.sig')];
        });
    return [
      ...installers,
      outputEntry(join(base, 'bundle', 'provenance', '*.json'), 'provenance/'),
      outputEntry(join(base, 'openless.pdb')),
      outputEntry(join(base, 'openless.exe')),
      outputEntry(
        join(resolvedTarget, 'windows-ime-msvc', 'x64', 'Release', 'OpenLessIme.dll'),
        'ime/x64/OpenLessIme.dll',
      ),
      outputEntry(
        join(resolvedTarget, 'windows-ime-msvc', 'x86', 'Release', 'OpenLessIme.dll'),
        'ime/x86/OpenLessIme.dll',
      ),
    ];
  }
  if (normalized === 'linux') {
    const { outputDir } = linuxPackageLayout(env);
    const binary = outputEntry(join(desktopLayout('linux', env).targetDir, profile, 'openless'), 'bin/openless');
    if (format === 'none') return [binary];
    const formats = format === 'all' ? ['deb', 'rpm'] : [format];
    return [
      ...formats.map((ext) => outputEntry(join(outputDir, `*.${ext}`))),
      outputEntry(join(outputDir, 'SHA256SUMS')),
      outputEntry(join(outputDir, 'SHA256SUMS-linux')),
      outputEntry(join(outputDir, 'direct-download', '*'), 'direct-download/'),
      ...(format === 'rpm' ? [] : [binary]),
    ];
  }
  if (normalized === 'ios') {
    return [
      outputEntry(join(IOS_ROOT, '.build', 'artifacts', '*.ipa')),
      outputEntry(join(IOS_ROOT, '.build', 'artifacts', 'SHA256SUMS')),
    ];
  }
  return [];
}

export function platformOutputPaths(platform, options = {}) {
  return platformOutputEntries(platform, options).map((entry) => entry.pattern);
}

export function existingPlatformOutputs(platform, { mode = 'debug', sourceDir = '', requireInstallers = false, ...options } = {}) {
  const entries = platformOutputEntries(platform, { mode, ...options });
  const resolved = [];
  const seen = new Set();
  for (const entry of entries) {
    const pattern = sourceDir ? join(sourceDir, basename(entry.pattern)) : entry.pattern;
    if (requireInstallers && entry.installer) {
      requireWindowsInstaller({ kind: entry.installer, path: pattern });
    }
    for (const source of expandGlob(pattern)) {
      if (seen.has(source)) continue;
      seen.add(source);
      let target = entry.target;
      if (target.endsWith('/')) target = `${target}${basename(source)}`;
      if (!target && existsSync(source) && statSync(source).isDirectory()) {
        target = basename(source);
      }
      resolved.push({ source, target: target || basename(source) });
    }
  }
  return resolved;
}

export function stageExistingPlatformOutputs(
  platform,
  { mode = 'debug', root = DEFAULT_ARTIFACTS_DIR, clean = false, sourceDir = '', ...options } = {},
) {
  const normalized = normalizePlatform(platform);
  if (clean) clearArtifactDir(normalized, root);
  const sources = existingPlatformOutputs(normalized, { mode, sourceDir, ...options, requireInstallers: true });
  if (sources.length === 0) return null;
  return copyIntoArtifactDir(normalized, sources, root);
}

/** Copy iOS build output from a custom `--output-dir` into artifacts/ios. */
export function stageDirectoryIntoPlatform(platform, sourceDir, { root = DEFAULT_ARTIFACTS_DIR, clean = false } = {}) {
  const normalized = normalizePlatform(platform);
  if (!sourceDir || !existsSync(sourceDir)) return null;
  if (clean) clearArtifactDir(normalized, root);
  const dir = ensureArtifactDir(normalized, root);
  for (const entry of readdirSync(sourceDir)) {
    const source = join(sourceDir, entry);
    const target = join(dir, entry);
    if (existsSync(target)) rmSync(target, { recursive: true, force: true });
    copyPath(source, target);
  }
  return dir;
}

/** List relative file paths in an artifact folder for reporting/tests. */
export function listArtifactFiles(root = DEFAULT_ARTIFACTS_DIR) {
  const base = artifactsRoot(root);
  if (!existsSync(base)) return [];
  const files = [];
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile()) files.push(relative(base, full).split('\\').join('/'));
    }
  };
  walk(base);
  return files.sort();
}
