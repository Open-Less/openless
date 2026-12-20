import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { REPO_ROOT } from './context.mjs';

const SEMVER_RE =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/;

const MOBILE_HOST_SPECS = [
  { id: 'app', relDir: ['openless-all', 'app', 'src-tauri'], crateName: 'openless' },
];

const DESKTOP_PACKAGES = [
  ['','openless-desktop'],
  ['linux/','openless-linux-desktop'],
  ['ui/','openless-ui'],
];

function desktopVersions(repoRoot, version) {
  const files = new Map();
  const root = join(repoRoot, 'openless-all/desktop');
  // Some release tools work with a mobile-only checkout.
  if (!existsSync(root)) return files;
  for (const [subdirectory, crate] of DESKTOP_PACKAGES) {
    const manifest = join(root, subdirectory, 'Cargo.toml');
    const toml = readFileSync(manifest, 'utf8');
    files.set(manifest, { source: toml, expected: replaceCargoTomlPackageVersion(toml, version) });
    if (subdirectory === 'ui/') continue;
    const lockfile = join(root, subdirectory, 'Cargo.lock');
    const source = readFileSync(lockfile, 'utf8');
    const host = replaceCargoLockPackageVersion(source, crate, version);
    files.set(lockfile, { source, expected: replaceCargoLockPackageVersion(host, 'openless-ui', version) });
  }
  return files;
}

export function versionPaths(repoRoot = REPO_ROOT) {
  const allRoot = join(repoRoot, 'openless-all');
  const appRoot = join(allRoot, 'app');
  const hosts = Object.fromEntries(
    MOBILE_HOST_SPECS.map((spec) => {
      const dir = join(repoRoot, ...spec.relDir);
      return [
        spec.id,
        {
          id: spec.id,
          crateName: spec.crateName,
          labelPrefix: spec.relDir.join('/'),
          tauriConf: join(dir, 'tauri.conf.json'),
          cargoToml: join(dir, 'Cargo.toml'),
          cargoLock: join(dir, 'Cargo.lock'),
        },
      ];
    }),
  );

  return {
    versionFile: join(repoRoot, 'VERSION'),
    packageJson: join(appRoot, 'package.json'),
    packageLock: join(appRoot, 'package-lock.json'),
    tauriConf: hosts.app.tauriConf,
    cargoToml: hosts.app.cargoToml,
    cargoLock: hosts.app.cargoLock,
    hosts,
    packageRevision: join(allRoot, 'linux', 'host', 'package-revision'),
    iosVersionXcconfig: join(allRoot, 'ios', 'Config', 'Version.xcconfig'),
  };
}

export function parseVersion(raw) {
  const version = String(raw ?? '').trim();
  const match = SEMVER_RE.exec(version);
  if (!match) {
    throw new Error(
      `Invalid SemVer version "${version}". Expected X.Y.Z, X.Y.Z-Beta.N, or X.Y.Z+build.YYYYMMDD.`,
    );
  }
  const [, majorRaw, minorRaw, patchRaw, prerelease = '', buildMetadata = ''] = match;
  if (prerelease) {
    for (const ident of prerelease.split('.')) {
      if (/^\d+$/.test(ident) && /^0\d+$/.test(ident)) {
        throw new Error(
          `Invalid SemVer prerelease "${prerelease}" in "${version}": numeric identifiers must not have leading zeros.`,
        );
      }
    }
  }
  const major = Number(majorRaw);
  const minor = Number(minorRaw);
  const patch = Number(patchRaw);
  if (major > 255 || minor > 255 || patch > 65535) {
    throw new Error(
      `Version components (${major}.${minor}.${patch}) exceed Windows MSI ProductVersion limits (255.255.65535).`,
    );
  }
  const baseVersion = `${major}.${minor}.${patch}`;
  const releaseCore = prerelease ? `${baseVersion}-${prerelease}` : baseVersion;
  const isPrerelease = Boolean(prerelease);
  const channel = isPrerelease ? 'beta' : 'stable';
  const msiSupported = !prerelease || /^[0-9.]+$/.test(prerelease);
  const wixVersion = `${major}.${minor}.${patch}.0`;
  const releaseTag = `v${releaseCore}-tauri`;

  return {
    version,
    major,
    minor,
    patch,
    prerelease,
    buildMetadata,
    baseVersion,
    releaseCore,
    isPrerelease,
    channel,
    msiSupported,
    wixVersion,
    releaseTag,
  };
}

export function parseReleaseTag(rawTag) {
  const tag = String(rawTag ?? '').trim();
  const match = /^v(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)-tauri$/.exec(tag);
  if (!match) {
    throw new Error(
      `Invalid Tauri release tag "${tag}". Expected v<X.Y.Z>-tauri or v<X.Y.Z>-Beta.<N>-tauri.`,
    );
  }
  const parsed = parseVersion(match[1]);
  return {
    tag,
    ...parsed,
  };
}

export function readPackageRevision(repoRoot = REPO_ROOT) {
  const { packageRevision } = versionPaths(repoRoot);
  if (!existsSync(packageRevision)) return '1';
  const rev = readFileSync(packageRevision, 'utf8').trim();
  if (!/^[1-9][0-9]*$/.test(rev)) {
    throw new Error(`Invalid package revision "${rev}" in ${packageRevision}`);
  }
  return rev;
}

function escapeRegExp(value) {
  return String(value).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function readHostVersions(host) {
  const tauri = JSON.parse(readFileSync(host.tauriConf, 'utf8'));
  const cargoToml = readFileSync(host.cargoToml, 'utf8').replace(/\r\n/g, '\n');
  const cargoLock = readFileSync(host.cargoLock, 'utf8').replace(/\r\n/g, '\n');

  const cargoPkgMatch = /\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m.exec(cargoToml);
  const cargoLockPattern = new RegExp(
    `\\[\\[package\\]\\]\\nname = "${escapeRegExp(host.crateName)}"\\nversion = "([^"]+)"`,
  );
  const cargoLockMatch = cargoLockPattern.exec(cargoLock);

  return {
    tauriConf: tauri.version,
    cargoToml: cargoPkgMatch?.[1] ?? null,
    cargoLock: cargoLockMatch?.[1] ?? null,
  };
}

export function readAllVersions(repoRoot = REPO_ROOT) {
  const paths = versionPaths(repoRoot);
  const pkg = JSON.parse(readFileSync(paths.packageJson, 'utf8'));
  const lock = JSON.parse(readFileSync(paths.packageLock, 'utf8'));
  const hosts = {
    app: readHostVersions(paths.hosts.app),
  };

  const versionFileValue = existsSync(paths.versionFile)
    ? readFileSync(paths.versionFile, 'utf8').trim()
    : null;

  let iosMarketing = null;
  let iosBuild = null;
  if (existsSync(paths.iosVersionXcconfig)) {
    const xcconfig = readFileSync(paths.iosVersionXcconfig, 'utf8');
    iosMarketing = /^MARKETING_VERSION\s*=\s*(.+)$/m.exec(xcconfig)?.[1]?.trim() ?? null;
    iosBuild = /^CURRENT_PROJECT_VERSION\s*=\s*(.+)$/m.exec(xcconfig)?.[1]?.trim() ?? null;
  }

  return {
    versionFile: versionFileValue,
    packageJson: pkg.version,
    packageLockRoot: lock.version,
    packageLockNested: lock.packages?.['']?.version ?? null,
    tauriConf: hosts.app.tauriConf,
    cargoToml: hosts.app.cargoToml,
    cargoLock: hosts.app.cargoLock,
    hosts,
    packageRevision: readPackageRevision(repoRoot),
    iosMarketing,
    iosBuild,
  };
}

export function checkVersionConsistency({
  repoRoot = REPO_ROOT,
  expectedVersion,
  releaseTag,
} = {}) {
  const paths = versionPaths(repoRoot);
  const state = readAllVersions(repoRoot);
  const canonical = expectedVersion ?? state.versionFile;
  if (!canonical) {
    return {
      ok: false,
      version: '',
      parsed: null,
      state,
      mismatches: ['VERSION: missing canonical root VERSION file'],
    };
  }
  const parsed = parseVersion(canonical);

  const targets = {
    VERSION: state.versionFile,
    'openless-all/app/package.json': state.packageJson,
    'openless-all/app/package-lock.json (root)': state.packageLockRoot,
    'openless-all/app/package-lock.json (packages[""])': state.packageLockNested,
  };
  for (const spec of MOBILE_HOST_SPECS) {
    const host = paths.hosts[spec.id];
    const hostState = state.hosts[spec.id];
    targets[`${host.labelPrefix}/tauri.conf.json`] = hostState.tauriConf;
    targets[`${host.labelPrefix}/Cargo.toml`] = hostState.cargoToml;
    targets[`${host.labelPrefix}/Cargo.lock (${spec.crateName})`] = hostState.cargoLock;
  }

  const mismatches = [];
  for (const [path, file] of desktopVersions(repoRoot, parsed.version)) {
    if (file.source !== file.expected) mismatches.push(`${path}: expected desktop version ${parsed.version}`);
  }
  for (const [label, actual] of Object.entries(targets)) {
    if (actual !== parsed.version) {
      mismatches.push(`${label}: expected "${parsed.version}", got "${actual}"`);
    }
  }

  if (releaseTag) {
    const tagInfo = parseReleaseTag(releaseTag);
    if (parsed.releaseCore !== tagInfo.releaseCore) {
      mismatches.push(
        `release tag "${releaseTag}" (${tagInfo.releaseCore}) does not match app version "${parsed.version}" (${parsed.releaseCore})`,
      );
    }
  }

  return {
    ok: mismatches.length === 0,
    version: parsed.version,
    parsed,
    state,
    mismatches,
  };
}

function replaceJsonTopLevelVersion(rawText, newVersion) {
  const eol = rawText.includes('\r\n') ? '\r\n' : '\n';
  const data = JSON.parse(rawText);
  data.version = newVersion;
  return `${JSON.stringify(data, null, 2).replace(/\n/g, eol)}${eol}`;
}

function replacePackageLockVersion(rawText, newVersion) {
  const eol = rawText.includes('\r\n') ? '\r\n' : '\n';
  const data = JSON.parse(rawText);
  data.version = newVersion;
  if (data.packages && typeof data.packages[''] === 'object' && data.packages[''] !== null) {
    data.packages[''].version = newVersion;
  }
  return `${JSON.stringify(data, null, 2).replace(/\n/g, eol)}${eol}`;
}

function replaceCargoTomlPackageVersion(rawText, newVersion) {
  const eol = rawText.includes('\r\n') ? '\r\n' : '\n';
  const lines = rawText.replace(/\r\n/g, '\n').split('\n');
  let inPackage = false;
  let replaced = false;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^\[([^\]]+)\]\s*$/.test(line)) {
      inPackage = line.trim() === '[package]';
      continue;
    }
    if (inPackage && !replaced && /^version\s*=\s*"[^"]+"\s*$/.test(line)) {
      lines[i] = `version = "${newVersion}"`;
      replaced = true;
    }
  }
  if (!replaced) {
    throw new Error('Failed to locate [package] version in Cargo.toml');
  }
  return lines.join(eol);
}

function replaceCargoLockPackageVersion(rawText, crateName, newVersion) {
  const eol = rawText.includes('\r\n') ? '\r\n' : '\n';
  const normalized = rawText.replace(/\r\n/g, '\n');
  const pattern = new RegExp(
    `(\\[\\[package\\]\\]\\nname = "${escapeRegExp(crateName)}"\\nversion = )"([^"]+)"`,
  );
  if (!pattern.test(normalized)) {
    throw new Error(`Failed to locate [[package]] name = "${crateName}" in Cargo.lock`);
  }
  return normalized.replace(pattern, `$1"${newVersion}"`).replace(/\n/g, eol);
}

export function syncVersion({
  repoRoot = REPO_ROOT,
  newVersion,
  syncIos = false,
  iosBuildNumber,
  revision,
  bumpRevision = false,
} = {}) {
  const paths = versionPaths(repoRoot);
  const targetRaw =
    newVersion ??
    (existsSync(paths.versionFile)
      ? readFileSync(paths.versionFile, 'utf8').trim()
      : JSON.parse(readFileSync(paths.packageJson, 'utf8')).version);
  const parsed = parseVersion(targetRaw);

  let nextRevisionText = null;
  if (revision !== undefined || bumpRevision) {
    if (revision !== undefined && !/^[1-9]\d*$/.test(String(revision).trim())) {
      throw new Error(`Invalid package revision: ${revision}`);
    }
    const currentRev = Number(readPackageRevision(repoRoot));
    const nextRev = revision !== undefined ? Number(String(revision).trim()) : currentRev + 1;
    if (!Number.isSafeInteger(nextRev) || nextRev < 1) {
      throw new Error(`Invalid package revision: ${revision}`);
    }
    nextRevisionText = `${nextRev}\n`;
  }

  let nextIosText = null;
  if (syncIos) {
    if (!existsSync(paths.iosVersionXcconfig)) {
      throw new Error(`Missing iOS version config: ${paths.iosVersionXcconfig}`);
    }
    const currentText = readFileSync(paths.iosVersionXcconfig, 'utf8');
    nextIosText = currentText.replace(
      /^MARKETING_VERSION\s*=\s*.+$/m,
      `MARKETING_VERSION = ${parsed.baseVersion}`,
    );
    if (iosBuildNumber !== undefined) {
      if (!/^[1-9]\d*$/.test(String(iosBuildNumber).trim())) {
        throw new Error(`Invalid iOS build number: ${iosBuildNumber}`);
      }
      nextIosText = nextIosText.replace(
        /^CURRENT_PROJECT_VERSION\s*=\s*.+$/m,
        `CURRENT_PROJECT_VERSION = ${String(iosBuildNumber).trim()}`,
      );
    }
  }

  const nextPackageJson = replaceJsonTopLevelVersion(
    readFileSync(paths.packageJson, 'utf8'),
    parsed.version,
  );
  const nextPackageLock = replacePackageLockVersion(
    readFileSync(paths.packageLock, 'utf8'),
    parsed.version,
  );
  const desktopUpdates = desktopVersions(repoRoot, parsed.version);
  const hostUpdates = MOBILE_HOST_SPECS.map((spec) => {
    const host = paths.hosts[spec.id];
    return {
      host,
      nextTauriConf: replaceJsonTopLevelVersion(
        readFileSync(host.tauriConf, 'utf8'),
        parsed.version,
      ),
      nextCargoToml: replaceCargoTomlPackageVersion(
        readFileSync(host.cargoToml, 'utf8'),
        parsed.version,
      ),
      nextCargoLock: replaceCargoLockPackageVersion(
        readFileSync(host.cargoLock, 'utf8'),
        spec.crateName,
        parsed.version,
      ),
    };
  });

  writeFileSync(paths.versionFile, `${parsed.version}\n`, 'utf8');
  writeFileSync(paths.packageJson, nextPackageJson, 'utf8');
  writeFileSync(paths.packageLock, nextPackageLock, 'utf8');
  for (const [path, file] of desktopUpdates) {
    if (file.source !== file.expected) writeFileSync(path, file.expected, 'utf8');
  }
  for (const update of hostUpdates) {
    writeFileSync(update.host.tauriConf, update.nextTauriConf, 'utf8');
    writeFileSync(update.host.cargoToml, update.nextCargoToml, 'utf8');
    writeFileSync(update.host.cargoLock, update.nextCargoLock, 'utf8');
  }
  if (nextRevisionText !== null) {
    writeFileSync(paths.packageRevision, nextRevisionText, 'utf8');
  }
  if (nextIosText !== null) {
    writeFileSync(paths.iosVersionXcconfig, nextIosText, 'utf8');
  }

  const verification = checkVersionConsistency({
    repoRoot,
    expectedVersion: parsed.version,
  });
  if (!verification.ok) {
    throw new Error(
      `Version sync post-check failed:\n  - ${verification.mismatches.join('\n  - ')}`,
    );
  }
  return verification;
}

/** Compute a deterministic SHA-256 of npm dependencies in package-lock.json, ignoring the root app version. */
export function computeNpmDependencyHash(repoRoot = REPO_ROOT, packageLock = versionPaths(repoRoot).packageLock) {
  const lock = JSON.parse(readFileSync(packageLock, 'utf8'));
  const normalized = {
    lockfileVersion: lock.lockfileVersion,
    packages: Object.fromEntries(
      Object.entries(lock.packages ?? {}).map(([key, val]) => {
        if (key === '' && val && typeof val === 'object') {
          const rootCopy = { ...val };
          delete rootCopy.version;
          return [key, rootCopy];
        }
        return [key, val];
      }),
    ),
  };
  return createHash('sha256').update(JSON.stringify(normalized)).digest('hex');
}
