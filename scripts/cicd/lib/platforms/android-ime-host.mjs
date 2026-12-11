import { copyFileSync, mkdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { ANDROID_ROOT, TAURI_ROOT, runCommand } from '../context.mjs';

// Rime JNI resolves the Registry exports from this host with dlopen/dlsym. Cargo
// check emits no shared library, and the instrumentation build skips Tauri's
// rustBuild task, so build and stage the native host explicitly before Gradle.
export function stageAndroidImeHost({
  env = process.env,
  dryRun = false,
  run = runCommand,
  copy = copyFileSync,
  mkdir = mkdirSync,
} = {}) {
  const manifest = join(ANDROID_ROOT, 'rust', 'Cargo.toml');
  const target = 'x86_64-linux-android';
  run('cargo', ['build', '--locked', '--manifest-path', manifest, '--target', target, '--lib'], {
    env, dryRun, title: 'Build Android IME Registry host (x86_64)',
  });
  const metadata = run('cargo', ['metadata', '--no-deps', '--format-version', '1', '--manifest-path', manifest], {
    env, dryRun, capture: true,
  });
  if (dryRun) return;
  // Cargo is the authority for target_directory, including inherited configuration
  // and CARGO_TARGET_DIR. Never replace the caller's target directory.
  const targetDir = JSON.parse(metadata.stdout).target_directory;
  const destination = join(TAURI_ROOT, 'gen/android/app/src/main/jniLibs/x86_64/libopenless_lib.so');
  mkdir(dirname(destination), { recursive: true });
  copy(join(targetDir, target, 'debug/libopenless_lib.so'), destination);
}
