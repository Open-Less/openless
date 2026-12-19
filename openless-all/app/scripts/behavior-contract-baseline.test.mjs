import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { REPO_ROOT } from '../../../scripts/cicd/lib/context.mjs';

const PNG_MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

function walkFiles(dir, predicate, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      walkFiles(full, predicate, out);
    } else if (entry.isFile() && predicate(full)) {
      out.push(full);
    }
  }
  return out;
}

// 1. Linux packaging icon contract
const linuxIconsDir = join(REPO_ROOT, 'openless-all/linux/host/packaging/icons');
const requiredLinuxIcons = ['32x32.png', '64x64.png', '128x128.png', '128x128@2x.png', 'icon.png'];
for (const icon of requiredLinuxIcons) {
  const full = join(linuxIconsDir, icon);
  assert.ok(existsSync(full), `missing required Linux icon: ${icon}`);
  const header = readFileSync(full).subarray(0, 8);
  assert.ok(header.equals(PNG_MAGIC), `Linux icon ${icon} must be a valid PNG`);
}

// 2. Android required asset contract
const wordmarkPng = join(REPO_ROOT, 'openless-all/android/assets/openless_wordmark.png');
assert.ok(existsSync(wordmarkPng), 'missing required Android wordmark PNG');
const imeServiceSrc = readFileSync(
  join(REPO_ROOT, 'openless-all/android/kotlin/OpenLessImeService.kt'),
  'utf8',
);
assert.ok(
  imeServiceSrc.includes('openless_wordmark.png'),
  'OpenLessImeService.kt must load openless_wordmark.png',
);
for (const density of ['mdpi', 'hdpi', 'xhdpi', 'xxhdpi', 'xxxhdpi']) {
  const launcher = join(
    REPO_ROOT,
    `openless-all/android/app/src/main/res/mipmap-${density}/ic_launcher.png`,
  );
  assert.ok(existsSync(launcher), `missing Android launcher icon for ${density}`);
}

// 3. Harmony $r('app.media.*') resource contract
const harmonyEtsFiles = walkFiles(join(REPO_ROOT, 'openless-all/harmony/entry/src/main/ets'), (p) =>
  p.endsWith('.ets'),
);
const harmonyBaseMediaDir = join(
  REPO_ROOT,
  'openless-all/harmony/entry/src/main/resources/base/media',
);
const harmonyMediaBasenames = new Set(
  readdirSync(harmonyBaseMediaDir).map((name) => name.replace(/\.[^.]+$/, '')),
);
const referencedMedia = new Set();
for (const file of harmonyEtsFiles) {
  const src = readFileSync(file, 'utf8');
  for (const match of src.matchAll(/\$r\(\s*['"]app\.media\.([a-zA-Z0-9_]+)['"]\s*\)/g)) {
    referencedMedia.add(match[1]);
  }
}
assert.ok(referencedMedia.size > 0, 'expected Harmony media resource references');
for (const mediaName of referencedMedia) {
  assert.ok(
    harmonyMediaBasenames.has(mediaName),
    `Harmony referenced media app.media.${mediaName} missing from base/media`,
  );
}

// 4. App public runtime asset contract
for (const rel of ['AppIcon.png', 'startup.js', 'licenses/rare-ui-LICENSE.txt']) {
  assert.ok(
    existsSync(join(REPO_ROOT, 'openless-all/app/public', rel)),
    `missing required app/public asset: ${rel}`,
  );
}

// 5. package.json script path contract
const appDir = join(REPO_ROOT, 'openless-all/app');
const pkg = JSON.parse(readFileSync(join(appDir, 'package.json'), 'utf8'));
for (const [name, command] of Object.entries(pkg.scripts)) {
  for (const match of command.matchAll(/\b(?:node|tsx)\s+([^\s&|;]+)/g)) {
    const scriptPath = resolve(appDir, match[1]);
    assert.ok(
      existsSync(scriptPath),
      `package.json script "${name}" references missing file ${match[1]}`,
    );
  }
}

// 6. Active frontend export & data contracts
const syncDisclosure = JSON.parse(
  readFileSync(join(appDir, 'shared/sync-disclosure.json'), 'utf8'),
);
assert.ok(
  syncDisclosure['zh-CN'] && syncDisclosure.en,
  'sync-disclosure.json must keep zh-CN and en',
);

const exportContracts = [
  ['src/ui/controls/Slider.tsx', /export function SolidSlider\b/],
  ['src/lib/ipc/hotkeys.ts', /export async function getHotkeyCapability\b/],
  ['src/lib/ipc/remote-server.ts', /export function setRemoteLocale\b/],
  [
    'src/features/vocabulary-learning/VocabSuggestionCard.tsx',
    /export function VocabCorrectionRow\b/,
  ],
  [
    'src/features/settings/sections/AskEntrySettingsSection.tsx',
    /export function IntentRoutingSection\b/,
  ],
  ['src/api/permissions.ts', /export \* from '\.\.\/lib\/ipc\/permissions'/],
  ['src/api/permissions.ts', /\bgetAndroidOverlayStatus\b/],
  ['src/api/permissions.ts', /\brequestAndroidOverlayPermission\b/],
  ['src/api/permissions.ts', /\bgetAndroidAccessibilityStatus\b/],
  ['src/api/permissions.ts', /\brequestAndroidAccessibilityPermission\b/],
];
for (const [rel, pattern] of exportContracts) {
  const src = readFileSync(join(appDir, rel), 'utf8');
  assert.match(src, pattern, `${rel} must preserve active export matching ${pattern}`);
}

console.log(
  `behavior-contract-baseline.test.mjs passed (${referencedMedia.size} Harmony media refs, ${exportContracts.length} export contracts verified)`,
);
