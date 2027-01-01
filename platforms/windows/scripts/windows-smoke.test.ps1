# Portable contracts. No executable, desktop input, registry or native vault required.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-smoke.ps1')

foreach ($file in Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*.ps1') {
  $tokens = $null
  $errors = $null
  [Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$tokens, [ref]$errors) | Out-Null
  if ($errors.Count) { throw ($errors | Out-String) }
}

function Read-IdentityFixture($Text) {
  $stream = [IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes($Text))
  try { Read-SmokeIdentity $stream } finally { $stream.Dispose() }
}

$id = [guid]::NewGuid().ToString()
$bundle = "com.openless.verify.$id"
$directory = "OpenLess Verify $id"
$probe = '[microphone] recording access: '
foreach ($invalid in @('com.openless.app', "$probe $bundle", "$probe $directory", "$bundle $directory", "$probe $bundle OpenLess Verify $([guid]::NewGuid())")) {
  try {
    Read-IdentityFixture $invalid
    throw "Accepted invalid build $invalid"
  } catch {
    if ($_.Exception.Message -notlike 'Refusing executable*') { throw }
  }
}
$identity = Read-IdentityFixture (('x' * (1048576 - 9)) + "$bundle $directory $probe")
if ($identity.Directory -cne $directory -or $identity.Bundle -cne $bundle) { throw 'Wrong build identity' }

$hostRoot = Join-Path ([IO.Path]::GetTempPath()) ("smoke-contract-" + [guid]::NewGuid())
$before = @{}
try {
  foreach ($name in @('USERPROFILE','APPDATA','LOCALAPPDATA','OPENLESS_DATA_DIR')) {
    $before[$name] = [Environment]::GetEnvironmentVariable($name)
    [Environment]::SetEnvironmentVariable($name, (Join-Path $hostRoot $name))
  }
  $old = Join-Path $env:APPDATA 'OpenLess'
  [IO.Directory]::CreateDirectory($old) | Out-Null
  $sentinel = Join-Path $old 'preferences.json'
  [IO.File]::WriteAllText($sentinel, 'original')
  $created = [Collections.Generic.List[string]]::new()
  foreach ($failure in @($false, $true)) {
    try {
      Invoke-SmokeProfile $identity {
        param($dataPath, $bundleId)
        $created.Add($env:USERPROFILE)
        if ((Test-Path Env:OPENLESS_DATA_DIR) -or $bundleId -cne $bundle) { throw 'Leaked application environment' }
        if ($env:USERPROFILE.StartsWith($hostRoot) -or $env:APPDATA -eq $env:LOCALAPPDATA) { throw 'Unsafe profile' }
        if ($dataPath -cne (Join-Path (Join-Path $env:LOCALAPPDATA $directory) 'Data')) { throw 'Unsafe data path' }
        [IO.File]::WriteAllText((Join-Path $dataPath 'preferences.json'), 'fixture')
        if ($failure) { throw 'Injected test failure' }
      }
      if ($failure) { throw 'Lost test failure' }
    } catch {
      if (-not $failure -or $_.Exception.Message -ne 'Injected test failure') { throw }
    }
    foreach ($name in $before.Keys) {
      if ([Environment]::GetEnvironmentVariable($name) -cne (Join-Path $hostRoot $name)) { throw "Leaked $name" }
    }
    if ([IO.File]::ReadAllText($sentinel) -cne 'original' -or (Test-Path -LiteralPath $env:LOCALAPPDATA)) {
      throw 'Changed simulated host installation'
    }
  }
  if ($created.Count -ne 2 -or $created[0] -eq $created[1]) { throw 'Profile was reused' }
  foreach ($dir in $created) {
    if (Test-Path -LiteralPath $dir) { throw 'Smoke profile survived cleanup' }
  }
} finally {
  foreach ($name in $before.Keys) { [Environment]::SetEnvironmentVariable($name, $before[$name]) }
  Remove-Item -LiteralPath $hostRoot -Recurse -Force
}
if ((Test-DisposableAccount @{ Name='regular' } 'S-1-5-21-1234' 'github-hosted') -or
    (Test-DisposableAccount @{ Name='runneradmin' } 'S-1-5-21-1234' 'self-hosted') -or
    (Test-DisposableAccount @{ Name='WDAGUtilityAccount' } 'S-1-5-21-1234' '')) {
  throw 'Accepted ordinary user for microphone privacy test'
}
if (-not (Test-DisposableAccount @{ Description='OpenLess disposable smoke account' } 'S-1-5-21-1234' '')) {
  throw 'Rejected a dedicated smoke account'
}
try {
  Write-SmokeCredential @{ Bundle = 'com.openless.app' } 'credentials.v1' 'fixture'
  throw 'Accepted production credential domain'
} catch {
  if ($_.Exception.Message -notlike 'Refusing a non-verification*') { throw }
}
Write-Host 'PASS disposable account guard and production credential rejection'
Write-Host 'PASS syntax, embedded identity, fresh profiles, failure cleanup, host Roaming sentinel and empty Local'

Assert-SmokeDelivery @{ insertStatus='inserted' } $false
foreach ($allowCopy in @($true, $false)) {
  try {
    Assert-SmokeDelivery @{ insertStatus='pasteSent' } $allowCopy
    throw 'Accepted unconfirmed paste'
  } catch {
    if ($_.Exception.Message -notlike 'Expected confirmed insertion*') { throw }
  }
}
Write-Host 'PASS unconfirmed paste cannot satisfy insertion or clipboard fallback'
