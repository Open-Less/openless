import { readdir, readFile } from 'node:fs/promises';
import { access, constants } from 'node:fs/promises';
import { extname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

// The Tauri shell no longer ships a Linux desktop target: Linux runs the egui
// host in `openless-all/linux/egui`. This contract keeps that split from
// drifting back — a Linux-only cfg block, a Linux-only dependency, or a Linux
// branch in the React frontend would silently re-grow an unsupported target.
//
// Kept on purpose (so the checks below stay narrow):
//   - Each desktop host rejects non-native targets at its crate root.
//   - i18n platform descriptions may legitimately say "Windows / Linux"
//     because Linux users still run the product through the egui host.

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
let rustFiles = 0;
for (const platform of ['macos', 'windows']) {
  const host = new URL(`../../${platform}/src-tauri/`, import.meta.url);
  for (const file of await collect(fileURLToPath(new URL('src', host)), new Set(['.rs']))) {
    rustFiles += 1;
    if (/target_os\s*=\s*"linux"/.test(await readFile(file, 'utf8'))) {
      failures.push(`${file}: Linux cfg branch`);
    }
  }
  const manifest = await readFile(new URL('Cargo.toml', host), 'utf8');
  if (/\[target\..*cfg\(target_os\s*=\s*"linux"\)/.test(manifest)) {
    failures.push(`${platform}: declares a Linux target dependency table`);
  }
  for (const forbidden of ['wayland-scanner', 'linux-native-sync-persistent']) {
    if (manifest.includes(forbidden)) failures.push(`${platform}: still references ${forbidden}`);
  }
  const patchEntries = (manifest.split('[patch.crates-io]')[1] ?? '')
    .split(/^\[/m)[0]
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith('#'));
  if (
    patchEntries.join('\n') !==
    'tauri-runtime-wry = { path = "../../app/vendor/tauri-runtime-wry" }'
  ) {
    failures.push(`${platform}: unapproved crates.io patch`);
  }
  const libSource = await readFile(new URL('src/lib.rs', host), 'utf8');
  if (
    !new RegExp(`#\\[cfg\\(not\\(target_os = "${platform}"\\)\\)\\]\\s*compile_error!\\(`).test(
      libSource,
    )
  ) {
    failures.push(`${platform}: the native target compile_error! guard is missing`);
  }
}
try {
  await access(new URL('../vendor/wayland-scanner', import.meta.url), constants.F_OK);
  failures.push('vendor/wayland-scanner: Linux-only vendored patch is still present');
} catch {
  // absent, as expected
}

// ── 3. React: no Linux branch (i18n copy is excluded, see the header) ────────
const reactFiles = await collect(reactSrc, new Set(['.ts', '.tsx']), {
  skip: (path) => /[/\\]i18n[/\\]/.test(path),
});
for (const file of reactFiles) {
  if (file.endsWith('.test.ts') || file.endsWith('.test.tsx')) continue;
  const source = await readFile(file, 'utf8');
  for (const pattern of [/LINUX_TITLEBAR_HEIGHT/, /ol-linux-/, /['"]linux['"]/]) {
    const match = source.match(pattern);
    if (match) failures.push(`${file}: React still branches on Linux (${match[0]})`);
  }
}

if (failures.length) {
  throw new Error(`Tauri Linux-free contract failed:\n${failures.join('\n')}`);
}

console.log(
  `tauri-linux-free-contract.test.mjs passed (${rustFiles} rust files, ${reactFiles.length} react files)`,
);
