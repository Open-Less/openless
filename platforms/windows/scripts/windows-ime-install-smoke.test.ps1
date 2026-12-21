$ErrorActionPreference = 'Stop'

$tokens = $null
$parseErrors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile(
  (Join-Path $PSScriptRoot 'windows-ime-install-smoke.ps1'),
  [ref]$tokens,
  [ref]$parseErrors
)
if ($parseErrors) { throw ($parseErrors | Out-String) }

$topLevelAssignments = @{}
foreach ($statement in $ast.EndBlock.Statements) {
  if ($statement -is [System.Management.Automation.Language.AssignmentStatementAst] -and
      $statement.Left -is [System.Management.Automation.Language.VariableExpressionAst]) {
    $topLevelAssignments[$statement.Left.VariablePath.UserPath] = $statement.Extent.Text
  }
}
if ($topLevelAssignments.ContainsKey('ExpectedBackendKeys')) {
  throw 'ExpectedBackendKeys should be removed instead of duplicating registry checks'
}
foreach ($name in @(
    'TextServiceClsid',
    'ProfileGuid',
    'LangId',
    'LegacyKeyboardLangId',
    'SpeechCategoryGuid',
    'ImmersiveCategoryGuid',
    'SystrayCategoryGuid',
    'KeyboardCategoryGuid'
  )) {
  if (-not $topLevelAssignments.ContainsKey($name)) { throw "Missing constant: $name" }
  . ([scriptblock]::Create($topLevelAssignments[$name]))
}

foreach ($name in @(
    'Join-ProcessArguments',
    'Invoke-CheckedProcess',
    'Open-RegistrySubKey',
    'Assert-RegistryKey',
    'Assert-RegistryKeyAbsent',
    'Get-DefaultRegistryValue',
    'Assert-OpenLessImeInstalled'
  )) {
  $function = $ast.Find({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $name
  }, $true)
  if (-not $function) { throw "Missing helper: $name" }
  if ($name -eq 'Open-RegistrySubKey') {
    if ($function.Extent.Text -notmatch '\.OpenSubKey\(\$SubKey,\s*\$false\)') {
      throw 'Open-RegistrySubKey must open registry keys read-only'
    }
    continue
  }
  . ([scriptblock]::Create($function.Extent.Text))
}

function Start-Process {
  param([string]$FilePath, [string]$ArgumentList, [switch]$Wait, [switch]$PassThru)
  if (-not $Wait -or -not $PassThru) { throw 'Helper must wait for the installer exit code' }
  $script:CapturedArgumentLine = $ArgumentList
  [pscustomobject]@{ ExitCode = $script:TestExitCode }
}

$cases = @(
  @{ Code = 0; Allowed = @(0); ShouldThrow = $false },
  @{ Code = 3010; Allowed = @(0); ShouldThrow = $true },
  @{ Code = 0; Allowed = @(0, 3010); ShouldThrow = $false },
  @{ Code = 3010; Allowed = @(0, 3010); ShouldThrow = $false },
  @{ Code = 1603; Allowed = @(0, 3010); ShouldThrow = $true },
  @{ Code = 1641; Allowed = @(0, 3010); ShouldThrow = $true }
)
foreach ($case in $cases) {
  $script:TestExitCode = $case.Code
  $threw = $false
  try {
    Invoke-CheckedProcess -FilePath 'test-only.exe' -Label 'mock installer' -SuccessExitCodes $case.Allowed
  } catch {
    $threw = $true
  }
  if ($threw -ne $case.ShouldThrow) {
    throw "Wrong result for exit code $($case.Code), allowed $($case.Allowed -join ',')"
  }
}
$script:TestExitCode = 2
$script:CapturedArgumentLine = $null
try {
  Invoke-CheckedProcess -FilePath 'test-only.exe' -ArgumentList @('/S', '/AllUsers', '/LOG="C:\runner temp\openless.log"') -Label 'quoted NSIS log'
} catch {
}
if ($script:CapturedArgumentLine -ne '/S /AllUsers /LOG="C:\runner temp\openless.log"') {
  throw "NSIS log argument was not preserved as a native quoted switch: $script:CapturedArgumentLine"
}

function New-MockRegistryKey {
  param(
    [AllowNull()]
    [AllowEmptyString()]
    [string]$DefaultValue = ''
  )

  $key = [pscustomobject]@{
    DefaultValue = $DefaultValue
    Closed = $false
  }
  $key | Add-Member -MemberType ScriptMethod -Name GetValue -Value {
    param([string]$Name)
    if ($Name -eq '') { return $this.DefaultValue }
    return $null
  }
  $key | Add-Member -MemberType ScriptMethod -Name Close -Value {
    $this.Closed = $true
  }
  return $key
}

function Open-RegistrySubKey {
  param(
    [Parameter(Mandatory = $true)]
    [Microsoft.Win32.RegistryHive]$Hive,
    [Parameter(Mandatory = $true)]
    [Microsoft.Win32.RegistryView]$View,
    [Parameter(Mandatory = $true)]
    [string]$SubKey
  )

  $lookupKey = "$Hive|$View|$SubKey"
  $script:RegistryQueries.Add($lookupKey) | Out-Null
  if (-not $script:MockRegistry.ContainsKey($lookupKey)) {
    return $null
  }
  $key = New-MockRegistryKey -DefaultValue $script:MockRegistry[$lookupKey]
  $script:OpenedMockKeys.Add($key) | Out-Null
  return $key
}

$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("openless-ime-smoke-test-" + [guid]::NewGuid().ToString('N'))
try {
  $imeRoot = Join-Path $tempRoot 'windows-ime'
  $x64Dir = Join-Path $imeRoot 'x64'
  $x86Dir = Join-Path $imeRoot 'x86'
  New-Item -ItemType Directory -Path $x64Dir, $x86Dir -Force | Out-Null
  $exePath = Join-Path $tempRoot 'openless.exe'
  $x64Dll = Join-Path $x64Dir 'OpenLessIme-2.0.5.dll'
  $x86Dll = Join-Path $x86Dir 'OpenLessIme-2.0.5.dll'
  $legacyX86Dll = Join-Path $x86Dir 'OpenLessIme.dll'
  foreach ($file in @($exePath, $x64Dll, $x86Dll, $legacyX86Dll)) {
    New-Item -ItemType File -Path $file -Force | Out-Null
  }

  $clsidKey = "Software\Classes\CLSID\$TextServiceClsid"
  $comKey = "$clsidKey\InprocServer32"
  $tipKey = "Software\Microsoft\CTF\TIP\$TextServiceClsid"
  $speechProfileKey = "$tipKey\LanguageProfile\$LangId\$ProfileGuid"
  $speechCategoryKey = "$tipKey\Category\Category\$SpeechCategoryGuid\$TextServiceClsid"
  $immersiveCategoryKey = "$tipKey\Category\Category\$ImmersiveCategoryGuid\$TextServiceClsid"
  $systrayCategoryKey = "$tipKey\Category\Category\$SystrayCategoryGuid\$TextServiceClsid"
  $legacyProfileKey = "$tipKey\LanguageProfile\$LegacyKeyboardLangId\$ProfileGuid"
  $legacyCategoryKey = "$tipKey\Category\Category\$KeyboardCategoryGuid\$TextServiceClsid"

  function New-CleanRegistryFixture {
    return @{
      "LocalMachine|Registry64|$comKey" = $x64Dll
      "LocalMachine|Registry32|$comKey" = $x86Dll
      "LocalMachine|Registry64|$speechProfileKey" = ''
      "LocalMachine|Registry64|$speechCategoryKey" = ''
      "LocalMachine|Registry64|$immersiveCategoryKey" = ''
      "LocalMachine|Registry64|$systrayCategoryKey" = ''
    }
  }

  $otherClsid = '{11111111-2222-3333-4444-555555555555}'
  $otherProfileGuid = '{AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE}'
  $assertCases = @(
    @{
      Name = 'clean upgrade with legacy HKLM keys absent and no HKCU shadowing'
      Mutate = { param($reg) }
      ExpectedError = $null
      ExpectQueries = @(
        "LocalMachine|Registry64|$comKey",
        "LocalMachine|Registry32|$comKey",
        "LocalMachine|Registry64|$speechProfileKey",
        "LocalMachine|Registry64|$legacyProfileKey",
        "LocalMachine|Registry64|$legacyCategoryKey",
        "CurrentUser|Registry64|$clsidKey",
        "CurrentUser|Registry32|$clsidKey"
      )
    },
    @{
      Name = 'unrelated service legacy keys, unrelated HKCU CLSID, and per-user CTF preference do not fail'
      Mutate = {
        param($reg)
        $reg["LocalMachine|Registry64|Software\Microsoft\CTF\TIP\$otherClsid\LanguageProfile\0x00000804\$otherProfileGuid"] = ''
        $reg["LocalMachine|Registry64|Software\Microsoft\CTF\TIP\$otherClsid\Category\Category\$KeyboardCategoryGuid\$otherClsid"] = ''
        $reg["CurrentUser|Registry64|Software\Classes\CLSID\$otherClsid"] = ''
        $reg["CurrentUser|Registry32|Software\Classes\CLSID\$otherClsid"] = ''
        $reg["CurrentUser|Registry64|$legacyProfileKey"] = ''
      }
      ExpectedError = $null
      ExpectQueries = @()
    },
    @{
      Name = 'missing x64 COM key'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$comKey") }
      ExpectedError = 'Missing x64 COM registry key \(Registry64\)'
      ExpectQueries = @()
    },
    @{
      Name = 'missing x86 COM key'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry32|$comKey") }
      ExpectedError = 'Missing x86 COM registry key \(Registry32\)'
      ExpectQueries = @()
    },
    @{
      Name = 'empty x64 COM default value'
      Mutate = { param($reg) $reg["LocalMachine|Registry64|$comKey"] = '   ' }
      ExpectedError = 'x64 COM default registry value is empty \(Registry64\)'
      ExpectQueries = @()
    },
    @{
      Name = 'non-versioned x86 DLL path rejected'
      Mutate = { param($reg) $reg["LocalMachine|Registry32|$comKey"] = $legacyX86Dll }
      ExpectedError = 'x86 COM DLL path is not a versioned installed IME DLL'
      ExpectQueries = @()
    },
    @{
      Name = 'missing 0xFFFF speech language profile'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$speechProfileKey") }
      ExpectedError = 'Missing TSF language profile registry key \(Registry64\)'
      ExpectQueries = @()
    },
    @{
      Name = 'missing speech category'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$speechCategoryKey") }
      ExpectedError = 'Missing TSF speech category registry key \(Registry64\)'
      ExpectQueries = @()
    },
    @{
      Name = 'missing immersive category'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$immersiveCategoryKey") }
      ExpectedError = 'Missing TSF immersive category registry key \(Registry64\)'
      ExpectQueries = @()
    },
    @{
      Name = 'missing systray category'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$systrayCategoryKey") }
      ExpectedError = 'Missing TSF systray category registry key \(Registry64\)'
      ExpectQueries = @()
    },
    @{
      Name = 'legacy 0x0804 HKLM language profile still present'
      Mutate = { param($reg) $reg["LocalMachine|Registry64|$legacyProfileKey"] = '' }
      ExpectedError = 'Unexpected legacy 0x0804 TSF language profile registry key present \(Registry64\): HKLM\\.*0x00000804'
      ExpectQueries = @()
    },
    @{
      Name = 'legacy GUID_TFCAT_TIP_KEYBOARD HKLM category still present'
      Mutate = { param($reg) $reg["LocalMachine|Registry64|$legacyCategoryKey"] = '' }
      ExpectedError = 'Unexpected legacy GUID_TFCAT_TIP_KEYBOARD category registry key present \(Registry64\): HKLM\\.*34745C63-B2F0-4784-8B67-5E12C8701A31'
      ExpectQueries = @()
    },
    @{
      Name = 'HKCU Registry64 CLSID shadows HKLM without modifying user state'
      Mutate = {
        param($reg)
        $reg["CurrentUser|Registry64|$clsidKey"] = 'OpenLess Voice Input'
        $reg["CurrentUser|Registry64|$comKey"] = $x64Dll
      }
      ExpectedError = 'Unexpected user-specific CLSID shadowing HKLM registry key present \(Registry64\): HKCU\\Software\\Classes\\CLSID\\'
      ExpectQueries = @()
    },
    @{
      Name = 'HKCU Registry32 CLSID shadows HKLM without modifying user state'
      Mutate = {
        param($reg)
        $reg["CurrentUser|Registry32|$clsidKey"] = ''
      }
      ExpectedError = 'Unexpected user-specific CLSID shadowing HKLM registry key present \(Registry32\): HKCU\\Software\\Classes\\CLSID\\'
      ExpectQueries = @()
    }
  )

  foreach ($case in $assertCases) {
    $script:MockRegistry = New-CleanRegistryFixture
    & $case.Mutate $script:MockRegistry
    $snapshotBefore = @{}
    foreach ($entry in $script:MockRegistry.GetEnumerator()) {
      $snapshotBefore[$entry.Key] = $entry.Value
    }
    $script:RegistryQueries = [System.Collections.Generic.List[string]]::new()
    $script:OpenedMockKeys = [System.Collections.Generic.List[object]]::new()

    $actualError = $null
    $result = $null
    try {
      $result = Assert-OpenLessImeInstalled
    } catch {
      $actualError = $_.Exception.Message
    }

    if ($null -eq $case.ExpectedError) {
      if ($null -ne $actualError) {
        throw "Case '$($case.Name)' unexpectedly failed: $actualError"
      }
      if ($result -ne $tempRoot) {
        throw "Case '$($case.Name)' returned wrong install root: $result"
      }
    } else {
      if ($null -eq $actualError -or $actualError -notmatch $case.ExpectedError) {
        throw "Case '$($case.Name)' expected error matching /$($case.ExpectedError)/, got: $actualError"
      }
    }

    foreach ($expectedQuery in $case.ExpectQueries) {
      if (-not $script:RegistryQueries.Contains($expectedQuery)) {
        throw "Case '$($case.Name)' did not query expected key: $expectedQuery"
      }
    }
    $unclosed = @($script:OpenedMockKeys | Where-Object { -not $_.Closed })
    if ($unclosed.Count -ne 0) {
      throw "Case '$($case.Name)' leaked $($unclosed.Count) open mock registry key(s)"
    }
    if ($script:MockRegistry.Count -ne $snapshotBefore.Count) {
      throw "Case '$($case.Name)' unexpectedly changed registry entry count"
    }
    foreach ($entry in $snapshotBefore.GetEnumerator()) {
      if (-not $script:MockRegistry.ContainsKey($entry.Key) -or $script:MockRegistry[$entry.Key] -ne $entry.Value) {
        throw "Case '$($case.Name)' unexpectedly modified registry key: $($entry.Key)"
      }
    }
  }
} finally {
  Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}

Write-Host "windows-ime-install-smoke.test.ps1 passed: six exit-code cases, $($assertCases.Count) registry/upgrade cases, no installation or real registry access"
