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

// ---------------------------------------------------------------------------
// 1. Host composition roots must explicitly install the native filesystem port
// ---------------------------------------------------------------------------
const hostRoots = [
  { file: 'openless-all/desktop/src/main.rs', call: 'filesystem::install()', before: 'UsageLedger::at_data_dir' },
  { file: 'openless-all/android/rust/src/lib.rs', call: 'filesystem::install()' },
  { file: 'openless-all/harmony/rust/src/lib.rs', call: 'filesystem::install()' },
  { file: 'openless-all/linux/host/src/backend.rs', call: 'filesystem::install()', before: 'UsageLedger::at_data_dir' },
  { file: 'openless-all/ios/CoreHost/src/lib.rs', call: 'host_filesystem::install()' },
];

for (const root of hostRoots) {
  const full = join(REPO_ROOT, root.file);
  if (root.optional && !existsSync(full)) continue;
  const src = readFileSync(full, 'utf8');
  const installIdx = src.indexOf(root.call);
  assert.ok(installIdx >= 0, `${root.file} must install native filesystem port via ${root.call}`);
  if (root.before) {
    const beforeIdx = src.indexOf(root.before);
    assert.ok(
      beforeIdx < 0 || installIdx < beforeIdx,
      `${root.file} must call ${root.call} before ${root.before}`,
    );
  }
}

// ---------------------------------------------------------------------------
// 2. `test-filesystem` must NEVER appear in production Cargo [dependencies]
// ---------------------------------------------------------------------------
const cargoTomls = [
  ...(existsSync(join(REPO_ROOT, 'Cargo.toml')) ? [join(REPO_ROOT, 'Cargo.toml')] : []),
  ...['crates', 'apps', 'platforms', 'openless-all'].flatMap((dir) =>
    walkFiles(join(REPO_ROOT, dir), {
      excludeDirs: SKIP_DIRS,
      filter: (p) => p.endsWith('/Cargo.toml') || p.endsWith('\\Cargo.toml'),
    }),
  ),
];
assert.ok(cargoTomls.length >= 10, 'expected workspace Cargo.toml manifests');

for (const manifestPath of cargoTomls) {
  const rel = relative(REPO_ROOT, manifestPath).replaceAll('\\', '/');
  const lines = readFileSync(manifestPath, 'utf8').split(/\r?\n/);
  let section = '';
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].replace(/#.*$/, '').trim();
    if (!line) continue;
    const secMatch = line.match(/^\[([^\]]+)\]$/);
    if (secMatch) {
      section = secMatch[1].trim();
      continue;
    }
    if (!line.includes('test-filesystem')) continue;
    const isCoreFeatureDef =
      rel.endsWith('openless-core/Cargo.toml') &&
      section === 'features' &&
      line.startsWith('test-filesystem');
    const isDevDep = section.includes('dev-dependencies');
    assert.ok(
      isCoreFeatureDef || isDevDep,
      `${rel}:${i + 1} enables test-filesystem outside [dev-dependencies] (in [${section}])`,
    );
  }
}

// ---------------------------------------------------------------------------
// 3. Banned legacy renderers & ML frameworks in core/desktop manifests
// ---------------------------------------------------------------------------
const BANNED_CRATES = ['wry', 'tauri', 'webkit2gtk', 'webview2-com', 'egui', 'eframe', 'candle', 'whisper-rs', 'cudarc'];
for (const rel of [
  'Cargo.toml',
  'openless-all/app/crates/openless-core/Cargo.toml',
  'openless-all/desktop/Cargo.toml',
  'openless-all/desktop/linux/Cargo.toml',
  'openless-all/desktop/ui/Cargo.toml',
]) {
  const full = join(REPO_ROOT, rel);
  assert.ok(existsSync(full), `expected manifest ${rel}`);
  const text = readFileSync(full, 'utf8');
  for (const crate of BANNED_CRATES) {
    const depRe = new RegExp(`^\\s*${crate.replace('-', '[-_]')}\\s*=`, 'm');
    assert.ok(!depRe.test(text), `${rel} must not depend on banned crate ${crate}`);
  }
}

// ---------------------------------------------------------------------------
// 4. Android manifest & capture admission invariants
// ---------------------------------------------------------------------------
const androidManifest = readFileSync(join(REPO_ROOT, 'openless-all/android/app/src/main/AndroidManifest.xml'), 'utf8');
const receiverMatch = androidManifest.match(
  /<receiver\b[^>]*android:name="\.mainui\.capture\.NativeCapturedInsertionReceiver"[^>]*(\/>|>[\s\S]*?<\/receiver>)/,
);
assert.ok(receiverMatch, 'AndroidManifest.xml must declare .mainui.capture.NativeCapturedInsertionReceiver');
assert.ok(receiverMatch[0].includes('android:exported="false"'), 'NativeCapturedInsertionReceiver must be non-exported');
assert.ok(receiverMatch[0].includes('android:process=":accessibility"'), 'NativeCapturedInsertionReceiver must stay in :accessibility process');
assert.ok(!receiverMatch[0].includes('<intent-filter'), 'NativeCapturedInsertionReceiver must declare zero <intent-filter> children');

const androidCaptureFiles = walkFiles(
  join(REPO_ROOT, 'openless-all/android/app/src/main/java/com/openless/app/mainui/capture'),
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
// 5. Binary test fixture & vendored Wayland protocol checksum integrity
// ---------------------------------------------------------------------------
// Every native desktop package embeds the same brand files as the GUI.
const installer = JSON.parse(readFileSync(join(REPO_ROOT, 'openless-all/desktop/tauri.conf.json'), 'utf8'));
for (const icon of installer.bundle.icon) {
  const asset = join(REPO_ROOT, 'openless-all/desktop', icon);
  assert.equal(dirname(asset), join(REPO_ROOT, 'shared/assets/desktop'));
  assert.ok(statSync(asset).isFile(), icon);
}
assert.ok(!existsSync(join(REPO_ROOT, 'openless-all/linux/host/packaging/icons')));
function hashFile(rel, algo) {
  return createHash(algo).update(readFileSync(join(REPO_ROOT, rel))).digest('hex');
}
assert.equal(
  hashFile('shared/assets/local-asr-test.wav', 'sha256'),
  '9d10e65c03be8cb3c4236f3f33fd6a76d9d341093aaec9e4423c132b44e09a38',
  'shared/assets/local-asr-test.wav must preserve its canonical test WAV checksum',
);
const duplicateWavs = walkFiles(join(REPO_ROOT, 'openless-all'), {
  excludeDirs: SKIP_DIRS,
  filter: (p) => p.endsWith('/local-asr-test.wav') || p.endsWith('\\local-asr-test.wav'),
}).map((p) => relative(REPO_ROOT, p).replaceAll('\\', '/'));
assert.deepEqual(
  duplicateWavs,
  [],
  `Unexpected duplicate local-asr-test.wav copy outside shared/assets/: ${duplicateWavs.join(', ')}`,
);
assert.equal(
  hashFile('openless-all/linux/fcitx5-plugin/protocols/ext-data-control-v1.xml', 'md5'),
  'dbce6a71086f0a2eb675db5b84d9fd43',
  'vendored ext-data-control-v1.xml must match upstream wayland-protocols 1.49 checksum',
);

// ---------------------------------------------------------------------------
// 6. CI wiring contract for contracts, arch, fail-closed FS check & ask-host
// ---------------------------------------------------------------------------
const ciYml = readFileSync(join(REPO_ROOT, '.github/workflows/ci.yml'), 'utf8');
assert.ok(
  ciYml.includes('cargo test --locked -p openless-core -p openless-ask-host'),
  'ci.yml must run openless-ask-host unit tests with the shared Core suite',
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
// 7. Markdown relative link, heading-anchor, and anti-staleness enforcement
// ---------------------------------------------------------------------------
function listMarkdownFiles() {
  try {
    const tracked = execFileSync('git', ['ls-files', '*.md'], { cwd: REPO_ROOT, encoding: 'utf8' })
      .split(/\r?\n/)
      // Published crate READMEs can reference upstream-only samples. Our own
      // patch notes and license notices remain subject to repository checks.
      .filter((rel) => rel && (!rel.split('/').includes('vendor') ||
        /\/(OPENLESS(?:_PATCH)?|NOTICE)\.md$/.test(rel)))
      .map((rel) => join(REPO_ROOT, rel))
      .filter((full) => existsSync(full));
    const localAgents = join(REPO_ROOT, 'AGENTS.md');
    if (existsSync(localAgents) && !tracked.includes(localAgents)) {
      tracked.push(localAgents);
    }
    return tracked;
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
  [/\.\.\/src-tauri\/tauri\.conf\.json/, 'broken relative path (actual: ../../desktop/tauri.conf.json)'],
];

const linkErrors = [];
const staleErrors = [];
const linkRe = /(?<!!)\[[^\]]*\]\(([^)]+)\)/g;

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
    if (!rel.startsWith('openless-all/app/crates/openless-core/src/')) {
      for (const [re, reason] of STALE_DOC_PATTERNS) {
        if (re.test(line)) {
          staleErrors.push(`${rel}:${i + 1}: ${reason}`);
        }
      }
    }
    if (inFence) continue;
    for (const match of line.matchAll(linkRe)) {
      const rawTarget = match[1].trim().split(/\s+/)[0].replace(/^<|>$/g, '');
      if (!rawTarget || /^(https?:|mailto:|tel:|data:|#)/.test(rawTarget)) continue;
      const hashIdx = rawTarget.indexOf('#');
      const pathPart = hashIdx >= 0 ? rawTarget.slice(0, hashIdx) : rawTarget;
      const anchor = hashIdx >= 0 ? decodeURIComponent(rawTarget.slice(hashIdx + 1)) : '';
      const resolved = normalize(join(dirname(mdPath), pathPart));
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

assert.deepEqual(linkErrors, [], `Broken markdown links/anchors:\n${linkErrors.join('\n')}`);
assert.deepEqual(staleErrors, [], `Stale/deleted artifact references in markdown:\n${staleErrors.join('\n')}`);

console.log(`repo-docs-and-boundaries-contract.test.mjs passed (${mdFiles.length} markdown files verified)`);
