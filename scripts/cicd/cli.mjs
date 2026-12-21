#!/usr/bin/env node
import { join } from 'node:path';
import process from 'node:process';
import { manageCaches } from './lib/cache/prune.mjs';
import { enforceLocalCacheBudget, pruneLocalCaches } from './lib/cache/local.mjs';
import { pausedPlatforms, requireActivePlatform, triggerCloudBuild } from './lib/cloud.mjs';
import {
  REPO_ROOT,
  detectHostArch,
  detectHostPlatform,
  resolvePythonCommand,
  runCommand,
  writeGithubOutput,
} from './lib/context.mjs';
import { computeImpact } from './lib/impact.mjs';
import { ANDROID_ABI_MATRIX, buildAndroid, checkAndroid, parseAndroidAbis } from './lib/platforms/android.mjs';
import { ensureFrontendDist, runFrontendChecks } from './lib/platforms/frontend.mjs';
import { buildHarmony, checkHarmony } from './lib/platforms/harmony.mjs';
import { buildIos, checkIos } from './lib/platforms/ios.mjs';
import { buildLinux, checkLinux } from './lib/platforms/linux.mjs';
import { buildLocal } from './lib/platforms/local.mjs';
import { checkCapsule } from './lib/platforms/desktop.mjs';
import { buildMacos, checkMacos } from './lib/platforms/macos.mjs';
import { buildWindows, checkWindows } from './lib/platforms/windows.mjs';
import { prepareDraftRelease, publishReleaseAssets } from './lib/release/github-release.mjs';
import { runFullRelease } from './lib/release/full-release.mjs';
import { findReleaseCandidate } from './lib/release/candidate.mjs';
import { syncHomebrewCask } from './lib/release/homebrew.mjs';
import { writeUpdaterManifest } from './lib/release/manifest.mjs';
import {
  checkVersionConsistency,
  computeNpmDependencyHash,
  readAllVersions,
  syncVersion,
} from './lib/version.mjs';

function parseFlags(argv) {
  const positionals = [];
  const flags = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (!token.startsWith('--')) {
      positionals.push(token);
      continue;
    }
    const eqIdx = token.indexOf('=');
    if (eqIdx !== -1) {
      const key = token.slice(2, eqIdx);
      const val = token.slice(eqIdx + 1);
      flags[key] = val;
      continue;
    }
    const key = token.slice(2);
    const next = argv[i + 1];
    if (next !== undefined && !next.startsWith('--')) {
      flags[key] = next;
      i += 1;
    } else {
      flags[key] = true;
    }
  }
  return { positionals, flags };
}

function asBool(val, fallback = false) {
  if (val === undefined) return fallback;
  if (typeof val === 'boolean') return val;
  return ['1', 'true', 'yes', 'on'].includes(String(val).toLowerCase());
}

function resolveMacosArch(platform, flags) {
  if (platform === 'macos-aarch64') return 'aarch64';
  if (platform === 'macos-x86_64') return 'x86_64';
  return typeof flags.arch === 'string' ? flags.arch : detectHostArch();
}

function cloudDispatchOptions(platform, flags, { waitDefault = false, downloadDefault = '' } = {}) {
  const downloadFlag = flags.download;
  const downloadDir =
    typeof downloadFlag === 'string'
      ? downloadFlag
      : downloadFlag === true
        ? 'artifacts'
        : downloadDefault;
  return {
    platform,
    ref: typeof flags.ref === 'string' ? flags.ref : '',
    mode: typeof flags.mode === 'string' ? flags.mode : 'fast',
    macosRunner: typeof flags['macos-runner'] === 'string' ? flags['macos-runner'] : '',
    smoke: asBool(flags.smoke),
    wait: flags.wait !== undefined ? asBool(flags.wait) : waitDefault,
    reuse: asBool(flags.reuse),
    downloadDir,
    dryRun: asBool(flags['dry-run']),
  };
}

function printHelp() {
  process.stdout.write(`OpenLess Unified Build & CI/CD CLI

Usage:
  ./build local [platform] [options]        Fast local test build (host default; no packaging or signing)
  ./build test [platform] [options]         Run platform checks and build/stage its artifact folder (single argument)
  ./build test-<platform> [options]         Shorthand for ./build test <platform>
  ./build <platform> [options]              Build package(s) locally and stage them into artifacts/<platform>
  ./build artifacts [platform|all]          Build platform artifact folders via GitHub Actions (default: all)
  ./build all [options]                     Build every active platform via GitHub Actions into artifacts/<platform>
  ./build cloud <platform> [options]        Trigger a cloud build on GitHub Actions (default ref: current/beta)
  ./build check [area] [options]            Run quality, unit, contract, and integration checks
  ./build version <check|sync|set <ver>|show|npm-hash>
  ./build impact [options]                  Compute affected CI areas from Cargo & platform dependency graph
  ./build release <all|prepare|publish|...> Complete release, staging, signing, OSS mirror & Homebrew sync
  ./build cache <report|prune> [options]    Inspect or enforce the GitHub Actions cache budget
  ./build cache local [report|prune]        Inspect or prune local build cache (30 GiB automatic cap)

Fast local build:
  ./build local                             Build the host desktop app in debug mode and print its path
  ./build local --run                       Build and launch the host desktop app
  ./build local ios                         Build the iOS Simulator app (no IPA)
  ./build local --mode fast                 Optimized local build (ThinLTO off)

Single-parameter tests (checks + artifact folder):
  ./build test macos                        Build & stage artifacts/macos
  ./build test windows                      Build & stage artifacts/windows
  ./build test linux                        Build & stage artifacts/linux
  ./build test ios                          Build & stage artifacts/ios (unsigned device IPA)
  ./build test frontend                     Run frontend contracts & stage artifacts/frontend
  ./build test-<platform>                   One-token shorthand (e.g. ./build test-macos)

All-platform folders and full release:
  ./build all                               Build all platforms on GitHub Actions, wait, download into artifacts/*
  ./build artifacts                         Same folders-only cloud build (default all)
  ./build release all                       Complete release: sync version, tag/push, dispatch release.yml, wait
  ./build version set <ver> --bump-revision --bump-ios
                                            Change the single version.json source and sync every platform

Platforms:
  frontend | macos | macos-aarch64 | macos-x86_64 | windows | linux | ios

Native checks:
  check macos | check windows | check linux --no-package | check capsule

Common Options:
  --mode <debug|fast|release>   Build optimization profile (local default: debug; package default: release; cloud: fast)
  --run                         Launch the binary after a local build
  --smoke                       Run packaged bundle/installer acceptance checks after building
  --cloud                       Dispatch this platform build on GitHub Actions instead of local host
  --macos-runner <runner>       macOS ARM64 cloud runner override (macos-latest | xcode-27)
  --ref <branch|tag>            Git ref for --cloud builds (default: current branch)
  --wait                        Wait for --cloud run completion
  --reuse                       Reuse available verified Linux cloud packages for the same branch and commit
  --download <dir>              Download artifacts after --cloud run finishes
  --limit-gb <n>                Override the cache budget (default: 30 GiB local, 8 GiB GitHub)
  --dry-run                     Print resolved commands without executing them
`);
}

function handleLocalBuild(platformArg, flags) {
  return buildLocal({
    platform: platformArg || detectHostPlatform(),
    mode: typeof flags.mode === 'string' ? flags.mode : 'debug',
    run: asBool(flags.run),
    dryRun: asBool(flags['dry-run']),
  });
}

async function handlePlatformBuild(platformArg, flags) {
  requireActivePlatform(platformArg);
  const dryRun = asBool(flags['dry-run']);
  if (platformArg === 'all' && asBool(flags.local)) {
    throw new Error(
      'Local "all" builds are not supported on one host. Use "./build local" for the host app or "./build all" for every platform.',
    );
  }
  const useCloud = asBool(flags.cloud) || platformArg === 'all';
  if (useCloud) {
    const isAll = platformArg === 'all';
    return triggerCloudBuild(
      cloudDispatchOptions(platformArg, flags, {
        waitDefault: isAll && !asBool(flags['no-wait']),
        downloadDefault: isAll && !asBool(flags['no-download']) ? 'artifacts' : '',
      }),
    );
  }

  const mode = typeof flags.mode === 'string' ? flags.mode : 'release';
  if (!['debug', 'fast', 'release'].includes(mode)) {
    throw new Error(`Unsupported build mode "${mode}". Expected debug, fast, or release.`);
  }
  const smoke = asBool(flags.smoke);
  const prebuiltDist =
    typeof flags['prebuilt-dist'] === 'string'
      ? flags['prebuilt-dist']
      : process.env.OPENLESS_PREBUILT_DIST || '';

  switch (platformArg) {
    case 'frontend':
      return ensureFrontendDist({
        prebuiltDist,
        forceRebuild: !prebuiltDist,
        dryRun,
      });
    case 'macos':
    case 'macos-aarch64':
    case 'macos-x86_64':
      return buildMacos({
        arch: resolveMacosArch(platformArg, flags),
        mode,
        install: asBool(flags.install),
        smoke,
        dryRun,
      });
    case 'windows':
      return buildWindows({
        toolchain: typeof flags.toolchain === 'string' ? flags.toolchain : 'msvc',
        mode,
        bundles: typeof flags.bundles === 'string' ? flags.bundles : 'all',
        diagnostics: asBool(flags.diagnostics),
        smoke,
        dryRun,
      });
    case 'linux':
      return buildLinux({
        mode,
        packageArtifacts: !asBool(flags['no-package']),
        format: flags.format ?? 'all',
        dryRun,
      });
    case 'android':
      return buildAndroid({
        abis: String(flags.abis || flags.abi || process.env.OPENLESS_ANDROID_TARGETS || 'aarch64'),
        mode: typeof flags.mode === 'string' ? flags.mode : 'auto',
        signMode: typeof flags.sign === 'string' ? flags.sign : 'auto',
        outputDir: typeof flags['output-dir'] === 'string' ? flags['output-dir'] : '',
        label: typeof flags.label === 'string' ? flags.label : 'build',
        prebuiltDist,
        dryRun,
      });
    case 'ios':
      return buildIos({
        target: typeof flags.target === 'string' ? flags.target : 'device',
        mode,
        signing: typeof flags.signing === 'string' ? flags.signing : 'unsigned',
        packageIpa: !asBool(flags['no-ipa']),
        outputDir: typeof flags['output-dir'] === 'string' ? flags['output-dir'] : '',
        dryRun,
      });
    case 'harmony':
      return buildHarmony({
        channel: typeof flags.channel === 'string' ? flags.channel : 'none',
        uploadAppGallery: asBool(flags['upload-appgallery']),
        dryRun,
      });
    default:
      throw new Error(`Unknown build target "${platformArg}". Run "./build --help" for usage.`);
  }
}

async function handleCloudArtifacts(platformArg, flags) {
  const platform = platformArg || flags.platform || 'all';
  requireActivePlatform(platform);
  return triggerCloudBuild(
    cloudDispatchOptions(platform, flags, {
      waitDefault: true,
      downloadDefault: 'artifacts',
    }),
  );
}

async function handleTest(platformArg, flags) {
  const platform = platformArg || detectHostPlatform();
  requireActivePlatform(platform);
  const dryRun = asBool(flags['dry-run']);
  if (asBool(flags.cloud)) {
    return triggerCloudBuild(
      cloudDispatchOptions(platform, flags, {
        waitDefault: true,
        downloadDefault: 'artifacts',
      }),
    );
  }

  const mode = typeof flags.mode === 'string' ? flags.mode : 'fast';
  if (!['debug', 'fast', 'release'].includes(mode)) {
    throw new Error(`Unsupported test build mode "${mode}". Expected debug, fast, or release.`);
  }
  const prebuiltDist =
    typeof flags['prebuilt-dist'] === 'string'
      ? flags['prebuilt-dist']
      : process.env.OPENLESS_PREBUILT_DIST || '';

  switch (platform) {
    case 'frontend':
      await runFrontendChecks({
        platformOnly: typeof flags['platform-only'] === 'string' ? flags['platform-only'] : '',
        prebuiltDist,
        dryRun,
      });
      if (dryRun) {
        process.stdout.write(`[artifacts] frontend outputs: ${join(REPO_ROOT, 'artifacts', 'frontend')}\n`);
      }
      return { platform, artifactsDir: join(REPO_ROOT, 'artifacts', 'frontend') };
    case 'macos':
    case 'macos-aarch64':
    case 'macos-x86_64':
      await checkMacos({ dryRun });
      return buildMacos({
        arch: resolveMacosArch(platform, flags),
        mode,
        install: asBool(flags.install),
        smoke: asBool(flags.smoke),
        dryRun,
      });
    case 'windows':
      await checkWindows({ dryRun });
      return buildWindows({
        toolchain: typeof flags.toolchain === 'string' ? flags.toolchain : 'msvc',
        mode,
        bundles: typeof flags.bundles === 'string' ? flags.bundles : 'all',
        diagnostics: asBool(flags.diagnostics),
        smoke: asBool(flags.smoke),
        dryRun,
      });
    case 'linux':
      return checkLinux({
        dryRun,
        mode,
        packageArtifacts: !asBool(flags['no-package']),
      });
    case 'ios':
      await checkIos({ dryRun, skipCoreTests: asBool(flags['skip-core-tests']) });
      return buildIos({
        target: typeof flags.target === 'string' ? flags.target : 'device',
        mode,
        signing: typeof flags.signing === 'string' ? flags.signing : 'unsigned',
        packageIpa: !asBool(flags['no-ipa']),
        outputDir: typeof flags['output-dir'] === 'string' ? flags['output-dir'] : '',
        dryRun,
      });
    case 'capsule':
      return checkCapsule({ dryRun, sharedOnly: asBool(flags['shared-only']) });
    default:
      throw new Error(
        `Unknown test platform "${platform}". Expected frontend, macos, windows, linux, ios, or capsule.`,
      );
  }
}

async function handleCheck(areaArg, flags) {
  const dryRun = asBool(flags['dry-run']);
  const area = areaArg || detectHostPlatform();
  requireActivePlatform(area);
  const prebuiltDist =
    typeof flags['prebuilt-dist'] === 'string'
      ? flags['prebuilt-dist']
      : process.env.OPENLESS_PREBUILT_DIST || '';

  switch (area) {
    case 'version': {
      const res = checkVersionConsistency({
        releaseTag: typeof flags.tag === 'string' ? flags.tag : undefined,
      });
      if (!res.ok) {
        throw new Error(`Version consistency check failed:\n  - ${res.mismatches.join('\n  - ')}`);
      }
      process.stdout.write(`[version] OK: all synced version files match ${res.version}\n`);
      return;
    }
    case 'frontend':
      return runFrontendChecks({
        platformOnly: typeof flags['platform-only'] === 'string' ? flags['platform-only'] : '',
        prebuiltDist,
        dryRun,
      });
    case 'macos':
      return checkMacos({
        dryRun,
      });
    case 'windows':
      return checkWindows({
        dryRun,
      });
    case 'linux':
      return checkLinux({
        dryRun,
        packageArtifacts: !asBool(flags['no-package']),
        contractsOnly: asBool(flags['contracts-only']),
        buildOnly: asBool(flags['build-only']),
      });
    case 'android':
      return checkAndroid({
        runEmulator: asBool(flags.emulator),
        prebuiltDist,
        dryRun,
      });
    case 'ios':
      return checkIos({ dryRun, skipCoreTests: asBool(flags['skip-core-tests']) });
    case 'harmony':
      return checkHarmony({ dryRun });
    case 'capsule':
      return checkCapsule({ dryRun, sharedOnly: asBool(flags['shared-only']) });
    default:
      throw new Error(`Unknown check area "${area}".`);
  }
}

function handleVersion(positionals, flags) {
  const sub = positionals[0] || 'check';
  if (sub === 'npm-hash') {
    const hash = computeNpmDependencyHash();
    process.stdout.write(`${hash}\n`);
    if (asBool(flags['github-output'])) {
      writeGithubOutput({ npm_deps_hash: hash });
    }
    return;
  }
  if (sub === 'show') {
    process.stdout.write(`${JSON.stringify(readAllVersions(), null, 2)}\n`);
    return;
  }
  if (sub === 'check') {
    const res = checkVersionConsistency({
      expectedVersion: typeof flags.expected === 'string' ? flags.expected : undefined,
      releaseTag: typeof flags.tag === 'string' ? flags.tag : undefined,
    });
    if (!res.ok) {
      throw new Error(`Version mismatch:\n  - ${res.mismatches.join('\n  - ')}`);
    }
    process.stdout.write(`[version] consistent: ${res.version} (channel=${res.parsed.channel}, tag=${res.parsed.releaseTag})\n`);
    if (asBool(flags['github-output'])) {
      writeGithubOutput({
        version: res.version,
        base_version: res.parsed.baseVersion,
        channel: res.parsed.channel,
        release_tag: res.parsed.releaseTag,
        revision: res.state.revision,
        ios_build_number: res.state.iosBuildNumber,
        msi_supported: String(res.parsed.msiSupported),
      });
    }
    return;
  }
  if (sub === 'sync' || sub === 'set') {
    const newVersion = sub === 'set' ? positionals[1] : undefined;
    if (sub === 'set' && !newVersion) {
      throw new Error('Usage: ./build version set <new-version> [--bump-revision] [--revision <N>] [--bump-ios] [--ios-build <N>]');
    }
    if (flags.revision === true) {
      throw new Error('--revision requires a positive integer argument (or use --bump-revision).');
    }
    if (flags['ios-build'] === true) {
      throw new Error('--ios-build requires a positive integer build number.');
    }
    const synced = syncVersion({
      newVersion,
      syncIos: asBool(flags.ios),
      iosBuildNumber: flags['ios-build'],
      revision: typeof flags.revision === 'string' ? flags.revision : undefined,
      bumpRevision: asBool(flags['bump-revision']),
      bumpIos: asBool(flags['bump-ios']),
    });
    process.stdout.write(
      `[version] synced all targets -> ${synced.version} (tag: ${synced.parsed.releaseTag}, rev: ${synced.state.packageRevision}, ios: ${synced.state.iosBuildNumber})\n`,
    );
    return;
  }
  throw new Error(`Unknown version subcommand "${sub}". Expected check, sync, set, show, or npm-hash.`);
}

function handleImpact(flags) {
  const labels =
    typeof flags.labels === 'string' && flags.labels.trim()
      ? flags.labels.split(',').map((s) => s.trim())
      : [];
  const files =
    typeof flags.files === 'string' && flags.files.trim()
      ? flags.files.split(',').map((s) => s.trim())
      : null;

  const platformFilter = typeof flags.platform === 'string' ? flags.platform : 'auto';
  for (const platform of platformFilter.toLowerCase().split(/[,\s]+/)) {
    requireActivePlatform(platform);
  }
  const impact = computeImpact({
    baseRef: typeof flags.base === 'string' ? flags.base : '',
    compareTrees: asBool(flags['compare-trees']),
    changedFiles: files,
    platformFilter,
    labels,
    pausedPlatforms,
  });

  if (asBool(flags['github-output'])) {
    const out = {};
    for (const [k, v] of Object.entries(impact)) {
      if (typeof v === 'boolean' || typeof v === 'string') {
        out[k] = String(v);
      }
    }
    writeGithubOutput(out);
  }
  process.stdout.write(`${JSON.stringify(impact, null, 2)}\n`);
}

function handleRelease(positionals, flags) {
  const sub = positionals[0];
  const dryRun = asBool(flags['dry-run']);
  if (sub === 'all' || sub === 'full') {
    const requested = positionals[1];
    const isTag = typeof requested === 'string' && requested.startsWith('v') && requested.endsWith('-tauri');
    const res = runFullRelease({
      tag: typeof flags.tag === 'string' ? flags.tag : isTag ? requested : '',
      version:
        typeof flags.version === 'string'
          ? flags.version
          : requested && !isTag
            ? requested
            : '',
      revision: typeof flags.revision === 'string' ? flags.revision : undefined,
      iosBuildNumber: typeof flags['ios-build'] === 'string' ? flags['ios-build'] : undefined,
      bumpRevision: asBool(flags['bump-revision']),
      bumpIos: asBool(flags['bump-ios']),
      draft: asBool(flags.draft),
      push: !asBool(flags['no-push']),
      commit: !asBool(flags['no-commit']),
      ref: typeof flags.ref === 'string' ? flags.ref : '',
      wait: flags.wait !== undefined ? asBool(flags.wait) : true,
      downloadDir:
        flags.download === true
          ? 'artifacts'
          : typeof flags.download === 'string'
            ? flags.download
            : 'artifacts',
      dryRun,
    });
    if (asBool(flags['github-output']) && res) {
      writeGithubOutput({
        tag: res.tag || '',
        run_id: res.runId ? String(res.runId) : '',
        url: res.url || '',
      });
    }
    return;
  }
  if (sub === 'find-candidate') {
    const candidate = findReleaseCandidate({ sha: positionals[1], tag: flags.tag, requestedRun: flags.run || '' });
    if (candidate) {
      writeGithubOutput({ run_id: candidate.runId, artifact_ids: candidate.artifactIds.join(',') });
      console.log(`Using verified release candidate from Build run ${candidate.runId}`);
    }
    return;
  }
  if (sub === 'prepare') {
    const tag = positionals[1] || flags.tag;
    if (!tag) throw new Error('Usage: ./build release prepare <vX.Y.Z-tauri>');
    const res = prepareDraftRelease({
      tag,
      verifyVersion: !asBool(flags['skip-version-check']),
      dryRun,
    });
    if (asBool(flags['github-output']) && res.tagInfo) {
      writeGithubOutput({
        channel: res.tagInfo.channel,
        prerelease: String(res.tagInfo.isPrerelease),
        version: res.tagInfo.version,
      });
    }
    return;
  }
  if (sub === 'publish') {
    requireActivePlatform(flags.platforms);
    const tag = positionals[1] || flags.tag;
    const artifactsDir = flags['artifacts-dir'];
    const stageDir = flags['stage-dir'];
    const updaterDir = flags['updater-dir'];
    if (!tag || !artifactsDir || !stageDir || !updaterDir) {
      throw new Error(
        'Usage: ./build release publish <tag> --artifacts-dir <dir> --stage-dir <dir> --updater-dir <dir>',
      );
    }
    const res = publishReleaseAssets({
      tag,
      artifactsDir,
      stageDir,
      updaterDir,
      aliasesDir: typeof flags['aliases-dir'] === 'string' ? flags['aliases-dir'] : '',
      expectedPlatforms: typeof flags.platforms === 'string' ? flags.platforms : '',
      dryRun,
    });
    process.stdout.write(`${JSON.stringify(res, null, 2)}\n`);
    return;
  }
  if (sub === 'manifest') {
    requireActivePlatform(flags.target || process.env.OPENLESS_UPDATE_TARGET);
    const res = writeUpdaterManifest({
      target: flags.target || process.env.OPENLESS_UPDATE_TARGET,
      arch: flags.arch || process.env.OPENLESS_UPDATE_ARCH,
      bundleDir: flags['bundle-dir'],
      outputDir: flags['output-dir'] || flags['bundle-dir'],
      channel: flags.channel || process.env.OPENLESS_RELEASE_CHANNEL || 'stable',
      releaseTag: flags.tag || process.env.OPENLESS_RELEASE_TAG || '',
    });
    process.stdout.write(`Wrote ${res.manifestName} for ${res.assetName}\n`);
    return;
  }
  if (sub === 'homebrew') {
    const tag = positionals[1] || flags.tag;
    if (!tag) throw new Error('Usage: ./build release homebrew <vX.Y.Z-tauri> [--pr]');
    syncHomebrewCask({
      tag,
      // Published tags can still invoke the older workflow with --push.
      createPullRequest: asBool(flags.pr) || asBool(flags.push),
      dryRun,
    });
    return;
  }
  if (sub === 'mirror') {
    const py = resolvePythonCommand();
    const channel = typeof flags.channel === 'string' ? flags.channel : process.env.MIRROR_CHANNEL || 'all';
    runCommand(
      py.command,
      [...py.prefixArgs, join(REPO_ROOT, 'scripts', 'cicd', 'lib', 'release', 'mirror-oss.py')],
      {
        cwd: REPO_ROOT,
        env: { ...process.env, MIRROR_CHANNEL: channel },
        dryRun,
        title: `Mirror published GitHub Releases to Aliyun OSS (channel=${channel})`,
      },
    );
    return;
  }
  if (sub === 'android-matrix') {
    const raw = positionals[1] || flags.abis || 'aarch64';
    const entries =
      raw === 'all'
        ? ANDROID_ABI_MATRIX
        : parseAndroidAbis(raw, { defaultAbis: ['aarch64'] });
    const matrix = JSON.stringify(
      entries.map((e) => ({
        abi: e.abi,
        rust_target: e.rustTarget,
        gradle_abi: e.gradleAbi,
        output_key: e.outputKey,
      })),
    );
    if (asBool(flags['github-output'])) {
      writeGithubOutput({ matrix });
    }
    process.stdout.write(`${matrix}\n`);
    return;
  }
  throw new Error(
    `Unknown release subcommand "${sub}". Expected all, prepare, publish, manifest, homebrew, mirror, or android-matrix.`,
  );
}

function localCachePreservePaths({ command, platformArg, flags, result }) {
  const platform = platformArg || detectHostPlatform();
  const rawMode =
    command === 'check'
      ? 'debug'
      : typeof flags.mode === 'string'
        ? flags.mode
        : command === 'local'
          ? 'debug'
          : 'fast';
  const profileDir = rawMode === 'debug' ? 'debug' : 'release';
  const paths = [];
  const add = (relativePath) => paths.push(join(REPO_ROOT, relativePath));

  if (command === 'local' && result?.targetDir) {
    paths.push(join(result.targetDir, result.profileDir || profileDir));
    return paths;
  }

  const isDesktop = ['macos', 'macos-aarch64', 'macos-x86_64', 'windows', 'linux'].includes(platform);
  if (platform === 'frontend') {
    add('openless-all/app/dist');
    return paths;
  }
  if (platform === 'ios') {
    add('openless-all/ios/.build/DerivedData');
    add('openless-all/ios/.build/core-ios16');
    add('openless-all/ios/.build/artifacts');
    add('openless-all/ios/CoreHost/target');
    add('openless-all/ios/Frameworks');
    add('openless-all/app/target');
    return paths;
  }
  if (platform === 'capsule') {
    add(`openless-all/desktop/${process.platform === 'linux' ? 'linux/' : ''}target/debug`);
    return paths;
  }
  if (isDesktop) {
    if (platform === 'linux') add(`openless-all/desktop/linux/target/${profileDir}`);
    else add(`openless-all/desktop/target/${profileDir}`);
  }
  return paths;
}

async function main() {
  const argv = process.argv.slice(2);
  if (argv.length === 0 || argv.includes('--help') || argv.includes('-h') || argv[0] === 'help') {
    printHelp();
    return;
  }

  const { positionals, flags } = parseFlags(argv);
  const command = positionals[0];
  const dryRun = asBool(flags['dry-run']);
  const cloud = asBool(flags.cloud);
  let enforceLocalCache = false;
  let localCacheContext = null;

  switch (command) {
    case 'local': {
      const platform = positionals[1] || detectHostPlatform();
      const result = await handleLocalBuild(positionals[1], flags);
      enforceLocalCache = true;
      localCacheContext = { command, platformArg: platform, flags, result };
      break;
    }
    case 'test': {
      const platform = positionals[1] || detectHostPlatform();
      await handleTest(positionals[1], flags);
      enforceLocalCache = !cloud;
      localCacheContext = { command, platformArg: platform, flags };
      break;
    }
    case 'artifacts':
      await handleCloudArtifacts(positionals[1], flags);
      break;
    case 'check': {
      const platform = positionals[1] || flags.platform || detectHostPlatform();
      await handleCheck(positionals[1] || flags.platform, flags);
      enforceLocalCache = true;
      localCacheContext = { command, platformArg: platform, flags };
      break;
    }
    case 'version':
      handleVersion(positionals.slice(1), flags);
      break;
    case 'impact':
      handleImpact(flags);
      break;
    case 'release':
      handleRelease(positionals.slice(1), flags);
      break;
    case 'cache': {
      const sub = positionals[1] || 'report';
      if (sub === 'local') {
        const localAction = positionals[2] || 'report';
        if (!['report', 'prune'].includes(localAction)) {
          throw new Error(
            `Unknown local cache action "${localAction}". Expected report or prune.`,
          );
        }
        const rawLimit = flags['limit-gb'];
        pruneLocalCaches({
          prune: localAction === 'prune',
          limitGb:
            rawLimit === undefined
              ? undefined
              : typeof rawLimit === 'string'
                ? Number(rawLimit)
                : NaN,
          dryRun: asBool(flags['dry-run']),
          verbose: asBool(flags.verbose),
        });
      } else {
        manageCaches({
          prune: sub === 'prune',
          keepPerFamily: flags['keep-family'] ? Number(flags['keep-family']) : 2,
          limitGb: flags['limit-gb'] ? Number(flags['limit-gb']) : 8,
          dryRun: asBool(flags['dry-run']),
        });
      }
      break;
    }
    case 'cloud':
      await triggerCloudBuild({
        platform: positionals[1] || flags.platform || 'macos',
        ref: typeof flags.ref === 'string' ? flags.ref : '',
        mode: typeof flags.mode === 'string' ? flags.mode : 'fast',
        macosRunner: typeof flags['macos-runner'] === 'string' ? flags['macos-runner'] : '',
        smoke: asBool(flags.smoke),
        wait: asBool(flags.wait),
        reuse: asBool(flags.reuse),
        downloadDir: typeof flags.download === 'string' ? flags.download : '',
        dryRun: asBool(flags['dry-run']),
      });
      break;
    case 'build': {
      const platform = positionals[1] || detectHostPlatform();
      await handlePlatformBuild(platform, flags);
      enforceLocalCache = !cloud && platform !== 'all';
      localCacheContext = { command, platformArg: platform, flags };
      break;
    }
    default:
      if (command.startsWith('test-')) {
        const platform = command.slice('test-'.length);
        await handleTest(platform, flags);
        enforceLocalCache = !cloud;
        localCacheContext = { command: 'test', platformArg: platform, flags };
      } else {
        await handlePlatformBuild(command, flags);
        enforceLocalCache = !cloud && command !== 'all';
        localCacheContext = { command: 'build', platformArg: command, flags };
      }
      break;
  }

  if (enforceLocalCache && !dryRun && !asBool(flags['no-cache-cleanup'])) {
    try {
      enforceLocalCacheBudget({
        preservePaths: localCacheContext ? localCachePreservePaths(localCacheContext) : [],
      });
    } catch (err) {
      process.stderr.write(`[cache] local cache cleanup skipped: ${err?.message || err}\n`);
    }
  }
}

main().catch((err) => {
  const message = err?.message || String(err);
  if (process.env.GITHUB_ACTIONS === 'true') {
    process.stderr.write(`::error::${message}\n`);
  } else {
    process.stderr.write(`✗ ${message}\n`);
  }
  process.exit(1);
});
