import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, normalize, relative } from 'node:path';
import { REPO_ROOT } from '../cicd/lib/context.mjs';

function walkFiles(dir, { excludeDirs = new Set(), filter = () => true } = {}, out = []) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (excludeDirs.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      walkFiles(full, { excludeDirs, filter }, out);
    } else if (entry.isFile() && filter(full)) {
      out.push(full);
    }
  }
  return out;
}

const SKIP_DIRS = new Set(['.git', 'node_modules', 'target', 'vendor', '.build', 'dist', 'build', 'DerivedData']);

// Android manifest and capture admission.
const androidManifest = readFileSync(join(REPO_ROOT, 'platforms/android/app/src/main/AndroidManifest.xml'), 'utf8');
const receiverMatch = androidManifest.match(
  /<receiver\b[^>]*android:name="\.mainui\.capture\.NativeCapturedInsertionReceiver"[^>]*(\/>|>[\s\S]*?<\/receiver>)/,
);
assert.ok(receiverMatch, 'AndroidManifest.xml must declare .mainui.capture.NativeCapturedInsertionReceiver');
assert.ok(receiverMatch[0].includes('android:exported="false"'), 'NativeCapturedInsertionReceiver must be non-exported');
assert.ok(receiverMatch[0].includes('android:process=":accessibility"'), 'NativeCapturedInsertionReceiver must stay in :accessibility process');
assert.ok(!receiverMatch[0].includes('<intent-filter'), 'NativeCapturedInsertionReceiver must declare zero <intent-filter> children');

const androidCaptureFiles = walkFiles(
  join(REPO_ROOT, 'platforms/android/app/src/main/java/com/openless/app/mainui/capture'),
  { excludeDirs: SKIP_DIRS, filter: (p) => p.endsWith('.kt') || p.endsWith('.java') },
);
assert.ok(androidCaptureFiles.length > 0, 'expected Android capture Kotlin sources');
for (const file of androidCaptureFiles) {
  const src = readFileSync(file, 'utf8');
  assert.ok(
    !/SharedPreferences|getSharedPreferences/.test(src),
    `${relative(REPO_ROOT, file)} must use process-local admission registry, never SharedPreferences`,
  );
}

// ---------------------------------------------------------------------------
// Binary test fixture & vendored Wayland protocol checksum integrity
// ---------------------------------------------------------------------------
// Every native desktop package embeds the same brand files as the GUI.
const installer = JSON.parse(readFileSync(join(REPO_ROOT, 'apps/desktop/tauri.conf.json'), 'utf8'));
for (const icon of installer.bundle.icon) {
  const asset = join(REPO_ROOT, 'apps/desktop', icon);
  assert.equal(dirname(asset), join(REPO_ROOT, 'shared/assets/desktop'));
  assert.ok(statSync(asset).isFile(), icon);
}
assert.ok(!existsSync(join(REPO_ROOT, 'platforms/linux/host/packaging/icons')));
function hashFile(rel, algo) {
  return createHash(algo).update(readFileSync(join(REPO_ROOT, rel))).digest('hex');
}
assert.equal(
  hashFile('shared/assets/local-asr-test.wav', 'sha256'),
  '9d10e65c03be8cb3c4236f3f33fd6a76d9d341093aaec9e4423c132b44e09a38',
  'shared/assets/local-asr-test.wav must preserve its canonical test WAV checksum',
);
const duplicateWavs = ['apps', 'crates', 'platforms'].flatMap(dir => walkFiles(join(REPO_ROOT, dir), {
  excludeDirs: SKIP_DIRS,
  filter: (p) => p.endsWith('/local-asr-test.wav') || p.endsWith('\\local-asr-test.wav'),
})).map((p) => relative(REPO_ROOT, p).replaceAll('\\', '/'));
assert.deepEqual(
  duplicateWavs,
  [],
  `Unexpected duplicate local-asr-test.wav copy outside shared/assets/: ${duplicateWavs.join(', ')}`,
);
assert.equal(
  hashFile('platforms/linux/fcitx5-plugin/protocols/ext-data-control-v1.xml', 'md5'),
  'dbce6a71086f0a2eb675db5b84d9fd43',
  'vendored ext-data-control-v1.xml must match upstream wayland-protocols 1.49 checksum',
);

// ---------------------------------------------------------------------------
// CI wiring contract for contracts, arch, fail-closed FS check & ask-host
// ---------------------------------------------------------------------------
const ciYml = readFileSync(join(REPO_ROOT, '.github/workflows/ci.yml'), 'utf8');
assert.ok(
  ciYml.includes('node scripts/cicd/cli.mjs check core'),
  'ci.yml must run the shared Core and host checks',
);
assert.ok(
  ciYml.includes('node scripts/filesystem-native-crosscheck.mjs --host-only'),
  'ci.yml must run the fail-closed production filesystem check',
);
assert.ok(
  ciYml.includes('node scripts/cicd/cli.mjs check contracts'),
  'ci.yml must run ./build check contracts',
);
assert.ok(
  ciYml.includes('node scripts/cicd/cli.mjs check arch'),
  'ci.yml must run ./build check arch',
);

// ---------------------------------------------------------------------------
// Markdown relative link, heading-anchor, and anti-staleness enforcement
// ---------------------------------------------------------------------------
function listMarkdownFiles() {
  try {
    const files = execFileSync('git', [
      'ls-files', '--cached', '--others', '--exclude-standard', '-z', '--', '*.md',
    ], { cwd: REPO_ROOT, encoding: 'utf8' })
      .split('\0')
      // Published crate READMEs can reference upstream-only samples. Our own
      // patch notes and license notices remain subject to repository checks.
      .filter((rel) => rel && (!rel.split('/').includes('vendor') ||
        /\/(OPENLESS(?:_PATCH)?|NOTICE)\.md$/.test(rel)))
      .map((rel) => join(REPO_ROOT, rel))
      .filter((full) => existsSync(full));
    const localAgents = join(REPO_ROOT, 'AGENTS.md');
    if (existsSync(localAgents) && !files.includes(localAgents)) {
      files.push(localAgents);
    }
    return files;
  } catch {
    return walkFiles(REPO_ROOT, {
      excludeDirs: SKIP_DIRS,
      filter: (p) => p.endsWith('.md'),
    });
  }
}

const mdFiles = listMarkdownFiles();
assert.ok(mdFiles.length > 0, 'expected repository markdown files');

const headingCache = new Map();
function headingSlugsFor(filePath) {
  if (headingCache.has(filePath)) return headingCache.get(filePath);
  const slugs = new Set();
  const seen = new Map();
  let inFence = false;
  for (const line of readFileSync(filePath, 'utf8').split(/\r?\n/)) {
    if (/^\s*(`{3,}|~{3,})/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    for (const [, id] of line.matchAll(/<a\s+[^>]*?\b(?:id|name)=["']([^"']+)["']/gi)) {
      slugs.add(id.toLowerCase());
    }
    const m = line.match(/^#{1,6}\s+(.+?)\s*#*\s*$/);
    if (!m) continue;
    const raw = m[1]
      .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
      .replace(/[`*_~]/g, '')
      .trim()
      .toLowerCase();
    const base = raw
      .replace(/[^\p{L}\p{N}\s-]/gu, '')
      .trim()
      .replace(/\s+/g, '-')
      .replace(/-+/g, '-');
    if (!base) continue;
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    slugs.add(count === 0 ? base : `${base}-${count}`);
  }
  headingCache.set(filePath, slugs);
  return slugs;
}

const STALE_DOC_PATTERNS = [
  [/desktop-platform-isolation-contract\.test\.mjs/, 'deleted isolation contract script'],
  [/httpBridge\.test\.ts/, 'deleted httpBridge test'],
  [/package-linux-qt\.sh/, 'deleted Qt packaging script'],
  [/openless-tauri-shared/, 'deleted Tauri shared crate'],
  [/(?:macos|windows)\/src-tauri/, 'deleted macOS/Windows Tauri entry point'],
  [/\blinux\/web\b|\bweb\/src\/(?:main|voice_edit)\.rs/, 'deleted linux/web crate'],
  [/macos\/host\/Cargo\.toml/, 'deleted macos/host/Cargo.toml'],
  [/real_browser_scene_uses_the_frozen_input/, 'deleted browser-scene test'],
  [/\/data-win\/openless-cache\/agent\/scratch\//, 'machine-local agent scratch path'],
  [/\bRootObservedRecorder\b/, 'misnamed struct (actual: ObservedRecorder)'],
  [/\.\.\/src-tauri\/tauri\.conf\.json/, 'broken relative path (actual: ../../apps/desktop/tauri.conf.json)'],
];

const linkErrors = [];
const staleErrors = [];
function localReferences(line) {
  const links = /\[[^\]]*\]\(([^)]+)\)|<(?:a\b[^>]*?\bhref|img\b[^>]*?\bsrc)=["']([^"']+)["']/gi;
  const result = [];
  for (const [, markdown, html] of line.matchAll(links)) {
    const target = html ?? (markdown.match(/^\s*<([^>]+)>/)?.[1] ?? markdown.trim().split(/\s+/)[0]);
    if (target && !/^(?:https?:|mailto:|tel:|data:|\/\/)/i.test(target)) result.push(target);
  }
  return result;
}

assert.deepEqual(
  localReferences('[same](#section) ![alt](a.png) <img src="a b.png"> <a href="guide.md#setup"> [web](https://example.org)'),
  ['#section', 'a.png', 'a b.png', 'guide.md#setup'],
);

for (const mdPath of mdFiles) {
  const rel = relative(REPO_ROOT, mdPath).replaceAll('\\', '/');
  const lines = readFileSync(mdPath, 'utf8').split(/\r?\n/);
  let inFence = false;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*(`{3,}|~{3,})/.test(line)) {
      inFence = !inFence;
      continue;
    }
    if (!rel.startsWith('crates/core/src/')) {
      for (const [re, reason] of STALE_DOC_PATTERNS) {
        if (re.test(line)) {
          staleErrors.push(`${rel}:${i + 1}: ${reason}`);
        }
      }
    }
    if (inFence) continue;
    for (const rawTarget of localReferences(line)) {
      const [pathPart, fragment = ''] = rawTarget.split('#', 2);
      const anchor = decodeURIComponent(fragment);
      const file = decodeURIComponent(pathPart.split('?', 1)[0]);
      const base = file.startsWith('/') ? REPO_ROOT : dirname(mdPath);
      const resolved = file ? normalize(join(base, file)) : mdPath;
      if (!existsSync(resolved)) {
        linkErrors.push(`${rel}:${i + 1}: broken link "${rawTarget}"`);
        continue;
      }
      if (anchor && resolved.endsWith('.md') && statSync(resolved).isFile()) {
        const slugs = headingSlugsFor(resolved);
        if (!slugs.has(anchor.toLowerCase())) {
          linkErrors.push(`${rel}:${i + 1}: broken anchor "#${anchor}" in "${rawTarget}"`);
        }
      }
    }
  }
}

// The native descriptor contract is already verified against the Rust catalog.
// Keep first-run instructions usable without coupling a Rust unit test to the checkout.
const providerCatalog = JSON.parse(readFileSync(join(REPO_ROOT, 'crates/core/tests/fixtures/provider-descriptors.json'), 'utf8'));
for (const suffix of ['.zh', '']) {
  const file = 'docs/guides/first-time-setup' + suffix + '.md';
  const guide = readFileSync(join(REPO_ROOT, file), 'utf8');
  for (const { consoleLinks, endpointPresets, defaultModel, defaultEndpoint } of providerCatalog) {
    if (!consoleLinks) continue;
    const { apiKeyUrl, activationUrl, legacyConsoleUrl, docsUrl, docsUrlEn } = consoleLinks;
    const links = [apiKeyUrl, activationUrl, legacyConsoleUrl, suffix ? docsUrl : (docsUrlEn ?? docsUrl)];
    for (const preset of endpointPresets ?? []) links.push(preset.modelsUrl);
    for (const value of [...links, defaultModel, defaultEndpoint].filter(Boolean)) {
      assert.ok(guide.includes(value), file + ' is missing ' + value + ' from the provider catalog');
    }
  }
}

function buildCommands(locale) {
  const file = join(REPO_ROOT, 'docs/development/building' + locale + '.md');
  const text = readFileSync(file, 'utf8');
  return new Set([...text.matchAll(/(?:^|`)(\.\/build [^`\r\n]+)(?=`|$)/gm)].map(m => m[1].trim()));
}

const commands = buildCommands('');
assert.ok(commands.has('./build local'), 'Build guide must cover isolated local builds');
assert.deepEqual(buildCommands('.zh'), commands, 'English and Chinese build commands differ');

assert.deepEqual(linkErrors, [], `Broken markdown links/anchors:\n${linkErrors.join('\n')}`);
assert.deepEqual(staleErrors, [], `Stale/deleted artifact references in markdown:\n${staleErrors.join('\n')}`);

console.log(`repo-docs-and-boundaries-contract.test.mjs passed (${mdFiles.length} markdown files verified)`);
