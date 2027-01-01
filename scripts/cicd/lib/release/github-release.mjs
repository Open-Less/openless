import {
  constants,
  copyFileSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { basename, join, relative, resolve, sep } from 'node:path';
import {
  DEFAULT_CDN_BASE_URL,
  DESKTOP_ROOT,
  ensureScratchDir,
  resolveRepository,
  runCommand,
} from '../context.mjs';
import { checkVersionConsistency, parseReleaseTag, parseVersion, readPackageRevision } from '../version.mjs';
import { windowsInstallerPaths } from '../artifacts.mjs';
import { candidatePackages } from './acceptance.mjs';
import {
  SHA256SUMS_NAME,
  SIGNATURE_INDEX_NAME,
  buildSignatureIndex,
  decodeMinisignCommentVersion,
  parseSha256Sums,
  sha256File,
  stageCompatibilityAliases,
  writeSha256Sums,
  writeUpdaterManifest,
} from './manifest.mjs';

const RELEASE_JSON_FIELDS = 'apiUrl,isDraft,isPrerelease,tagName,assets';

function isMissingReleaseStderr(stderr) {
  return /release not found|HTTP 404/i.test(String(stderr ?? ''));
}

export function readGithubRelease(tag, repository = resolveRepository(), env = process.env) {
  const res = runCommand(
    'gh',
    ['release', 'view', tag, '--repo', repository, '--json', RELEASE_JSON_FIELDS],
    { capture: true, allowFailure: true, env },
  );
  if (res.status !== 0) {
    if (isMissingReleaseStderr(res.stderr)) return null;
    throw new Error(`Failed to query GitHub release ${tag}: ${res.stderr.trim()}`);
  }
  return JSON.parse(res.stdout);
}

export function buildReleaseNotesPrelude(fullBeta = false) {
  return [
    '### macOS 用户首次安装提示',
    '',
    '下载 DMG 拖入 `/Applications` 后，若 Gatekeeper 提示「OpenLess 已损坏」，请在终端执行：',
    '',
    '```bash',
    'xattr -cr /Applications/OpenLess.app',
    '```',
    '',
    '当前 macOS 构建采用 ad-hoc 签名、未做 Apple 公证；Windows 安装包未签名，SmartScreen 提示未知发布者时选择「仍要运行」即可。',
    '',
    '### 渠道与自动更新说明',
    '',
    '- `vX.Y.Z-tauri` 为正式版（Stable），通过 `/updates/stable/` 更新源分发。',
    '- `vX.Y.Z-Beta.N-tauri` 为测试版（Beta pre-release），仅向开启 Beta 频道的客户端推送，不影响 Stable 用户。',
    fullBeta ? '- iOS 的签名 IPA 供分发描述文件覆盖的设备侧载。' : '- iOS 未签名包（`.ipa`）可通过自签工具或侧载工具安装。',
    '',
  ].join('\n');
}

export function prepareDraftRelease({
  tag,
  repository = resolveRepository(),
  verifyVersion = true,
  dryRun = false,
  env = process.env,
}) {
  const tagInfo = parseReleaseTag(tag);
  if (verifyVersion) {
    const check = checkVersionConsistency({ releaseTag: tag });
    if (!check.ok) {
      throw new Error(
        `Release version gate failed for ${tag}:\n  - ${check.mismatches.join('\n  - ')}`,
      );
    }
  }

  if (dryRun) {
    process.stdout.write(`[dry-run] prepareDraftRelease(${tag}, channel=${tagInfo.channel})\n`);
    return { status: 'dry-run', tagInfo };
  }

  const existing = readGithubRelease(tag, repository, env);
  if (!existing) {
    const notesPath = join(ensureScratchDir('openless-release-notes-'), 'prelude.md');
    writeFileSync(notesPath, buildReleaseNotesPrelude(env.OPENLESS_FULL_BETA === 'true'), 'utf8');
    const createArgs = [
      'release',
      'create',
      tag,
      '--repo',
      repository,
      '--verify-tag',
      '--draft',
      '--title',
      `OpenLess ${tagInfo.releaseCore}`,
      '--notes-file',
      notesPath,
      ...(tagInfo.isPrerelease ? ['--prerelease'] : []),
    ];
    runCommand('gh', createArgs, { env, title: `Create shared draft GitHub Release (${tag})` });
    return { status: 'created', tagInfo };
  }

  if (existing.tagName !== tag) {
    throw new Error(`Release tag mismatch: expected ${tag}, got ${existing.tagName}`);
  }
  if (!existing.isDraft) {
    throw new Error(
      `Refusing to mutate already-published release ${tag}. Published release assets are immutable.`,
    );
  }
  if (existing.isPrerelease !== tagInfo.isPrerelease) {
    throw new Error(
      `Release prerelease flag mismatch on ${tag}: expected ${tagInfo.isPrerelease}, got ${existing.isPrerelease}`,
    );
  }
  return { status: 'existing-draft', tagInfo, existing };
}

function collectFilesRecursive(root) {
  const results = [];
  if (!existsSync(root)) return results;
  if (lstatSync(root).isSymbolicLink()) throw new Error('Artifact root is a symbolic link');
  const stack = [root];
  while (stack.length > 0) {
    const current = stack.pop();
    for (const entry of readdirSync(current, { withFileTypes: true })) {
      const full = join(current, entry.name);
      if (entry.isSymbolicLink()) throw new Error('Symbolic link in release artifacts: ' + full);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (entry.isFile()) {
        results.push(full);
      } else {
        throw new Error('Expected a regular file in release artifacts: ' + full);
      }
    }
  }
  return results.sort();
}

function isPublishableReleaseAsset(fileName) {
  if (
    fileName.startsWith('OpenLess_macos_') ||
    fileName.startsWith('OpenLess_windows_') ||
    fileName.startsWith('OpenLess_android_') ||
    (fileName.includes('-signed.') && !fileName.endsWith('-signed.ipa')) ||
    fileName.startsWith('OpenLess-android-debug-') ||
    fileName === 'openless.exe' ||
    fileName.endsWith('.pdb') ||
    fileName.endsWith('.json') ||
    fileName === SHA256SUMS_NAME ||
    fileName === 'SHA256SUMS.txt'
  ) {
    return false;
  }
  return /\.(dmg|dmg\.sig|msi|msi\.sig|app\.tar\.gz|app\.tar\.gz\.sig|ipa|deb|rpm)$/.test(
    fileName,
  ) || /setup\.exe(\.sig)?$/.test(fileName);
}

const REQUIRED_FULL_RELEASE_PATTERNS = [
  { id: 'darwin-aarch64', re: /^OpenLess_aarch64\.app\.tar\.gz$/ },
  { id: 'darwin-x86_64', re: /^OpenLess_x86_64\.app\.tar\.gz$/ },
  { id: 'windows-x86_64', re: /^OpenLess_.+_x64-setup\.exe$/ },
];

function rejectPausedAssets(names) {
  const paused = names.find((name) => /\.(apk|hap|aab|app)(\.sig)?$/i.test(name));
  if (paused) throw new Error(`Release contains a paused mobile package: ${paused}`);
}

function verifyAcceptedFiles(files, root, packages, tagInfo, env) {
  const version = env.RELEASE_VERSION || tagInfo.version;
  if (parseVersion(version).releaseTag !== tagInfo.tag) throw new Error('Package version does not match release tag');
  const expected = new Map();
  const signatures = [];
  const expect = (owner, name, signed = false) => {
    if (!packages.includes(owner)) return;
    expected.set(name, owner);
    if (signed) {
      expected.set(name + '.sig', owner);
      signatures.push(name);
    }
  };
  for (const arch of ['aarch64', 'x86_64']) {
    const owner = 'openless-macos-' + arch;
    expect(owner, 'OpenLess_' + arch + '.app.tar.gz', true);
    expect(owner, `OpenLess_${version}_${arch === 'aarch64' ? arch : 'x64'}.dmg`);
  }
  for (const { kind, path } of windowsInstallerPaths({ releaseRoot: root, version })) {
    expect('openless-windows-x64', basename(path), kind === 'nsis');
  }
  if (packages.includes('openless-ios-arm64')) {
    if (!/^[0-9a-f]{40}$/.test(env.RELEASE_SOURCE_SHA)) throw new Error('Missing release source SHA');
    const hash = env.RELEASE_SOURCE_SHA.slice(0, 8);
    const signed = env.OPENLESS_FULL_BETA === 'true' || env.REQUIRE_SIGNED_CANDIDATE === 'true';
    const name = signed ? `${version}_ios_arm64-${hash}-signed` : `${tagInfo.baseVersion}_ios_arm64-${hash}-unsigned`;
    expect('openless-ios-arm64', 'OpenLess_' + name + '.ipa');
  }
  const linuxDownloads = new Map();
  if (packages.includes('openless-linux-x86_64') && env.LINUX_ACCEPTED_RELEASE_TAG === tagInfo.tag) {
    const revision = env.RELEASE_REVISION || readPackageRevision();
    for (const ext of ['deb', 'rpm']) {
      const name = `OpenLess-Linux-${tagInfo.releaseCore}-${revision}-x86_64.${ext}`;
      const alias = `OpenLess_linux_x86_64.${ext}`;
      expect('openless-linux-x86_64', name);
      expect('openless-linux-x86_64', alias);
      linuxDownloads.set(name, alias);
    }
    expect('openless-linux-x86_64', 'SHA256SUMS-linux');
  }

  // Accept one exact package per architecture, including on a partial repair.
  for (const [name, path] of files) {
    const owner = packages.length === 1 ? packages[0] : relative(root, path).split(sep)[0];
    if (expected.get(name) !== owner) throw new Error('Unexpected release asset: ' + name);
  }
  for (const name of expected.keys()) {
    if (files.has(name)) continue;
    if (name.endsWith('.sig')) throw new Error('Incomplete signed release payload: ' + name);
    throw new Error('Release is missing ' + name);
  }
  if (linuxDownloads.size) {
    const sums = parseSha256Sums(readFileSync(files.get('SHA256SUMS-linux'), 'utf8'));
    if (sums.size !== linuxDownloads.size) throw new Error('Unexpected Linux checksum inventory');
    for (const [name, alias] of linuxDownloads) {
      const digest = sha256File(files.get(name));
      if (digest !== sums.get(name) || digest !== sha256File(files.get(alias))) {
        throw new Error('Linux package mismatch: ' + name);
      }
    }
  }
  if (signatures.length === 0) return;
  const scratch = ensureScratchDir('openless-verify-candidate-');
  try {
    const publicKey = readFileSync(join(DESKTOP_ROOT, 'updater.pub'), 'utf8').trim();
    const key = join(scratch, 'updater.pub');
    const signature = join(scratch, 'payload.minisig');
    writeFileSync(key, Buffer.from(publicKey, 'base64'));
    for (const name of signatures) {
      const payload = files.get(name);
      const encoded = readFileSync(files.get(`${name}.sig`), 'utf8').trim();
      writeFileSync(signature, Buffer.from(encoded, 'base64'));
      runCommand('minisign', ['-Vm', payload, '-p', key, '-x', signature, '-q'], { env });
      const fields = decodeMinisignCommentVersion(encoded);
      if (fields.version !== version) {
        throw new Error(`Signed release metadata does not match ${name} (${version})`);
      }
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

export function publishReleaseAssets({
  tag,
  repository = resolveRepository(),
  artifactsDir,
  stageDir,
  updaterDir,
  aliasesDir = '',
  expectedPlatforms = '',
  cdnBaseUrl = DEFAULT_CDN_BASE_URL,
  dryRun = false,
  env = process.env,
}) {
  const tagInfo = parseReleaseTag(tag);
  const resolvedStage = resolve(stageDir);
  const resolvedUpdater = resolve(updaterDir);
  const fullBeta = env.OPENLESS_FULL_BETA === 'true';
  if (fullBeta && env.LINUX_ACCEPTED_RELEASE_TAG !== tag) {
    throw new Error(`Linux device acceptance is required to publish all platforms for ${tag}`);
  }
  mkdirSync(resolvedStage, { recursive: true });
  mkdirSync(resolvedUpdater, { recursive: true });

  const candidate = env.REQUIRE_SIGNED_CANDIDATE === 'true';
  const raw = resolve(artifactsDir);
  const accepted = candidate || env.REQUIRE_ACCEPTED_PACKAGES === 'true';
  const packages = accepted ? candidatePackages(tag, candidate ? 'all' : expectedPlatforms || 'all') : [];
  if (accepted) {
    if (lstatSync(resolvedStage).isSymbolicLink() ||
        readdirSync(resolvedStage, { withFileTypes: true }).some(entry => !entry.isFile())) {
      throw new Error('Unverified files in release stage');
    }
    // Single-artifact downloads can be extracted directly to the destination.
    if (packages.length > 1) {
      for (const name of packages) {
        if (!statSync(join(raw, name), { throwIfNoEntry: false })?.isDirectory()) {
          throw new Error(`Missing downloaded ${candidate ? 'candidate' : 'release'} artifact: ${name}`);
        }
      }
    }
  }
  const allFiles = collectFilesRecursive(raw);
  const seenBasenames = new Map();
  for (const srcPath of allFiles) {
    const name = basename(srcPath);
    // Apply the same device-acceptance gate to fresh and promoted Linux packages.
    const linuxAsset = /\.(deb|rpm)$/.test(name) || name === 'SHA256SUMS-linux';
    if (linuxAsset && env.LINUX_ACCEPTED_RELEASE_TAG !== tag) {
      if (expectedPlatforms === 'linux') throw new Error(`Linux device acceptance is required for ${tag}`);
      continue;
    }
    if (name !== 'SHA256SUMS-linux' && !isPublishableReleaseAsset(name)) continue;
    if (seenBasenames.has(name)) {
      throw new Error(
        `Duplicate release asset basename "${name}" from "${seenBasenames.get(name)}" and "${srcPath}"`,
      );
    }
    seenBasenames.set(name, srcPath);
  }

  if (accepted) {
    const version = candidate ? checkVersionConsistency({ releaseTag: tag }) : null;
    if (version && !version.ok) throw new Error(`Candidate version mismatch: ${version.mismatches.join(', ')}`);
    verifyAcceptedFiles(seenBasenames, raw, packages, { ...tagInfo, version: version?.version || tagInfo.version }, env);
  }
  const selected = candidate ? candidatePackages(tag, expectedPlatforms || 'all') : null;
  let stagedCount = 0;
  for (const [name, srcPath] of seenBasenames) {
    if (selected && !selected.includes(relative(raw, srcPath).split(sep)[0])) continue;
    copyFileSync(srcPath, join(resolvedStage, name), constants.COPYFILE_FICLONE);
    stagedCount += 1;
  }

  if (!dryRun && stagedCount === 0) {
    throw new Error(`No publishable release assets found under ${artifactsDir}`);
  }

  const currentNames = readdirSync(resolvedStage);
  rejectPausedAssets(currentNames);
  if (accepted && currentNames.length !== stagedCount) throw new Error('Unverified files in release stage');

  if (!fullBeta && !dryRun && (candidate || env.TAURI_SIGNING_PRIVATE_KEY || currentNames.some(name => name.endsWith('.sig')))) {
    const versionMatch =
      currentNames
        .map((n) => /^OpenLess_(.+)_(?:aarch64\.dmg|x64\.dmg|x64-setup\.exe)$/.exec(n)?.[1])
        .find(Boolean) || tagInfo.version;

    const candidateTargets = [
      { target: 'darwin', arch: 'aarch64', check: (n) => n === 'OpenLess_aarch64.app.tar.gz' },
      { target: 'darwin', arch: 'x86_64', check: (n) => n === 'OpenLess_x86_64.app.tar.gz' },
      { target: 'windows', arch: 'x86_64', check: (n) => n.endsWith('_x64-setup.exe') },
    ];

    for (const item of candidateTargets) {
      if (currentNames.some(item.check)) {
        writeUpdaterManifest({
          target: item.target,
          arch: item.arch,
          bundleDir: resolvedStage,
          outputDir: resolvedUpdater,
          version: versionMatch,
          channel: tagInfo.channel,
          releaseTag: tag,
          cdnBaseUrl,
        });
      }
    }
  }

  if (!fullBeta && aliasesDir && !dryRun) {
    stageCompatibilityAliases({ sourceDir: resolvedStage, outputDir: aliasesDir });
  }

  if (dryRun) {
    process.stdout.write(`[dry-run] publishReleaseAssets(${tag}) from ${resolvedStage}\n`);
    return { stagedCount };
  }

  const release = readGithubRelease(tag, repository, env);
  if (!release) {
    throw new Error(`Draft release ${tag} does not exist. Run "release prepare" first.`);
  }
  const resumePublicBeta = fullBeta && release.isPrerelease && release.tagName === tag &&
    release.assets?.some(asset => asset.name === 'SHA256SUMS.minisig');
  if (!release.isDraft && !resumePublicBeta) {
    throw new Error(`Refusing to upload assets to already-published release ${tag}.`);
  }

  let previousIndex = null;
  const remoteAssets = fullBeta ? [] : (release.assets ?? []);
  rejectPausedAssets(remoteAssets.map((asset) => asset.name));
  const existingIndexAsset = remoteAssets.find((a) => a.name === SIGNATURE_INDEX_NAME);
  if (existingIndexAsset) {
    const dl = runCommand(
      'gh',
      ['api', existingIndexAsset.apiUrl, '-H', 'Accept: application/octet-stream'],
      { capture: true, env },
    );
    previousIndex = JSON.parse(dl.stdout);
  }

  const retainedRemoteHashes = new Map();
  const remoteAssetNames = new Set(remoteAssets.map((a) => a.name));
  const existingSumsAsset = remoteAssets.find((a) => a.name === SHA256SUMS_NAME);
  if (existingSumsAsset) {
    const dlSums = runCommand(
      'gh',
      ['api', existingSumsAsset.apiUrl, '-H', 'Accept: application/octet-stream'],
      { capture: true, env },
    );
    for (const [name, digest] of parseSha256Sums(dlSums.stdout)) {
      if (remoteAssetNames.has(name)) {
        retainedRemoteHashes.set(name, digest);
      }
    }
  }
  for (const asset of remoteAssets) {
    const digestStr = String(asset.digest ?? '');
    if (digestStr.startsWith('sha256:') && asset.name !== SHA256SUMS_NAME && !asset.name.endsWith('.sig')) {
      retainedRemoteHashes.set(asset.name, digestStr.slice(7).toLowerCase());
    }
  }

  const hasLocalSigs = readdirSync(resolvedStage).some((n) => n.endsWith('.sig'));
  const localDigests = new Map();
  if (hasLocalSigs || previousIndex) {
    buildSignatureIndex({
      directory: resolvedStage,
      releaseTag: tag,
      previousIndex,
      removeDetachedSigs: true,
      localDigests,
    });
  }

  const sums = writeSha256Sums(resolvedStage, { retainedRemoteHashes, localDigests });
  const combinedInventory = new Set([...retainedRemoteHashes.keys(), ...readdirSync(resolvedStage)]);
  if (expectedPlatforms === 'all') {
    const missing = REQUIRED_FULL_RELEASE_PATTERNS.filter(
      (req) => ![...combinedInventory].some((n) => req.re.test(n)),
    ).map((r) => r.id);
    if (missing.length > 0) {
      throw new Error(
        `Full release inventory for ${tag} is missing required updater target(s): ${missing.join(', ')}`,
      );
    }
  }

  const finalFiles = readdirSync(resolvedStage)
    .sort()
    .map((n) => join(resolvedStage, n));

  if (!fullBeta) {
    runCommand('gh', ['release', 'upload', tag, '--repo', repository, '--clobber', ...finalFiles], {
      env, title: `Upload ${finalFiles.length} verified release assets to draft ${tag}`,
    });
  }

  return {
    stagedCount: finalFiles.length,
    sha256Count: sums.count,
    files: finalFiles.map((f) => basename(f)),
  };
}
