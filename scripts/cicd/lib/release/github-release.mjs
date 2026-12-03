import {
  constants,
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { basename, join, resolve } from 'node:path';
import {
  DEFAULT_CDN_BASE_URL,
  MACOS_TAURI_ROOT,
  ensureScratchDir,
  resolveRepository,
  runCommand,
} from '../context.mjs';
import { signAndroidApks } from '../platforms/android.mjs';
import { checkVersionConsistency, parseReleaseTag } from '../version.mjs';
import { candidatePackages } from './candidate.mjs';
import {
  ANDROID_ABI_TO_ARCH,
  SHA256SUMS_NAME,
  SIGNATURE_INDEX_NAME,
  buildSignatureIndex,
  decodeMinisignCommentVersion,
  parseSha256Sums,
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
    '- Android 真机推荐下载 `OpenLess_<version>_arm64-v8a.apk`。',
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
  const stack = [root];
  while (stack.length > 0) {
    const current = stack.pop();
    for (const entry of readdirSync(current)) {
      const full = join(current, entry);
      const st = statSync(full);
      if (st.isDirectory()) {
        stack.push(full);
      } else if (st.isFile()) {
        results.push(full);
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
  return /\.(dmg|dmg\.sig|msi|msi\.sig|app\.tar\.gz|app\.tar\.gz\.sig|apk|apk\.sig|hap|ipa|deb|rpm)$/.test(
    fileName,
  ) || /setup\.exe(\.sig)?$/.test(fileName);
}

const REQUIRED_FULL_RELEASE_PATTERNS = [
  { id: 'darwin-aarch64', re: /^OpenLess_aarch64\.app\.tar\.gz$/ },
  { id: 'darwin-x86_64', re: /^OpenLess_x86_64\.app\.tar\.gz$/ },
  { id: 'windows-x86_64', re: /^OpenLess_.+_x64-setup\.exe$/ },
  { id: 'android-aarch64', re: /^OpenLess_.+_arm64-v8a\.apk$/ },
  { id: 'android-armv7', re: /^OpenLess_.+_armeabi-v7a\.apk$/ },
  { id: 'android-i686', re: /^OpenLess_.+_x86\.apk$/ },
  { id: 'android-x86_64', re: /^OpenLess_.+_x86_64\.apk$/ },
];

function verifyCandidateSignatures(directory, names, tagInfo, env) {
  const version = tagInfo.version;
  const payloads = [
    'OpenLess_aarch64.app.tar.gz', 'OpenLess_x86_64.app.tar.gz',
    `OpenLess_${version}_x64-setup.exe`,
    ...Object.keys(ANDROID_ABI_TO_ARCH).map(abi => `OpenLess_${version}_${abi}.apk`),
  ];
  const installers = [`OpenLess_${version}_aarch64.dmg`, `OpenLess_${version}_x64.dmg`, 'OpenLess_harmony_arm64.hap'];
  if (!tagInfo.isPrerelease) installers.push(`OpenLess_${version}_x64_en-US.msi`);
  if (tagInfo.channel === 'beta') {
    const prefix = `OpenLess_${version}_ios_arm64-`;
    const ipas = names.filter(name => name.startsWith(prefix) && /^[0-9a-f]{8}-(?:unsigned|signed)\.ipa$/.test(name.slice(prefix.length)));
    if (ipas.length !== 1) throw new Error(`Expected one versioned iOS device IPA for Beta ${version}`);
  }
  for (const name of [...installers, ...payloads]) {
    if (!names.includes(name)) throw new Error(`Release candidate is missing ${name}`);
  }
  const signatures = new Set([...payloads, ...names.filter(name => name.endsWith('.sig')).map(name => name.slice(0, -4))]);
  const scratch = ensureScratchDir('openless-verify-candidate-');
  try {
    const publicKey = JSON.parse(readFileSync(join(MACOS_TAURI_ROOT, 'tauri.conf.json'), 'utf8')).plugins.updater.pubkey;
    const key = join(scratch, 'updater.pub');
    const signature = join(scratch, 'payload.minisig');
    writeFileSync(key, Buffer.from(publicKey, 'base64'));
    for (const name of signatures) {
      const payload = join(directory, name);
      const encoded = readFileSync(`${payload}.sig`, 'utf8').trim();
      writeFileSync(signature, Buffer.from(encoded, 'base64'));
      runCommand('minisign', ['-Vm', payload, '-p', key, '-x', signature, '-q'], { env });
      const fields = decodeMinisignCommentVersion(encoded);
      if (name.endsWith('.apk') ? fields.file !== name : fields.version !== version) {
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
  if (candidate) {
    for (const name of candidatePackages(tag)) {
      if (!statSync(join(raw, name), { throwIfNoEntry: false })?.isDirectory()) {
        throw new Error(`Missing downloaded candidate artifact: ${name}`);
      }
    }
  }
  const allFiles = collectFilesRecursive(raw);
  const seenBasenames = new Map();
  let stagedCount = 0;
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
    copyFileSync(srcPath, join(resolvedStage, name), constants.COPYFILE_FICLONE);
    stagedCount += 1;
  }

  if (!dryRun && stagedCount === 0) {
    throw new Error(`No publishable release assets found under ${artifactsDir}`);
  }

  const stagedNames = existsSync(resolvedStage) ? readdirSync(resolvedStage) : [];
  const unsignedApks = stagedNames
    .filter((n) => n.endsWith('.apk') && !existsSync(join(resolvedStage, `${n}.sig`)))
    .map((n) => join(resolvedStage, n));

  if (candidate) {
    const sourceVersion = checkVersionConsistency({ releaseTag: tag });
    if (!sourceVersion.ok) throw new Error(`Candidate version mismatch: ${sourceVersion.mismatches.join(', ')}`);
    verifyCandidateSignatures(resolvedStage, stagedNames, { ...tagInfo, version: sourceVersion.version }, env);
  } else if (fullBeta && unsignedApks.length > 0) {
    throw new Error(`Missing Android update signatures in source build: ${unsignedApks.map(p => basename(p)).join(', ')}`);
  } else if (unsignedApks.length > 0 && env.TAURI_SIGNING_PRIVATE_KEY) {
    signAndroidApks(unsignedApks, { dryRun, env });
  }

  if (!fullBeta && !dryRun && (candidate || env.TAURI_SIGNING_PRIVATE_KEY || stagedNames.some(name => name.endsWith('.sig')))) {
    const currentNames = readdirSync(resolvedStage);
    const versionMatch =
      currentNames
        .map((n) => /^OpenLess_(.+)_(?:aarch64\.dmg|x64\.dmg|x64-setup\.exe|arm64-v8a\.apk)$/.exec(n)?.[1])
        .find(Boolean) || tagInfo.version;

    const candidateTargets = [
      { target: 'darwin', arch: 'aarch64', check: (n) => n === 'OpenLess_aarch64.app.tar.gz' },
      { target: 'darwin', arch: 'x86_64', check: (n) => n === 'OpenLess_x86_64.app.tar.gz' },
      { target: 'windows', arch: 'x86_64', check: (n) => n.endsWith('_x64-setup.exe') },
      ...Object.entries(ANDROID_ABI_TO_ARCH).map(([abi, arch]) => ({
        target: 'android',
        arch,
        check: (n) => n.endsWith(`_${abi}.apk`),
      })),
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
