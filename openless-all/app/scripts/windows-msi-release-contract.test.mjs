import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const smokeSource = readFileSync(
  new URL('../../windows/scripts/windows-ime-install-smoke.ps1', import.meta.url),
  'utf8',
);
const wixSource = readFileSync(
  new URL('../../windows/wix/openless-ime.wxs', import.meta.url),
  'utf8',
);
assert.match(
  wixSource,
  /Custom Action="UnregisterOpenLessImeX86"[\s\S]*?CDATA\[Installed\]/,
  'MSI must unregister the x86 TSF DLL during uninstall as well as upgrade',
);
assert.match(
  wixSource,
  /Custom Action="UnregisterOpenLessImeX64"[\s\S]*?CDATA\[Installed\]/,
  'MSI must unregister the x64 TSF DLL during uninstall as well as upgrade',
);
assert.doesNotMatch(
  wixSource,
  /UnregisterOpenLessIme(?:X86|X64)[\s\S]*?CDATA\[Installed AND NOT REMOVE\]/,
  'MSI uninstall must not skip TSF registration cleanup when REMOVE=ALL',
);
assert.match(smokeSource, /\[string\]\$InstallerLogPath/);
assert.match(smokeSource, /\/LOG=`"\$InstallerLogPath`"/);
assert.match(smokeSource, /\[diagnostic\] NSIS log path present:/);
assert.match(smokeSource, /Get-Content -LiteralPath \$InstallerLogPath -Tail 200/);
assert.match(
  smokeSource,
  /Get-ChildItem -LiteralPath \$directory -Filter 'openless-ime-install-diagnostic\.ndjson'/,
);
assert.match(smokeSource, /\[diagnostic\] NSIS stage markers/);
assert.match(smokeSource, /Get-Content -LiteralPath \$marker\.FullName -Tail 200/);
assert.match(smokeSource, /\[int\[\]\]\$SuccessExitCodes = @\(0\)/);
assert.match(smokeSource, /\$process.ExitCode -notin \$SuccessExitCodes/);
assert.match(smokeSource, /-Label "MSI install" -SuccessExitCodes @\(0, 3010\)/);
assert.match(smokeSource, /-Label "MSI uninstall" -SuccessExitCodes @\(0, 3010\)/);
assert.doesNotMatch(smokeSource, /-Label "NSIS (?:install|uninstall)" -SuccessExitCodes/);
assert.ok(
  smokeSource.indexOf('$installRoot = Assert-OpenLessImeInstalled') >
    smokeSource.indexOf('-Label "MSI install"'),
);
if (process.platform === 'win32') {
  const runtime = spawnSync(
    'powershell.exe',
    [
      '-NoProfile',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      fileURLToPath(
        new URL('../../windows/scripts/windows-ime-install-smoke.test.ps1', import.meta.url),
      ),
    ],
    { encoding: 'utf8' },
  );
  assert.equal(runtime.status, 0, runtime.stdout + runtime.stderr);
  console.log(runtime.stdout.trim());
}
const schema = JSON.parse(
  readFileSync(
    new URL('../node_modules/@tauri-apps/cli/config.schema.json', import.meta.url),
    'utf8',
  ),
);
assert.ok(schema.definitions.WixConfig.properties.version.type.includes('string'));
console.log('windows-msi-release-contract.test.mjs passed');
