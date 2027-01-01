import { createHash } from 'node:crypto';
import {
  closeSync,
  constants,
  copyFileSync,
  existsSync,
  mkdirSync,
  openSync,
  readdirSync,
  readSync,
  readFileSync,
  statSync,
  unlinkSync,
  writeFileSync,
} from 'node:fs';
import { basename, join, resolve } from 'node:path';
import {
  DEFAULT_CDN_BASE_URL,
  DESKTOP_ROOT,
} from '../context.mjs';
import { parseReleaseTag, readVersionState } from '../version.mjs';

export const SIGNATURE_INDEX_NAME = 'updater-signatures.json';
export const SHA256SUMS_NAME = 'SHA256SUMS';

export const ANDROID_ABI_TO_ARCH = {
  'arm64-v8a': 'aarch64',
  'armeabi-v7a': 'armv7',
  x86: 'i686',
  x86_64: 'x86_64',
};

export function sha256Buffer(buf) {
  return createHash('sha256').update(buf).digest('hex');
}

export function sha256File(filePath) {
  const hash = createHash('sha256');
  const chunk = Buffer.allocUnsafe(1024 * 1024);
  const fd = openSync(filePath, 'r');
  try {
    let bytes;
    while ((bytes = readSync(fd, chunk)) > 0) hash.update(chunk.subarray(0, bytes));
    return hash.digest('hex');
  } finally {
    closeSync(fd);
  }
}

export function decodeMinisignCommentVersion(signatureB64) {
  const raw = Buffer.from(signatureB64.trim(), 'base64').toString('utf8');
  const trustedLine = raw
    .split(/\r?\n/)
    .find((line) => line.startsWith('trusted comment: '));
  if (!trustedLine) return {};
  const comment = trustedLine.slice('trusted comment: '.length);
  const fields = {};
  for (const part of comment.split('\t')) {
    const idx = part.indexOf(':');
    if (idx > 0) {
      fields[part.slice(0, idx)] = part.slice(idx + 1);
    }
  }
  return fields;
}

function defaultBundleDirForTarget(target) {
  if (target === 'darwin' || target === 'windows') {
    return join(DESKTOP_ROOT, 'target', 'release', 'bundle');
  }
  return '';
}

export function writeUpdaterManifest({
  target,
  arch,
  bundleDir,
  outputDir,
  version = readVersionState().version,
  channel = 'stable',
  releaseTag = '',
  cdnBaseUrl = DEFAULT_CDN_BASE_URL,
  pubDate = new Date().toISOString(),
} = {}) {
  const normalizedChannel = channel.toLowerCase();
  if (!['stable', 'beta'].includes(normalizedChannel)) {
    throw new Error(`Invalid updater channel "${channel}" (expected stable or beta).`);
  }
  if (normalizedChannel === 'beta' && !releaseTag) {
    throw new Error('releaseTag is required when generating beta updater manifests.');
  }
  if (!target || !arch) {
    throw new Error('target and arch are required for writeUpdaterManifest.');
  }
  const resolvedBundleDir = bundleDir || defaultBundleDirForTarget(target);
  if (!resolvedBundleDir) {
    throw new Error(
      `bundleDir is required when generating updater manifests for target "${target}".`,
    );
  }
  const resolvedOutputDir = outputDir || resolvedBundleDir;

  let artifactPath = null;
  if (target === 'android') {
    const abiEntry = Object.entries(ANDROID_ABI_TO_ARCH).find(([, a]) => a === arch);
    if (!abiEntry) throw new Error(`Unsupported Android updater arch: ${arch}`);
    const [abi] = abiEntry;
    const exact = join(resolvedBundleDir, `OpenLess_${version}_${abi}.apk`);
    if (existsSync(exact)) {
      artifactPath = exact;
    } else if (existsSync(resolvedBundleDir)) {
      const match = readdirSync(resolvedBundleDir)
        .filter((name) => name.endsWith(`_${abi}.apk`) && !name.startsWith('OpenLess_android_'))
        .sort()[0];
      if (match) artifactPath = join(resolvedBundleDir, match);
    }
  } else if (target === 'darwin') {
    for (const rel of [`macos/OpenLess_${arch}.app.tar.gz`, `OpenLess_${arch}.app.tar.gz`, 'macos/OpenLess.app.tar.gz']) {
      const p = join(resolvedBundleDir, rel);
      if (existsSync(p)) {
        artifactPath = p;
        break;
      }
    }
  } else if (target === 'windows') {
    for (const sub of ['nsis', '.']) {
      const dir = sub === '.' ? resolvedBundleDir : join(resolvedBundleDir, sub);
      if (!existsSync(dir)) continue;
      const match = readdirSync(dir)
        .filter((n) => n.endsWith('_x64-setup.exe') && !n.startsWith('OpenLess_windows_'))
        .sort()[0];
      if (match) {
        artifactPath = join(dir, match);
        break;
      }
    }
  }

  if (!artifactPath || !existsSync(artifactPath)) {
    throw new Error(`Updater payload not found for ${target}/${arch} in ${resolvedBundleDir}`);
  }
  const sigPath = `${artifactPath}.sig`;
  if (!existsSync(sigPath)) {
    throw new Error(`Missing detached updater signature: ${sigPath}`);
  }

  const assetName = basename(artifactPath);
  const signature = readFileSync(sigPath, 'utf8').trim();
  const commentFields = decodeMinisignCommentVersion(signature);
  const resolvedVersion = commentFields.version || version;
  if (releaseTag && /^v.+-tauri$/.test(releaseTag)) {
    const expectedCore = parseReleaseTag(releaseTag).releaseCore;
    if (resolvedVersion.split('+')[0] !== expectedCore) {
      throw new Error(
        `Signed payload version "${resolvedVersion}" on ${assetName} does not match release tag ${releaseTag} (${expectedCore})`,
      );
    }
  }
  const size = statSync(artifactPath).size;
  const suffix = normalizedChannel === 'beta' ? '-beta' : '';
  const releaseSegment =
    normalizedChannel === 'beta'
      ? releaseTag
      : /^v.+-tauri$/.test(releaseTag)
        ? releaseTag
        : 'latest';
  const base = cdnBaseUrl.replace(/\/$/, '');
  const url = `${base}/releases/${encodeURIComponent(releaseSegment)}/${encodeURIComponent(assetName)}`;

  const manifest = {
    version: resolvedVersion,
    pub_date: pubDate,
    url,
    signature,
    size,
  };

  mkdirSync(resolvedOutputDir, { recursive: true });
  const manifestName = `latest-${target}-${arch}${suffix}.json`;
  const mirrorName = `latest-${target}-${arch}${suffix}-mirror.json`;
  writeFileSync(join(resolvedOutputDir, manifestName), `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');
  writeFileSync(join(resolvedOutputDir, mirrorName), `${JSON.stringify(manifest, null, 2)}\n`, 'utf8');

  return { manifestName, mirrorName, assetName, manifest };
}

export function buildSignatureIndex({
  directory,
  releaseTag,
  previousIndex = null,
  removeDetachedSigs = false,
  localDigests = new Map(),
}) {
  parseReleaseTag(releaseTag);
  if (
    previousIndex &&
    (previousIndex.schema !== 1 ||
      previousIndex.release_tag !== releaseTag ||
      !previousIndex.artifacts ||
      typeof previousIndex.artifacts !== 'object' ||
      Array.isArray(previousIndex.artifacts))
  ) {
    throw new Error('Existing updater-signatures.json schema or release_tag mismatch');
  }

  const artifacts = Object.assign(Object.create(null), previousIndex?.artifacts ?? {});
  for (const name of Object.keys(artifacts)) {
    if (basename(name) !== name || name.includes('\\') || name === '__proto__') {
      throw new Error(`Unsafe artifact name in signature index: ${name}`);
    }
    if (!artifacts[name]?.signature?.trim()) {
      throw new Error(`Empty signature in existing index for ${name}`);
    }
  }

  const sigFiles = readdirSync(directory)
    .filter((name) => name.endsWith('.sig'))
    .sort();
  if (sigFiles.length === 0 && Object.keys(artifacts).length === 0) {
    throw new Error(`No .sig files found to consolidate in ${directory}`);
  }

  for (const sigFile of sigFiles) {
    const payloadName = sigFile.slice(0, -4);
    const payloadPath = join(directory, payloadName);
    if (!existsSync(payloadPath)) {
      throw new Error(`Orphan signature file without payload: ${sigFile}`);
    }
    const signature = readFileSync(join(directory, sigFile), 'utf8').trim();
    if (!signature) {
      throw new Error(`Empty signature file: ${sigFile}`);
    }
    const digest = sha256File(payloadPath);
    localDigests.set(payloadName, digest);
    artifacts[payloadName] = {
      signature,
      size: statSync(payloadPath).size,
      sha256: digest,
    };
  }

  const sortedArtifacts = Object.fromEntries(
    Object.entries(artifacts).sort(([a], [b]) => a.localeCompare(b)),
  );
  const index = {
    schema: 1,
    release_tag: releaseTag,
    artifacts: sortedArtifacts,
  };

  writeFileSync(
    join(directory, SIGNATURE_INDEX_NAME),
    `${JSON.stringify(index, null, 2)}\n`,
    'utf8',
  );

  if (removeDetachedSigs) {
    for (const sigFile of sigFiles) {
      unlinkSync(join(directory, sigFile));
    }
  }

  return index;
}

export function parseSha256Sums(rawText) {
  const entries = new Map();
  for (const rawLine of String(rawText ?? '').split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    // GNU sha256sum keeps the "./" prefix supplied by the package collector.
    const match = /^([0-9a-fA-F]{64})\s+\*?(?:\.\/)?([^\s/\\]+)$/.exec(line);
    if (!match) {
      throw new Error(`Invalid SHA256SUMS line: "${line}"`);
    }
    if (entries.has(match[2])) throw new Error('Duplicate SHA256SUMS entry: ' + match[2]);
    entries.set(match[2], match[1].toLowerCase());
  }
  return entries;
}

export function writeSha256Sums(directory, { retainedRemoteHashes = null, localDigests = new Map() } = {}) {
  const dir = resolve(directory);
  const merged = new Map();
  if (retainedRemoteHashes) {
    const pairs =
      retainedRemoteHashes instanceof Map
        ? retainedRemoteHashes.entries()
        : Object.entries(retainedRemoteHashes);
    for (const [name, digest] of pairs) {
      if (
        name !== SHA256SUMS_NAME &&
        name !== 'SHA256SUMS.minisig' &&
        !name.endsWith('.sig') &&
        !name.startsWith('.') &&
        /^[0-9a-f]{64}$/i.test(String(digest))
      ) {
        merged.set(name, String(digest).toLowerCase());
      }
    }
  }

  const localFiles = readdirSync(dir)
    .filter(
      (name) =>
        name !== SHA256SUMS_NAME &&
        name !== 'SHA256SUMS.minisig' &&
        !name.endsWith('.sig') &&
        !name.startsWith('.'),
    )
    .sort();

  for (const name of localFiles) {
    merged.set(name, localDigests.get(name) ?? sha256File(join(dir, name)));
  }

  const files = [...merged.keys()].sort();
  const lines = files.map((name) => `${merged.get(name)}  ${name}`);
  const outPath = join(dir, SHA256SUMS_NAME);
  writeFileSync(outPath, `${lines.join('\n')}\n`, 'utf8');
  return { outPath, count: files.length, files };
}

export function stageCompatibilityAliases({ sourceDir, outputDir }) {
  const src = resolve(sourceDir);
  const out = resolve(outputDir);
  mkdirSync(out, { recursive: true });
  const names = readdirSync(src);
  const staged = [];

  const rules = [
    {
      match: (n) => n.endsWith('_aarch64.dmg') && !n.startsWith('OpenLess_macos_'),
      alias: 'OpenLess_macos_aarch64.dmg',
    },
    {
      match: (n) => n.endsWith('_x64.dmg') && !n.startsWith('OpenLess_macos_'),
      alias: 'OpenLess_macos_x86_64.dmg',
    },
    {
      match: (n) => n.endsWith('_x64-setup.exe') && !n.startsWith('OpenLess_windows_'),
      alias: 'OpenLess_windows_x86_64-setup.exe',
    },
    ...['arm64-v8a', 'armeabi-v7a', 'x86', 'x86_64'].map((abi) => ({
      match: (n) => n.endsWith(`_${abi}.apk`) && !n.startsWith('OpenLess_android_'),
      alias: `OpenLess_android_${abi}.apk`,
    })),
  ];

  for (const rule of rules) {
    const hits = names.filter(rule.match).sort();
    if (hits.length === 1) {
      copyFileSync(join(src, hits[0]), join(out, rule.alias), constants.COPYFILE_FICLONE);
      staged.push({ source: hits[0], alias: rule.alias });
    }
  }
  return staged;
}
