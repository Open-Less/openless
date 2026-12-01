#!/usr/bin/env node
/**
 * prepare-compact-apk helper 的 Node 契约测试（无 Gradle/NDK/网络）。
 *
 * 覆盖：
 * - patchCompactPackaging 幂等、只改 packaging、不动 permissions/identity/minsdk/依赖；
 * - stageStrippedNativeLibs 先复制再 strip：source 字节/inode 不变，symlink/hardlink 不被 strip；
 * - 拒绝 source==stage / symlink alias / 父子目录；
 * - strip 失败回滚且不留下假完整 staging；
 * - 重复 stage 幂等（复用 helper 标记的 staging）；
 * - CLI 缺参报错、--help 可用、--dry-run 不改 gradle。
 */
import assert from 'node:assert/strict';
import { chmodSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, linkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import { patchCompactPackaging, patchCompactPackagingDetailed, stageStrippedNativeLibs } from '../../android/scripts/prepare-compact-apk.mjs';

const HELPER = fileURLToPath(new URL('../../android/scripts/prepare-compact-apk.mjs', import.meta.url));
const TMP = mkdtempSync(join(tmpdir(), 'openless-compact-apk-'));
const sha256 = (buffer) => createHash('sha256').update(buffer).digest('hex');
const readText = (path) => readFileSync(path, 'utf8');

const gradleFixture = `android {
    namespace = "com.openless.app"
    defaultConfig {
        applicationId = "com.openless.app"
        minSdk = 26
        targetSdk = 37
        manifestPlaceholders["usesCleartextTraffic"] = "false"
    }
    buildTypes {
        getByName("debug") {
            isDebuggable = true
            isJniDebuggable = true
        }
        getByName("release") {
            proguardFiles()
        }
    }
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.1")
    testImplementation("junit:junit:4.13.2")
}
`;

const gradleWithFalseAndJniLibs = `android {
    buildTypes {
        getByName("debug") {
            packaging {
                jniLibs {
                    keepDebugSymbols.add("*/arm64-v8a/*.so")
                }
                jniLibs.useLegacyPackaging = false
            }
        }
        getByName("release") {
            packaging {
                jniLibs.useLegacyPackaging = true
            }
        }
    }
}
`;

function writeFixture(relativePath, content) {
  const absolute = join(TMP, relativePath);
  mkdirSync(dirname(absolute), { recursive: true });
  writeFileSync(absolute, content);
  return absolute;
}

function makeMockStrip() {
  const path = join(TMP, 'mock-strip.mjs');
  writeFileSync(path, `#!/usr/bin/env node
import { appendFileSync, readFileSync, writeFileSync } from 'node:fs';
const target = process.argv.at(-1);
if (process.env.STRIP_LOG) appendFileSync(process.env.STRIP_LOG, target + '\\n');
const buffer = readFileSync(target);
writeFileSync(target, Buffer.concat([buffer, Buffer.from('|STRIPPED')]));
if (process.env.STRIP_FAIL_MATCH && target.includes(process.env.STRIP_FAIL_MATCH)) process.exit(7);
`);
  chmodSync(path, 0o755);
  return path;
}

const MOCK_STRIP = makeMockStrip();

function listLeftovers() {
  return readdirSync(TMP).filter((name) => name.includes('.tmp-') || name.includes('.bak-'));
}

try {
  // --- 1) Gradle patch：debug/release 都加 packaging，幂等，不动其它配置 ---------------
  const patchedOnce = patchCompactPackaging(gradleFixture);
  const debugStart = patchedOnce.indexOf('getByName("debug")');
  const releaseStart = patchedOnce.indexOf('getByName("release")');
  assert.ok(debugStart >= 0 && releaseStart > debugStart);
  const debugSection = patchedOnce.slice(debugStart, releaseStart);
  const releaseSection = patchedOnce.slice(releaseStart);
  assert.match(debugSection, /packaging\s*\{[\s\S]*jniLibs\.useLegacyPackaging = true/);
  assert.match(releaseSection, /packaging\s*\{[\s\S]*jniLibs\.useLegacyPackaging = true/);
  assert.equal(patchedOnce, patchCompactPackaging(patchedOnce), 'gradle patch 必须幂等');

  // 不改 identity / minSdk / permissions / 依赖 / 其它 debug 开关
  assert.ok(patchedOnce.includes('applicationId = "com.openless.app"'));
  assert.ok(patchedOnce.includes('minSdk = 26'));
  assert.ok(patchedOnce.includes('targetSdk = 37'));
  assert.ok(patchedOnce.includes('manifestPlaceholders["usesCleartextTraffic"] = "false"'));
  assert.ok(patchedOnce.includes('isJniDebuggable = true'));
  assert.equal((patchedOnce.match(/testImplementation\(/g) || []).length, 1);
  assert.ok(!patchedOnce.includes('implementation("org.robolectric'));

  const detailed = patchCompactPackagingDetailed(gradleFixture);
  assert.deepEqual(detailed.changes.map((entry) => entry.variant), ['debug', 'release']);
  const falsePatched = patchCompactPackaging(gradleWithFalseAndJniLibs);
  assert.equal(falsePatched, patchCompactPackaging(falsePatched), '已是 false/jniLibs 组合时也要幂等');
  const debugFalse = falsePatched.slice(falsePatched.indexOf('getByName("debug")'), falsePatched.indexOf('getByName("release")'));
  assert.ok(!/useLegacyPackaging = false/.test(debugFalse), '必须把 false 翻成 true');
  assert.match(debugFalse, /useLegacyPackaging = true/);
  assert.ok(/keepDebugSymbols\.add\("\*\/arm64-v8a\/\*\.so"\)/.test(debugFalse), '不得删除既有 jniLibs 配置');
  assert.throws(() => patchCompactPackaging('android {\n}\n'), /buildTypes/);

  // --- 2) staging：先复制再 strip，source 字节/inode 不变 --------------------------
  const sourceRoot = join(TMP, 'native-source');
  const externalRoot = join(TMP, 'external-shared');
  mkdirSync(join(sourceRoot, 'lib/arm64-v8a'), { recursive: true });
  mkdirSync(externalRoot, { recursive: true });
  const mainSo = join(sourceRoot, 'lib/arm64-v8a/libmain.so');
  const secondSo = join(sourceRoot, 'lib/arm64-v8a/libsecond.so');
  const textAsset = join(sourceRoot, 'assets/readme.txt');
  const externalSo = join(externalRoot, 'shared-real.so');
  mkdirSync(dirname(textAsset), { recursive: true });
  writeFileSync(mainSo, Buffer.from([0x7f, 0x45, 0x4c, 0x46, 1, 2, 3, 4]));
  writeFileSync(secondSo, Buffer.from([0x7f, 0x45, 0x4c, 0x46, 5, 6, 7, 8]));
  writeFileSync(textAsset, 'asset-bytes');
  writeFileSync(externalSo, Buffer.from([0x7f, 0x45, 0x4c, 0x46, 9, 9]));
  symlinkSync(externalSo, join(sourceRoot, 'lib/arm64-v8a/liblink.so'));
  linkSync(mainSo, join(sourceRoot, 'lib/arm64-v8a/libmain-alias.so'));

  const sourceSnapshot = new Map();
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const absolute = join(dir, entry.name);
      if (entry.isDirectory()) walk(absolute);
      else {
        const real = entry.isSymbolicLink() ? readText(absolute) : null;
        sourceSnapshot.set(absolute, {
          sha: sha256(readFileSync(absolute)),
          ino: String(statSync(absolute).ino),
          symlink: lstatSync(absolute).isSymbolicLink(),
        });
        assert.ok(real === null || typeof real === 'string');
      }
    }
  };
  walk(sourceRoot);
  const externalSha = sha256(readFileSync(externalSo));
  const stripLog = join(TMP, 'strip.log');
  process.env.STRIP_LOG = stripLog;

  const stageRoot = join(TMP, 'staging-out');
  const metadata = await stageStrippedNativeLibs(sourceRoot, stageRoot, MOCK_STRIP);
  assert.ok(metadata.files.length >= 5, 'metadata 应列出全部文件');
  assert.ok(metadata.strippedFiles.length >= 3, '所有 .so 都应被 strip');
  assert.equal(metadata.noSizeGuarantee, true);
  assert.ok(existsSync(join(stageRoot, '.prepare-compact-apk.json')), 'staging 应有 helper 标记');

  for (const [absolute, before] of sourceSnapshot) {
    assert.equal(sha256(readFileSync(absolute)), before.sha, `source 字节必须不变: ${absolute}`);
    assert.equal(String(statSync(absolute).ino), before.ino, `source inode 必须不变: ${absolute}`);
    assert.equal(lstatSync(absolute).isSymbolicLink(), before.symlink, `source 类型必须不变: ${absolute}`);
  }
  assert.equal(sha256(readFileSync(externalSo)), externalSha, 'symlink 指向的共享原件不得被 strip');

  const stagedMain = join(stageRoot, 'lib/arm64-v8a/libmain.so');
  const stagedAlias = join(stageRoot, 'lib/arm64-v8a/libmain-alias.so');
  const stagedLink = join(stageRoot, 'lib/arm64-v8a/liblink.so');
  const stagedText = join(stageRoot, 'assets/readme.txt');
  assert.equal(readFileSync(stagedMain).subarray(-9).toString('latin1'), '|STRIPPED');
  assert.equal(readFileSync(stagedAlias).subarray(-9).toString('latin1'), '|STRIPPED');
  assert.equal(readFileSync(stagedLink).subarray(-9).toString('latin1'), '|STRIPPED');
  assert.equal(readText(stagedText), 'asset-bytes', '非 .so 只复制不 strip');
  assert.notEqual(String(statSync(stagedMain).ino), String(statSync(mainSo).ino), 'staged 必须是新 inode');
  assert.notEqual(String(statSync(stagedAlias).ino), String(statSync(stagedMain).ino), 'hardlink 复制后应为独立 inode');
  assert.ok(lstatSync(join(sourceRoot, 'lib/arm64-v8a/liblink.so')).isSymbolicLink(), 'source symlink 不得被替换');
  const stripLogText = readText(stripLog);
  assert.ok(stripLogText.includes('/lib/arm64-v8a/libmain.so'), 'strip 应作用于 staging 副本');
  assert.ok(stripLogText.includes('.tmp-'), 'strip 调用发生在临时 staging 内（rename 前）');
  assert.ok(!stripLogText.includes(mainSo), 'strip 绝不能作用于 source 路径');

  // --- 3) 拒绝 alias / 父子 / 相同路径 ---------------------------------------------
  await assert.rejects(stageStrippedNativeLibs(sourceRoot, sourceRoot, MOCK_STRIP), /same directory/);
  await assert.rejects(stageStrippedNativeLibs(sourceRoot, join(sourceRoot, 'nested-stage'), MOCK_STRIP), /contain each other/);
  const sourceAlias = join(TMP, 'source-alias');
  symlinkSync(sourceRoot, sourceAlias);
  await assert.rejects(
    stageStrippedNativeLibs(sourceRoot, join(sourceAlias, 'nested-stage'), MOCK_STRIP),
    /symlink|contain each other/,
  );
  const aliasLink = join(TMP, 'stage-alias');
  symlinkSync(sourceRoot, aliasLink);
  await assert.rejects(stageStrippedNativeLibs(sourceRoot, aliasLink, MOCK_STRIP), /symlink/);
  const externalDir = join(TMP, 'external-dir');
  mkdirSync(externalDir, { recursive: true });
  writeFileSync(join(externalDir, 'outside.txt'), 'outside');
  const externalDirLink = join(sourceRoot, 'external-dir-link');
  symlinkSync(externalDir, externalDirLink);
  await assert.rejects(
    stageStrippedNativeLibs(sourceRoot, join(TMP, 'dir-stage'), MOCK_STRIP),
    /symlinked directories/,
  );
  rmSync(externalDirLink);

  // --- 4) strip 失败回滚，不留下假完整 staging --------------------------------------
  const failingStage = join(TMP, 'staging-fail');
  process.env.STRIP_FAIL_MATCH = 'libsecond.so';
  await assert.rejects(stageStrippedNativeLibs(sourceRoot, failingStage, MOCK_STRIP), /strip exited 7/);
  assert.equal(existsSync(failingStage), false, '失败时不得留下目标 staging');
  assert.deepEqual(listLeftovers(), [], '失败时不得残留 .tmp-/.bak- 目录');
  delete process.env.STRIP_FAIL_MATCH;

  // --- 5) 重复 stage 幂等（复用 helper 标记的 staging） ------------------------------
  const rerun = await stageStrippedNativeLibs(sourceRoot, stageRoot, MOCK_STRIP);
  assert.ok(rerun.files.length === metadata.files.length);
  assert.ok(existsSync(join(stageRoot, '.prepare-compact-apk.json')));

  // 非 helper 目录不可被覆盖
  const foreignStage = join(TMP, 'foreign-stage');
  mkdirSync(foreignStage, { recursive: true });
  writeFileSync(join(foreignStage, 'user-file.txt'), 'keep-me');
  await assert.rejects(stageStrippedNativeLibs(sourceRoot, foreignStage, MOCK_STRIP), /not helper-owned/);
  assert.equal(readText(join(foreignStage, 'user-file.txt')), 'keep-me');

  // --- 6) CLI：缺参报错、--help、dry-run 不改 gradle --------------------------------
  const noArgs = spawnSync(process.execPath, [HELPER], { encoding: 'utf8' });
  assert.notEqual(noArgs.status, 0);
  assert.match(noArgs.stderr, /missing required --gradle/);
  const help = spawnSync(process.execPath, [HELPER, '--help'], { encoding: 'utf8' });
  assert.equal(help.status, 0);
  assert.match(help.stdout, /usage: node prepare-compact-apk\.mjs/);

  const cliGradle = writeFixture('cli/build.gradle.kts', gradleFixture);
  const cliSource = join(TMP, 'cli/native');
  mkdirSync(join(cliSource, 'lib/arm64-v8a'), { recursive: true });
  writeFileSync(join(cliSource, 'lib/arm64-v8a/libcli.so'), Buffer.from([0x7f, 0x45, 0x4c, 0x46]));
  const cliStage = join(TMP, 'cli/stage');
  const cliMetadata = join(TMP, 'cli/metadata.json');
  const gradleBefore = readText(cliGradle);
  const cli = spawnSync(process.execPath, [
    HELPER,
    '--gradle', cliGradle,
    '--source', cliSource,
    '--stage', cliStage,
    '--strip', MOCK_STRIP,
    '--metadata', cliMetadata,
    '--dry-run',
  ], { encoding: 'utf8' });
  assert.equal(cli.status, 0, cli.stderr);
  assert.equal(readText(cliGradle), gradleBefore, '--dry-run 不得改写 gradle');
  assert.ok(existsSync(cliStage));
  assert.ok(existsSync(cliMetadata));
  const cliSummary = JSON.parse(readText(cliMetadata));
  assert.equal(cliSummary.summary.gradle.changed, true);
  assert.ok(cliSummary.summary.gradle.beforeSha256);
  assert.ok(cliSummary.summary.gradle.afterSha256);
  assert.equal(cliSummary.summary.noSizeGuarantee, true);

  console.log('android-compact-apk-contract: OK');
} finally {
  delete process.env.STRIP_LOG;
  delete process.env.STRIP_FAIL_MATCH;
  rmSync(TMP, { recursive: true, force: true });
}
