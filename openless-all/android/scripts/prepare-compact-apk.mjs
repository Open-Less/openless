#!/usr/bin/env node
/**
 * PR1508 瘦身辅助：可重复的「打包时压缩 JNI + 隔离 staging 后 strip」步骤。
 *
 * 只做两件事，均不触碰现有 build/copy/Cargo 脚本：
 * 1. patchCompactPackaging(buildGradleContent)：在生成工程的 debug/release
 *    buildType 的 packaging 范围内幂等设置 jniLibs.useLegacyPackaging = true；
 * 2. stageStrippedNativeLibs(sourceRoot, targetRoot, stripPath)：先把 native
 *    libs **复制**到独立 staging 目录，再对 staging 内 .so 运行 strip。
 *
 * 安全约束：
 * - 绝不 strip 源路径（含 symlink / hardlink 指向的共享 Cargo/Deps 原件），
 *   源文件字节与哈希在结束时重新校验；
 * - staging 必须是独立目录；拒绝 source === stage、互为父子、symlink alias；
 * - 只替换带本 helper 标记（.prepare-compact-apk.json）的既有 staging，
 *   不 rmtree 任何共享 cache；失败时回滚，不留“假完整”目录；
 * - CLI 所有路径必须显式传入（没有默认 Release/cache 路径），不安装/不签名/不 adb。
 *
 * 无 NDK、无 Gradle 调用；Node 仅用于文件操作与调用外部 strip 可执行文件。
 */

import {
  copyFileSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { basename, dirname, isAbsolute, join, resolve, sep } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { pathToFileURL } from 'node:url';

const MARKER_FILE = '.prepare-compact-apk.json';

// ---------------------------------------------------------------------------
// Gradle patch（纯函数）
// ---------------------------------------------------------------------------

/** 跳过字符串/注释，返回下一个可扫描位置（未跳过时返回 i）。 */
function skipNonCode(content, index) {
  if (content.startsWith('//', index)) {
    const newline = content.indexOf('\n', index);
    return newline < 0 ? content.length : newline + 1;
  }
  if (content.startsWith('/*', index)) {
    const end = content.indexOf('*/', index + 2);
    return end < 0 ? content.length : end + 2;
  }
  if (content.startsWith('"""', index)) {
    const end = content.indexOf('"""', index + 3);
    return end < 0 ? content.length : end + 3;
  }
  if (content[index] === '"' || content[index] === "'") {
    const quote = content[index];
    let cursor = index + 1;
    while (cursor < content.length) {
      if (content[cursor] === '\\') {
        cursor += 2;
        continue;
      }
      if (content[cursor] === quote) return cursor + 1;
      cursor += 1;
    }
    return content.length;
  }
  return index;
}

/** 找到与 openIndex 处 '{' 匹配的 '}'（跳过字符串/注释）。 */
function findMatchingBrace(content, openIndex) {
  let depth = 0;
  for (let index = openIndex; index < content.length; index += 1) {
    const skip = skipNonCode(content, index);
    if (skip !== index) {
      index = skip - 1;
      continue;
    }
    const char = content[index];
    if (char === '{') depth += 1;
    else if (char === '}') {
      depth -= 1;
      if (depth === 0) return index;
    }
  }
  return -1;
}

/** 在 [from,end) 内找第一个 opener 正则命中的块。 */
function findBlock(content, from, end, opener) {
  const slice = content.slice(from, end);
  const match = opener.exec(slice);
  if (!match) return null;
  const openBrace = from + match.index + match[0].lastIndexOf('{');
  const closeBrace = findMatchingBrace(content, openBrace);
  if (closeBrace < 0 || closeBrace > end) return null;
  return {
    match,
    matchStart: from + match.index,
    openBrace,
    closeBrace,
    bodyStart: openBrace + 1,
    bodyEnd: closeBrace,
  };
}

function firstBodyIndent(content, bodyStart, bodyEnd) {
  const match = /\n([ \t]*)\S/.exec(content.slice(bodyStart, bodyEnd));
  return match ? match[1] : null;
}

function lineIndentAt(content, position) {
  const lineStart = content.lastIndexOf('\n', position) + 1;
  const match = /^[ \t]*/.exec(content.slice(lineStart, position));
  return match ? match[0] : '';
}

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function findBuildTypesBlock(content) {
  return findBlock(content, 0, content.length, /buildTypes\s*\{/);
}

function findVariantBlock(content, buildTypes, variant) {
  const name = escapeRegExp(variant);
  const candidates = [
    new RegExp(`getByName\\(\\s*["']${name}["']\\s*\\)\\s*\\{`),
    new RegExp(`(?:^|\\n)[ \\t]*${name}[ \\t]*\\{`),
  ];
  for (const opener of candidates) {
    const block = findBlock(content, buildTypes.bodyStart, buildTypes.bodyEnd, opener);
    if (block) return block;
  }
  return null;
}

function findPackagingBlock(content, variantBlock) {
  return findBlock(content, variantBlock.bodyStart, variantBlock.bodyEnd, /packaging\s*\{/);
}

const LEGACY_FLAG = /(useLegacyPackaging)\s*(?:=\s*)?(true|false)?/;

function ensureLegacyPackaging(content, variantBlock, variant) {
  const packaging = findPackagingBlock(content, variantBlock);
  if (!packaging) {
    const bodyIndent = firstBodyIndent(content, variantBlock.bodyStart, variantBlock.bodyEnd)
      ?? `${lineIndentAt(content, variantBlock.closeBrace)}    `;
    const inner = `${bodyIndent}    `;
    const closeLineStart = content.lastIndexOf('\n', variantBlock.closeBrace) + 1;
    const block = `${bodyIndent}packaging {\n${inner}jniLibs.useLegacyPackaging = true\n${bodyIndent}}\n`;
    return {
      content: `${content.slice(0, closeLineStart)}${block}${content.slice(closeLineStart)}`,
      changed: true,
      variant,
      action: 'inserted-packaging',
    };
  }

  const packagingBody = content.slice(packaging.bodyStart, packaging.bodyEnd);
  const flagMatch = LEGACY_FLAG.exec(packagingBody);
  if (flagMatch) {
    const absoluteStart = packaging.bodyStart + flagMatch.index;
    const value = flagMatch[2];
    if (value === 'true') {
      return { content, changed: false, variant, action: 'already-enabled' };
    }
    const replaced = flagMatch[0].replace(/false/, 'true');
    return {
      content: `${content.slice(0, absoluteStart)}${replaced}${content.slice(absoluteStart + flagMatch[0].length)}`,
      changed: true,
      variant,
      action: 'flipped-to-true',
    };
  }

  const jniLibs = findBlock(content, packaging.bodyStart, packaging.bodyEnd, /jniLibs\s*\{/);
  if (jniLibs) {
    const bodyIndent = firstBodyIndent(content, jniLibs.bodyStart, jniLibs.bodyEnd)
      ?? `${lineIndentAt(content, jniLibs.closeBrace)}    `;
    const insertAt = jniLibs.bodyStart;
    const line = `\n${bodyIndent}useLegacyPackaging = true`;
    return {
      content: `${content.slice(0, insertAt)}${line}${content.slice(insertAt)}`,
      changed: true,
      variant,
      action: 'inserted-into-jniLibs',
    };
  }

  const indent = firstBodyIndent(content, packaging.bodyStart, packaging.bodyEnd)
    ?? `${lineIndentAt(content, packaging.closeBrace)}    `;
  const insertAt = packaging.bodyStart;
  const line = `\n${indent}jniLibs.useLegacyPackaging = true`;
  return {
    content: `${content.slice(0, insertAt)}${line}${content.slice(insertAt)}`,
    changed: true,
    variant,
    action: 'inserted-into-packaging',
  };
}

/**
 * 在 debug/release 两个 buildType 的 packaging 范围内幂等启用
 * `jniLibs.useLegacyPackaging = true`。纯函数：只返回新内容。
 *
 * 不修改权限、applicationId、minSdk、依赖声明或其它 Gradle 配置。
 */
export function patchCompactPackaging(buildGradleContent) {
  return patchCompactPackagingDetailed(buildGradleContent).content;
}

/** 与 patchCompactPackaging 相同的纯函数，额外返回逐 variant 变更详情（供 CLI/metadata）。 */
export function patchCompactPackagingDetailed(buildGradleContent) {
  if (typeof buildGradleContent !== 'string' || buildGradleContent.trim() === '') {
    throw new Error('patchCompactPackaging: buildGradleContent must be a non-empty string');
  }
  let content = buildGradleContent;
  const changes = [];

  const buildTypes = findBuildTypesBlock(content);
  if (!buildTypes) {
    throw new Error('patchCompactPackaging: buildTypes block not found; refusing to guess');
  }

  for (const variant of ['debug', 'release']) {
    const variantBlock = findVariantBlock(content, findBuildTypesBlock(content), variant);
    if (!variantBlock) {
      throw new Error(`patchCompactPackaging: ${variant} buildType block not found`);
    }
    const result = ensureLegacyPackaging(content, variantBlock, variant);
    content = result.content;
    changes.push({ variant, action: result.action, changed: result.changed });
  }

  return { content, changes };
}

// ---------------------------------------------------------------------------
// Staging + strip
// ---------------------------------------------------------------------------

function sha256(buffer) {
  return createHash('sha256').update(buffer).digest('hex');
}

function comparablePath(value) {
  const normalized = resolve(value);
  return process.platform === 'win32' ? normalized.toLowerCase() : normalized;
}

function isSameOrInside(candidate, parent) {
  const comparableCandidate = comparablePath(candidate);
  const comparableParent = comparablePath(parent);
  if (comparableCandidate === comparableParent) return true;
  return comparableCandidate.startsWith(`${comparableParent}${sep}`);
}

// Canonicalize unresolved targets through their nearest existing ancestor so
// symlinked aliases (for example /var versus /private/var on macOS) cannot
// bypass the source/target containment guard.
function canonicalizeForComparison(path) {
  let cursor = resolve(path);
  const suffix = [];
  while (true) {
    let linkStat = null;
    try {
      linkStat = lstatSync(cursor);
    } catch {}
    if (linkStat?.isSymbolicLink()) {
      throw new Error(`stageStrippedNativeLibs: symlinked path component is not supported: ${cursor}`);
    }
    if (existsSync(cursor)) break;
    const parent = dirname(cursor);
    if (parent === cursor) break;
    suffix.unshift(basename(cursor));
    cursor = parent;
  }
  const canonicalBase = realpathSync(cursor);
  return suffix.reduce((current, part) => join(current, part), canonicalBase);
}

function resolveRealPath(targetAbs) {
  const trailing = [];
  let cursor = targetAbs;
  while (!existsSync(cursor)) {
    const parent = dirname(cursor);
    if (parent === cursor) return targetAbs;
    trailing.push(basename(cursor));
    cursor = parent;
  }
  const realBase = realpathSync(cursor);
  return trailing.length === 0 ? realBase : join(realBase, ...trailing.reverse());
}

function assertPathArguments(sourceRoot, targetRoot, stripPath) {
  if (!sourceRoot || !targetRoot || !stripPath) {
    throw new Error('stageStrippedNativeLibs: sourceRoot, targetRoot and stripPath are required');
  }
  if (!existsSync(sourceRoot)) throw new Error(`stageStrippedNativeLibs: source does not exist: ${sourceRoot}`);
  if (!statSync(sourceRoot).isDirectory()) throw new Error(`stageStrippedNativeLibs: source is not a directory: ${sourceRoot}`);
  if (!existsSync(stripPath)) throw new Error(`stageStrippedNativeLibs: strip does not exist: ${stripPath}`);
  if (!statSync(stripPath).isFile()) throw new Error(`stageStrippedNativeLibs: strip is not a file: ${stripPath}`);

  const sourceReal = realpathSync(sourceRoot);
  const stripReal = realpathSync(stripPath);
  const targetAbs = resolve(targetRoot);

  if (existsSync(targetAbs) && lstatSync(targetAbs).isSymbolicLink()) {
    throw new Error(`stageStrippedNativeLibs: target must not be a symlink: ${targetAbs}`);
  }
  const targetReal = canonicalizeForComparison(targetAbs);
  if (targetReal === sourceReal) {
    throw new Error('stageStrippedNativeLibs: source and target resolve to the same directory');
  }
  if (isSameOrInside(targetReal, sourceReal) || isSameOrInside(sourceReal, targetReal)) {
    throw new Error('stageStrippedNativeLibs: source and target must not contain each other');
  }
  return { sourceReal, stripReal, targetAbs };
}

function snapshotSourceFiles(root) {
  const files = [];
  const visit = (directoryAbs, relativeDir) => {
    for (const entry of readdirSync(directoryAbs, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const absolute = join(directoryAbs, entry.name);
      const relative = relativeDir ? `${relativeDir}/${entry.name}` : entry.name;
      const linkStat = lstatSync(absolute);
      if (linkStat.isSymbolicLink()) {
        const real = realpathSync(absolute);
        const stat = statSync(real);
        if (stat.isDirectory()) {
          throw new Error(`stageStrippedNativeLibs: symlinked directories are not supported: ${absolute}`);
        } else {
          files.push({
            relative,
            readFrom: real,
            sourcePath: absolute,
            symlink: true,
            sourceInode: String(stat.ino),
            sourceLinks: stat.nlink,
            sourceSha256: sha256(readFileSync(real)),
          });
        }
        continue;
      }
      if (linkStat.isDirectory()) {
        visit(absolute, relative);
        continue;
      }
      files.push({
        relative,
        readFrom: absolute,
        sourcePath: absolute,
        symlink: false,
        sourceInode: String(linkStat.ino),
        sourceLinks: linkStat.nlink,
        sourceSha256: sha256(readFileSync(absolute)),
      });
    }
  };
  visit(root, '');
  return files;
}

function verifySourceUnchanged(files) {
  for (const file of files) {
    if (!existsSync(file.sourcePath)) {
      throw new Error(`stageStrippedNativeLibs: source file disappeared: ${file.sourcePath}`);
    }
    const current = sha256(readFileSync(file.readFrom));
    if (current !== file.sourceSha256) {
      throw new Error(`stageStrippedNativeLibs: source file changed during staging: ${file.sourcePath}`);
    }
  }
}

function writeCleanupPendingReceipt(targetAbs, backupRoot, metadata) {
  const receipt = `${JSON.stringify(metadata, null, 2)}\n`;
  const candidates = [
    join(targetAbs, MARKER_FILE),
    `${targetAbs}.cleanup-pending.json`,
    `${backupRoot}.cleanup-pending.json`,
  ];
  let lastError = null;
  for (const candidate of candidates) {
    try {
      writeFileSync(candidate, receipt);
      return candidate;
    } catch (error) {
      lastError = error;
    }
  }
  throw lastError ?? new Error('unable to write cleanup receipt');
}

/**
 * 复制 sourceRoot 到隔离 staging（targetRoot），仅对 staging 内 `.so` 执行 strip。
 * 返回 metadata（含逐文件 sha256/字节数、汇总与标记文件位置）。
 */
export async function stageStrippedNativeLibs(sourceRoot, targetRoot, stripPath) {
  const { sourceReal, stripReal, targetAbs } = assertPathArguments(sourceRoot, targetRoot, stripPath);
  const tempRoot = `${targetAbs}.tmp-${process.pid}-${Date.now()}`;
  let backupRoot = null;

  try {
    mkdirSync(tempRoot, { recursive: true });
    const files = snapshotSourceFiles(sourceReal);
    if (files.length === 0) throw new Error(`stageStrippedNativeLibs: no files under source: ${sourceReal}`);

    const staged = [];
    for (const file of files) {
      const destination = join(tempRoot, file.relative);
      mkdirSync(dirname(destination), { recursive: true });
      // 先复制为 staging 新文件（symlink/hardlink 都只复制内容），再 strip 该副本。
      copyFileSync(file.readFrom, destination);
      staged.push({ ...file, destination, stagedBytes: statSync(destination).size });
    }

    const stripResults = [];
    for (const file of staged) {
      if (!file.relative.endsWith('.so')) continue;
      const result = spawnSync(stripReal, ['--strip-unneeded', file.destination], { encoding: 'utf8' });
      if (result.error) throw new Error(`strip failed to start: ${result.error.message}`);
      if (result.status !== 0) {
        throw new Error(`strip exited ${result.status} for ${file.relative}: ${(result.stderr || '').trim()}`);
      }
      stripResults.push(file.relative);
    }

    verifySourceUnchanged(files);

    const metadata = {
      schema: 'openless-compact-apk-staging/v1',
      generatedAt: new Date().toISOString(),
      sourceRoot: sourceReal,
      targetRoot: targetAbs,
      stripPath: stripReal,
      strippedFiles: stripResults,
      totals: {
        files: staged.length,
        sourceBytes: staged.reduce((sum, file) => sum + statSync(file.readFrom).size, 0),
        stagedBytes: staged.reduce((sum, file) => sum + statSync(file.destination).size, 0),
      },
      files: staged.map((file) => ({
        path: file.relative,
        bytes: statSync(file.destination).size,
        sourceSha256: file.sourceSha256,
        stagedSha256: sha256(readFileSync(file.destination)),
        symlink: file.symlink,
        sourceInode: file.sourceInode,
        sourceLinks: file.sourceLinks,
      })),
      noSizeGuarantee: true,
      cleanupPending: null,
    };
    writeFileSync(join(tempRoot, MARKER_FILE), `${JSON.stringify(metadata, null, 2)}\n`);

    if (existsSync(targetAbs)) {
      if (!existsSync(join(targetAbs, MARKER_FILE))) {
        throw new Error(`stageStrippedNativeLibs: target exists and is not helper-owned: ${targetAbs}`);
      }
      backupRoot = `${targetAbs}.bak-${process.pid}-${Date.now()}`;
      renameSync(targetAbs, backupRoot);
    }

    try {
      renameSync(tempRoot, targetAbs);
    } catch (error) {
      if (backupRoot) {
        try {
          renameSync(backupRoot, targetAbs);
          backupRoot = null;
        } catch (restoreError) {
          // Keep a usable staging target even if the old directory cannot be
          // restored immediately; the backup remains available for cleanup.
          try {
            renameSync(tempRoot, targetAbs);
            metadata.cleanupPending = {
              backupRoot,
              error: restoreError.message,
            };
            writeFileSync(join(targetAbs, MARKER_FILE), `${JSON.stringify(metadata, null, 2)}\n`);
          } catch {
            // Preserve the original installation error below.
          }
          throw new Error(`staging replacement failed and rollback failed: ${error.message}; ${restoreError.message}`);
        }
      }
      throw error;
    }
    if (backupRoot) {
      try {
        rmSync(backupRoot, { recursive: true, force: true });
      } catch (error) {
        metadata.cleanupPending = {
          backupRoot,
          error: error.message,
        };
        try {
          writeCleanupPendingReceipt(targetAbs, backupRoot, metadata);
        } catch (receiptError) {
          // If no receipt location is writable, restore the old helper-owned
          // target instead of leaving a published target plus an untracked backup.
          try {
            const failedTarget = `${targetAbs}.cleanup-failed-${process.pid}-${Date.now()}`;
            renameSync(targetAbs, failedTarget);
            renameSync(backupRoot, targetAbs);
            rmSync(failedTarget, { recursive: true, force: true });
            backupRoot = null;
          } catch (restoreError) {
            throw new Error(`cleanup receipt write failed: ${receiptError.message}; restore failed: ${restoreError.message}`);
          }
          throw new Error(`cleanup receipt write failed: ${receiptError.message}; restored previous target`);
        }
      }
      backupRoot = null;
    }
    return metadata;
  } catch (error) {
    rmSync(tempRoot, { recursive: true, force: true });
    throw error;
  }
}

// ---------------------------------------------------------------------------
// CLI
// ---------------------------------------------------------------------------

const USAGE = [
  'usage: node prepare-compact-apk.mjs --gradle <build.gradle.kts> --source <native-libs-dir>',
  '         --stage <isolated-staging-dir> --strip <llvm-strip-path>',
  '         [--metadata <output.json>] [--dry-run]',
  '',
  'All paths are required (no default Release/cache path). No install/signing/adb.',
].join('\n');

function parseArgs(argv) {
  const options = { gradle: null, source: null, stage: null, strip: null, metadata: null, dryRun: false, help: false };
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const takeValue = () => {
      const value = argv[index + 1];
      if (!value || value.startsWith('--')) throw new Error(`missing value for ${arg}`);
      index += 1;
      return value;
    };
    switch (arg) {
      case '--gradle': options.gradle = takeValue(); break;
      case '--source': options.source = takeValue(); break;
      case '--stage': options.stage = takeValue(); break;
      case '--strip': options.strip = takeValue(); break;
      case '--metadata': options.metadata = takeValue(); break;
      case '--dry-run': options.dryRun = true; break;
      case '--help':
      case '-h': options.help = true; break;
      default: throw new Error(`unknown argument: ${arg}`);
    }
  }
  return options;
}

async function main(argv) {
  const options = parseArgs(argv);
  if (options.help) {
    console.log(USAGE);
    return;
  }
  for (const key of ['gradle', 'source', 'stage', 'strip']) {
    if (!options[key]) throw new Error(`missing required --${key}\n${USAGE}`);
  }
  const gradlePath = resolve(options.gradle);
  if (!existsSync(gradlePath)) throw new Error(`gradle file does not exist: ${gradlePath}`);

  const before = readFileSync(gradlePath, 'utf8');
  const patched = patchCompactPackagingDetailed(before);
  const gradleChanged = patched.content !== before;
  if (gradleChanged && !options.dryRun) writeFileSync(gradlePath, patched.content);

  const metadata = await stageStrippedNativeLibs(options.source, options.stage, options.strip);
  const summary = {
    gradle: {
      path: gradlePath,
      changed: gradleChanged,
      beforeSha256: sha256(Buffer.from(before)),
      afterSha256: sha256(Buffer.from(patched.content)),
      changes: patched.changes,
    },
    staging: {
      targetRoot: metadata.targetRoot,
      strippedFiles: metadata.strippedFiles,
      totals: metadata.totals,
    },
    noSizeGuarantee: true,
  };
  if (options.metadata) writeFileSync(resolve(options.metadata), `${JSON.stringify({ summary, metadata }, null, 2)}\n`);
  console.log(JSON.stringify(summary, null, 2));
}

const invokedDirectly = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;
if (invokedDirectly) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(`prepare-compact-apk: ${error.message}`);
    process.exitCode = 1;
  });
}
