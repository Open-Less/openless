import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';
if (process.platform !== 'darwin' || process.env.OPENLESS_SKIP_NATIVE_COMPILATION === '1') {
  console.log('AppKit guide tests run on macOS');
} else {
  const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const scratch = mkdtempSync(join(tmpdir(), 'openless-guide-test-'));
  const output = join(scratch, 'guide-test');
  try {
    execFileSync(
      'xcrun',
      [
        'clang',
        '-fobjc-arc',
        '-Werror',
        '-Wno-deprecated-declarations',
        '-framework',
        'AppKit',
        '-framework',
        'ApplicationServices',
        join(repoRoot, 'platforms/macos/host/tests/accessibility-guide.m'),
        '-o',
        output,
      ],
      { stdio: 'inherit' },
    );
    // Hosted Mac builds also exercise a nonactivating panel in both appearances.
    const screenshots = process.env.OPENLESS_GUIDE_OUTPUT;
    execFileSync(output, screenshots ? [screenshots] : [], { stdio: 'inherit' });
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}
