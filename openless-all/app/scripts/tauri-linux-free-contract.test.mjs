import { access, constants, readdir, readFile } from 'node:fs/promises';
import { basename, extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

// Tauri no longer ships a Linux desktop target. Its compile_error! guard in
// src-tauri/src/lib.rs intentionally rejects accidental Linux builds.
// The separate Linux web host runs the shared React UI through Qt or GTK.
// Shared UI may use host and capability helpers; i18n can name Linux directly.
const tauriSrc = fileURLToPath(new URL('../src-tauri/src', import.meta.url));
const reactSrc = fileURLToPath(new URL('../src', import.meta.url));
const failures = [];

async function collect(dir, extensions, { skip = () => false } = {}) {
  const entries = await readdir(dir, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    if (entry.name === 'target' || entry.name === 'node_modules') continue;
    const child = join(dir, entry.name);
    if (skip(child)) continue;
    if (entry.isDirectory()) files.push(...(await collect(child, extensions, { skip })));
    else if (extensions.has(extname(entry.name))) files.push(child);
  }
  return files;
}

// ── 1. Rust: no Linux cfg branches beyond the compile_error! guard ──────────
const rustFiles = await collect(tauriSrc, new Set(['.rs']));
for (const file of rustFiles) {
  const source = await readFile(file, 'utf8');
  const lines = source.split('\n');
  lines.forEach((line, index) => {
    const normalized = line.trim();
    if (!normalized.includes('target_os = "linux"')) return;
    const isGuard =
      basename(file) === 'lib.rs' &&
      /^#\[cfg\(target_os = "linux"\)\]$/.test(normalized) &&
      lines.slice(index, index + 3).some((entry) => entry.includes('compile_error!'));
    if (!isGuard) failures.push(`${file}:${index + 1}: Linux cfg branch`);
  });
  if (/#!?\[cfg_attr\(target_os = "linux"/.test(source)) {
    failures.push(`${file}: still suppresses dead code with a Linux cfg_attr`);
  }
}

// ── 2. Cargo manifest: no Linux target deps, no Linux-only patch ─────────────
const manifest = await readFile(new URL('../src-tauri/Cargo.toml', import.meta.url), 'utf8');
if (/\[target\..*cfg\(target_os = "linux"\)/.test(manifest)) {
  failures.push('src-tauri/Cargo.toml: declares a Linux target dependency table');
}
for (const forbidden of ['wayland-scanner', 'linux-native-sync-persistent']) {
  if (manifest.includes(forbidden)) {
    failures.push(`src-tauri/Cargo.toml: still references ${forbidden}`);
  }
}
// Allow only the Windows target ownership patch, not the retired Linux stack.
let inPatch = false;
const patchEntries = [];
for (const raw of manifest.split('\n')) {
  const line = raw.trim();
  if (line.startsWith('[')) inPatch = line === '[patch.crates-io]';
  else if (inPatch && line && !line.startsWith('#')) patchEntries.push(line);
}
if (
  patchEntries.length !== 1 ||
  patchEntries[0] !== 'tauri-runtime-wry = { path = "vendor/tauri-runtime-wry" }'
) {
  failures.push('src-tauri/Cargo.toml: unapproved crates.io patch');
}
try {
  await access(new URL('../src-tauri/vendor/wayland-scanner', import.meta.url), constants.F_OK);
  failures.push('src-tauri/vendor/wayland-scanner: Linux-only vendored patch is still present');
} catch {
  // absent, as expected
}

// ── 3. React: Linux branches must go through the capability layer ───────────
// Keep Linux literals in the host/capability layer and existing platform
// selectors. Shared components use the helpers rather than repeating checks.
// No file may revive the old custom Linux title bar.
const ALLOWED_LINUX_FILES = new Set([
  'runtime/environment.ts', // 宿主检测
  'runtime/platform.ts', // 平台能力
  'runtime/transport.ts', // 选择原生传输层
  'runtime/domain-events.ts', // 选择域事件来源
  'preview/profiles.ts', // 补全平台类型
  'app/shell/WindowChrome.tsx', // 使用原生窗口装饰
  'features/settings/shell/navigation.ts', // 按平台筛选设置页
  'features/input/RecordingInputSection.tsx', // 按平台筛选录音功能
]);
const reactFiles = await collect(reactSrc, new Set(['.ts', '.tsx']), {
  skip: (path) => /[/\\]i18n[/\\]/.test(path),
});
for (const file of reactFiles) {
  if (file.endsWith('.test.ts') || file.endsWith('.test.tsx')) continue;
  const relative = file.slice(reactSrc.length + 1).split(/[/\\]/).join('/');
  const source = await readFile(file, 'utf8');
  const patterns = [/LINUX_TITLEBAR_HEIGHT/, /ol-linux-/];
  if (!ALLOWED_LINUX_FILES.has(relative)) patterns.push(/['"]linux['"]/);
  for (const pattern of patterns) {
    const match = source.match(pattern);
    if (match) failures.push(`${relative}: unexpected Linux-specific code (${match[0]})`);
  }
}

// ── 4. The guard itself must stay meaningful ────────────────────────────────
const libSource = await readFile(new URL('../src-tauri/src/lib.rs', import.meta.url), 'utf8');
if (!/compile_error!\(\s*"Tauri 版已不再支持 Linux 桌面/.test(libSource)) {
  failures.push('src-tauri/src/lib.rs: the Linux compile_error! guard is missing');
}

if (failures.length) {
  throw new Error(`Tauri Linux-free contract failed:\n${failures.join('\n')}`);
}

console.log(
  `tauri-linux-free-contract.test.mjs passed (${rustFiles.length} rust files, ${reactFiles.length} react files)`,
);
