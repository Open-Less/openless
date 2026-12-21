#!/usr/bin/env node
import { join } from 'node:path';
import process from 'node:process';
import { manageCaches } from './lib/cache/prune.mjs';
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

function printHelp() {
  process.stdout.write(`OpenLess Unified Build & CI/CD CLI

Usage:
  ./build local [platform] [options]        Fast local test build (host default; no packaging or signing)
  ./build <platform> [options]              Build package(s) locally (or with --cloud on GitHub Actions)
  ./build all --cloud [options]             Build every active platform on GitHub Actions
  ./build cloud <platform> [options]        Trigger a cloud build on GitHub Actions (default ref: current/beta)
  ./build check [area] [options]            Run quality, unit, contract, and integration checks
  ./build version <check|sync|set <ver>>    Sync the canonical app and platform package versions
  ./build impact [options]                  Compute affected CI areas from Cargo & platform dependency graph
  ./build release <prepare|publish|...>     Release staging, signing consolidation, OSS mirror & Homebrew sync
  ./build cache <report|prune> [options]    Inspect or enforce the GitHub Actions cache budget

Fast local build:
  ./build local                             Build the host desktop app in debug mode and print its path
  ./build local --run                       Build and launch the host desktop app
  ./build local ios                         Build the iOS Simulator app (no IPA)
  ./build local --mode fast                 Optimized local build (ThinLTO off)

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
  if (asBool(flags.cloud)) {
    return triggerCloudBuild({
      platform: platformArg,
      ref: typeof flags.ref === 'string' ? flags.ref : '',
      mode: typeof flags.mode === 'string' ? flags.mode : 'fast',
      macosRunner: typeof flags['macos-runner'] === 'string' ? flags['macos-runner'] : '',
      smoke: asBool(flags.smoke),
      wait: asBool(flags.wait),
      reuse: asBool(flags.reuse),
      downloadDir: typeof flags.download === 'string' ? flags.download : '',
      dryRun,
    });
  }

  const mode = typeof flags.mode === 'string' ? flags.mode : 'release';
  if (!['debug', 'fast', 'release'].includes(mode)) {
    throw new Error(`Unsupported build mode "${mode}". Expected debug, fast, or release.`);
  }
  if (platformArg === 'all') {
    throw new Error(
      'Local "all" builds are not supported on one host. Use "./build local" for the host app or "./build all --cloud" for every platform.',
    );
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
    case 'macos-x86_64': {
      const arch =
        platformArg === 'macos-aarch64'
          ? 'aarch64'
          : platformArg === 'macos-x86_64'
            ? 'x86_64'
            : typeof flags.arch === 'string'
              ? flags.arch
              : detectHostArch();
      return buildMacos({
        arch,
        mode,
        install: asBool(flags.install),
        smoke,
        dryRun,
      });
    }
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
        msi_supported: String(res.parsed.msiSupported),
      });
    }
    return;
  }
  if (sub === 'sync' || sub === 'set') {
    const newVersion = sub === 'set' ? positionals[1] : undefined;
    if (sub === 'set' && !newVersion) {
      throw new Error('Usage: ./build version set <new-version> [--bump-revision] [--revision <N>] [--ios]');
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
    });
    process.stdout.write(
      `[version] synced all targets -> ${synced.version} (tag: ${synced.parsed.releaseTag}, rev: ${synced.state.packageRevision})\n`,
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
    `Unknown release subcommand "${sub}". Expected prepare, publish, manifest, homebrew, mirror, or android-matrix.`,
  );
}

async function main() {
  const argv = process.argv.slice(2);
  if (argv.length === 0 || argv.includes('--help') || argv.includes('-h') || argv[0] === 'help') {
    printHelp();
    return;
  }

  const { positionals, flags } = parseFlags(argv);
  const command = positionals[0];

  switch (command) {
    case 'local':
      await handleLocalBuild(positionals[1], flags);
      break;
    case 'check':
      await handleCheck(positionals[1], flags);
      break;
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
      manageCaches({
        prune: sub === 'prune',
        keepPerFamily: flags['keep-family'] ? Number(flags['keep-family']) : 2,
        limitGb: flags['limit-gb'] ? Number(flags['limit-gb']) : 8,
        dryRun: asBool(flags['dry-run']),
      });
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
    case 'build':
      await handlePlatformBuild(positionals[1] || detectHostPlatform(), flags);
      break;
    default:
      await handlePlatformBuild(command, flags);
      break;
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
