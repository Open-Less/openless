import { mkdirSync, mkdtempSync, rmSync, statSync } from 'node:fs';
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
    // Hosted Mac builds exercise both flows, both languages and both appearances.
    const screenshots = process.env.OPENLESS_GUIDE_OUTPUT;
    if (screenshots) mkdirSync(screenshots, { recursive: true });
    execFileSync(output, screenshots ? [screenshots] : [], { stdio: 'inherit' });
    if (screenshots) {
      const expected = [
        'NSAppearanceNameAqua.png',
        'NSAppearanceNameDarkAqua.png',
        'legacy-en-NSAppearanceNameAqua.png',
        'legacy-en-NSAppearanceNameDarkAqua.png',
        'legacy-zh-NSAppearanceNameAqua.png',
        'legacy-zh-NSAppearanceNameDarkAqua.png',
        'scoped-en-NSAppearanceNameAqua.png',
        'scoped-en-NSAppearanceNameDarkAqua.png',
        'scoped-zh-NSAppearanceNameAqua.png',
        'scoped-zh-NSAppearanceNameDarkAqua.png',
        'scoped-zh-granted-NSAppearanceNameAqua.png',
        'scoped-zh-granted-NSAppearanceNameDarkAqua.png',
      ];
      for (const name of expected) {
        if (statSync(join(screenshots, name)).size <= 0) {
          throw new Error(`Empty accessibility guide screenshot: ${name}`);
        }
      }
    }
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}
