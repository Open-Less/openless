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
    'Assert-OpenLessImeInstalled',
    'Assert-OpenLessImeUninstalled'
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
foreach ($case in @(
  @{ Code = 0x10005; Detail = 'preflight (status 5)' },
  @{ Code = 0x2fffd; Detail = 'registration (helper process creation)' },
  @{ Code = 0x3fffe; Detail = 'unregistration (helper extraction)' },
  @{ Code = 0x40002; Detail = 'staging (status 2)' }
)) {
  $script:TestExitCode = $case.Code
  $message = ''
  try {
    Invoke-CheckedProcess -FilePath 'test-only.exe' -Label 'NSIS install'
  } catch {
    $message = $_.Exception.Message
  }
  if (-not $message.Contains($case.Detail)) { throw "Expected $($case.Detail), got $message" }
}
$nsisUninstallArgs = Join-ProcessArguments @('/S', '_?=C:\Program Files\OpenLess')
if ($nsisUninstallArgs -ne '/S _?=C:\Program Files\OpenLess') {
  throw "NSIS _?= argument must stay unquoted with spaces: $nsisUninstallArgs"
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
      ExpectQueries = @(
        "LocalMachine|Registry64|$comKey",
        "LocalMachine|Registry32|$comKey",
        "LocalMachine|Registry64|$speechProfileKey",
        "LocalMachine|Registry64|$speechCategoryKey",
        "LocalMachine|Registry64|$immersiveCategoryKey",
        "LocalMachine|Registry64|$systrayCategoryKey",
        "LocalMachine|Registry64|$legacyProfileKey",
        "LocalMachine|Registry64|$legacyCategoryKey",
        "CurrentUser|Registry64|$clsidKey",
        "CurrentUser|Registry32|$clsidKey"
      )
    },
    @{
      Name = 'missing x64 COM key'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$comKey") }
      ExpectedError = 'Missing x64 COM registry key \(Registry64\)'
      ExpectQueries = @("LocalMachine|Registry64|$comKey")
    },
    @{
      Name = 'missing x86 COM key'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry32|$comKey") }
      ExpectedError = 'Missing x86 COM registry key \(Registry32\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$comKey",
        "LocalMachine|Registry32|$comKey"
      )
    },
    @{
      Name = 'empty x64 COM default value'
      Mutate = { param($reg) $reg["LocalMachine|Registry64|$comKey"] = '   ' }
      ExpectedError = 'x64 COM default registry value is empty \(Registry64\)'
      ExpectQueries = @("LocalMachine|Registry64|$comKey")
    },
    @{
      Name = 'non-versioned x86 DLL path rejected'
      Mutate = { param($reg) $reg["LocalMachine|Registry32|$comKey"] = $legacyX86Dll }
      ExpectedError = 'x86 COM DLL path is not a versioned installed IME DLL'
      ExpectQueries = @(
        "LocalMachine|Registry64|$comKey",
        "LocalMachine|Registry32|$comKey"
      )
    },
    @{
      Name = 'missing 0xFFFF speech language profile'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$speechProfileKey") }
      ExpectedError = 'Missing TSF language profile registry key \(Registry64\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$comKey",
        "LocalMachine|Registry32|$comKey",
        "LocalMachine|Registry64|$speechProfileKey"
      )
    },
    @{
      Name = 'missing speech category'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$speechCategoryKey") }
      ExpectedError = 'Missing TSF speech category registry key \(Registry64\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$speechProfileKey",
        "LocalMachine|Registry64|$speechCategoryKey"
      )
    },
    @{
      Name = 'missing immersive category'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$immersiveCategoryKey") }
      ExpectedError = 'Missing TSF immersive category registry key \(Registry64\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$speechCategoryKey",
        "LocalMachine|Registry64|$immersiveCategoryKey"
      )
    },
    @{
      Name = 'missing systray category'
      Mutate = { param($reg) $reg.Remove("LocalMachine|Registry64|$systrayCategoryKey") }
      ExpectedError = 'Missing TSF systray category registry key \(Registry64\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$immersiveCategoryKey",
        "LocalMachine|Registry64|$systrayCategoryKey"
      )
    },
    @{
      Name = 'legacy 0x0804 HKLM language profile still present'
      Mutate = { param($reg) $reg["LocalMachine|Registry64|$legacyProfileKey"] = '' }
      ExpectedError = 'Unexpected legacy 0x0804 TSF language profile registry key present \(Registry64\): HKLM\\.*0x00000804'
      ExpectQueries = @(
        "LocalMachine|Registry64|$systrayCategoryKey",
        "LocalMachine|Registry64|$legacyProfileKey"
      )
    },
    @{
      Name = 'legacy GUID_TFCAT_TIP_KEYBOARD HKLM category still present'
      Mutate = { param($reg) $reg["LocalMachine|Registry64|$legacyCategoryKey"] = '' }
      ExpectedError = 'Unexpected legacy GUID_TFCAT_TIP_KEYBOARD category registry key present \(Registry64\): HKLM\\.*34745C63-B2F0-4784-8B67-5E12C8701A31'
      ExpectQueries = @(
        "LocalMachine|Registry64|$legacyProfileKey",
        "LocalMachine|Registry64|$legacyCategoryKey"
      )
    },
    @{
      Name = 'HKCU Registry64 CLSID shadows HKLM without modifying user state'
      Mutate = {
        param($reg)
        $reg["CurrentUser|Registry64|$clsidKey"] = 'OpenLess Voice Input'
        $reg["CurrentUser|Registry64|$comKey"] = $x64Dll
      }
      ExpectedError = 'Unexpected user-specific CLSID shadowing HKLM registry key present \(Registry64\): HKCU\\Software\\Classes\\CLSID\\'
      ExpectQueries = @(
        "LocalMachine|Registry64|$legacyCategoryKey",
        "CurrentUser|Registry64|$clsidKey"
      )
    },
    @{
      Name = 'HKCU Registry32 CLSID shadows HKLM without modifying user state'
      Mutate = {
        param($reg)
        $reg["CurrentUser|Registry32|$clsidKey"] = ''
      }
      ExpectedError = 'Unexpected user-specific CLSID shadowing HKLM registry key present \(Registry32\): HKCU\\Software\\Classes\\CLSID\\'
      ExpectQueries = @(
        "CurrentUser|Registry64|$clsidKey",
        "CurrentUser|Registry32|$clsidKey"
      )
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
  $uninstallCases = @(
    @{
      Name = 'clean uninstall removes HKLM COM and CTF keys while ignoring unrelated and HKCU keys'
      Registry = @{
        "LocalMachine|Registry64|Software\Classes\CLSID\$otherClsid" = ''
        "CurrentUser|Registry64|$legacyProfileKey" = ''
      }
      ExpectedError = $null
      ExpectQueries = @(
        "LocalMachine|Registry64|$clsidKey",
        "LocalMachine|Registry32|$clsidKey",
        "LocalMachine|Registry64|$tipKey"
      )
    },
    @{
      Name = 'orphaned HKLM x64 COM key after uninstall fails'
      Registry = @{
        "LocalMachine|Registry64|$clsidKey" = 'OpenLess Voice Input'
      }
      ExpectedError = 'Unexpected uninstalled COM CLSID registry key present \(Registry64\)'
      ExpectQueries = @("LocalMachine|Registry64|$clsidKey")
    },
    @{
      Name = 'orphaned HKLM x86 COM key after uninstall fails'
      Registry = @{
        "LocalMachine|Registry32|$clsidKey" = 'OpenLess Voice Input'
      }
      ExpectedError = 'Unexpected uninstalled COM CLSID registry key present \(Registry32\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$clsidKey",
        "LocalMachine|Registry32|$clsidKey"
      )
    },
    @{
      Name = 'orphaned HKLM CTF TIP key after uninstall fails'
      Registry = @{
        "LocalMachine|Registry64|$tipKey" = ''
      }
      ExpectedError = 'Unexpected uninstalled TSF TIP registry key present \(Registry64\)'
      ExpectQueries = @(
        "LocalMachine|Registry64|$clsidKey",
        "LocalMachine|Registry32|$clsidKey",
        "LocalMachine|Registry64|$tipKey"
      )
    }
  )

  foreach ($case in $uninstallCases) {
    $script:MockRegistry = $case.Registry.Clone()
    $snapshotBefore = $case.Registry.Clone()
    $script:RegistryQueries = [System.Collections.Generic.List[string]]::new()
    $script:OpenedMockKeys = [System.Collections.Generic.List[object]]::new()

    $actualError = $null
    try {
      Assert-OpenLessImeUninstalled
    } catch {
      $actualError = $_.Exception.Message
    }

    if ($null -eq $case.ExpectedError) {
      if ($null -ne $actualError) {
        throw "Uninstall case '$($case.Name)' unexpectedly failed: $actualError"
      }
    } elseif ($null -eq $actualError -or $actualError -notmatch $case.ExpectedError) {
      throw "Uninstall case '$($case.Name)' expected error matching /$($case.ExpectedError)/, got: $actualError"
    }

    foreach ($expectedQuery in $case.ExpectQueries) {
      if (-not $script:RegistryQueries.Contains($expectedQuery)) {
        throw "Uninstall case '$($case.Name)' did not query expected key: $expectedQuery"
      }
    }
    $unclosed = @($script:OpenedMockKeys | Where-Object { -not $_.Closed })
    if ($unclosed.Count -ne 0) {
      throw "Uninstall case '$($case.Name)' leaked $($unclosed.Count) open mock registry key(s)"
    }
    if ($script:MockRegistry.Count -ne $snapshotBefore.Count) {
      throw "Uninstall case '$($case.Name)' unexpectedly changed registry entry count"
    }
    foreach ($entry in $snapshotBefore.GetEnumerator()) {
      if (-not $script:MockRegistry.ContainsKey($entry.Key) -or $script:MockRegistry[$entry.Key] -ne $entry.Value) {
        throw "Uninstall case '$($case.Name)' unexpectedly modified registry key: $($entry.Key)"
      }
    }
  }
} finally {
  Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}

# Simulate a failed x86 registration, including a newer owner winning mid-retry.
. (Join-Path $PSScriptRoot 'windows-ime-registration.ps1')
$Configuration = 'Release'
$repoRoot = Join-Path ([IO.Path]::GetTempPath()) ('OpenLess IME test ' + [guid]::NewGuid().ToString('N'))
$registrationRoot = Join-Path $repoRoot 'staging'
try {
  $dll = Join-Path $registrationRoot '20261225100546-42/x64/Release/OpenLessIme.dll'
  New-Item -ItemType Directory -Path (Split-Path $dll -Parent) -Force | Out-Null
  New-Item -ItemType File -Path $dll | Out-Null
  if (-not (Test-DevImePath 'x64' $dll)) { throw 'Staged build rejected' }
  if ((Test-DevImePath 'Win32' $dll) -or (Test-DevImePath 'x64' "$dll.bak")) { throw 'Wrong name or architecture accepted' }
  function Get-Regsvr32ForPlatform { 'mock.exe' }
  $script:TestExitCode = 0
  Invoke-DevIme 'x64' $dll -Unregister
  if ($script:CapturedArgumentLine -ne "/u /s `"$dll`"") { throw 'Unquoted IME DLL path' }
} finally {
  Remove-Item -LiteralPath $repoRoot -Recurse -Force
}
function Get-ImeOwner($Platform) { $script:Owners[$Platform] }
function Get-DevImeOwners { return $script:Owners.Clone() }
function Invoke-DevIme($Platform, $Dll, [switch]$Unregister) {
  if ($Platform -eq 'Win32' -and $Dll -eq 'new32') {
    if ($script:ReplaceOwner) { $script:Owners.x64 = 'other64' }
    throw 'x86 registration failed'
  }
  if ($Unregister) { $script:Owners.Remove($Platform) } else { $script:Owners[$Platform] = $Dll }
}
foreach ($previous in @($null, 'old64', 'other64')) {
  $script:Owners = @{}
  $script:ReplaceOwner = $previous -eq 'other64'
  if ($previous -eq 'old64') { $script:Owners.x64 = $previous }
  try {
    Set-DevImeRegistration @{ x64 = 'new64'; Win32 = 'new32' }
    throw 'Registration failure should propagate'
  } catch {
    if ($_.Exception.Message -ne 'x86 registration failed') { throw }
  }
  if ($script:Owners.x64 -ne $previous) { throw "Lost previous owner $previous" }
}
$wxsPath = Join-Path (Split-Path $PSScriptRoot -Parent) 'wix\openless-ime.wxs'
$wxsRaw = Get-Content -LiteralPath $wxsPath -Raw
[xml]$wxs = $wxsRaw
if ($wxsRaw -match 'regsvr32|FileKey=|OPENLESS_IME_PREV_|--prev-' -or
    $wxs.Wix.Fragment.Binary.Id -ne 'OpenLessImeSetup' -or
    $wxs.Wix.Fragment.Binary.SourceFile -ne '$(env.OPENLESS_IME_SETUP_EXE)') {
  throw 'MSI must embed its setup helper and keep previous owners off the command line'
}
$modes = @{
  RegisterOpenLessIme = 'deferred'
  UnregisterOpenLessIme = 'deferred'
  RollbackOpenLessIme = 'rollback'
  CommitOpenLessIme = 'commit'
}
foreach ($id in $modes.Keys) {
  $def = $wxs.Wix.Fragment.CustomAction | Where-Object { $_.Id -eq $id }
  if ($def.BinaryKey -ne 'OpenLessImeSetup' -or $def.Execute -ne $modes[$id] -or
      $def.Impersonate -ne 'no' -or $def.Return -ne 'check' -or
      $def.ExeCommand -notmatch '"\[INSTALLDIR\]\." "\[#OpenLessImeDllX64\]" "\[#OpenLessImeDllX86\]" "\[ProductCode\]"$') {
    throw "Invalid Windows Installer transaction action $id"
  }
}
$steps = @{}
foreach ($step in $wxs.Wix.Fragment.InstallExecuteSequence.Custom) {
  $steps[$step.Action] = $step
}
if ($steps.RollbackOpenLessIme.Before -ne 'UnregisterOpenLessIme' -or
    $steps.UnregisterOpenLessIme.Before -ne 'RemoveFiles' -or
    $steps.UnregisterOpenLessIme.InnerText -ne 'Installed AND REMOVE~="ALL"' -or
    $steps.RegisterOpenLessIme.After -ne 'InstallFiles' -or
    $steps.RegisterOpenLessIme.InnerText -ne 'NOT REMOVE' -or
    $steps.CommitOpenLessIme.After -ne 'RegisterOpenLessIme') {
  throw 'MSI must cover installation, repair and full removal in one transaction'
}

$nshPath = Join-Path (Split-Path $PSScriptRoot -Parent) 'nsis\openless-ime-hooks.nsh'
$nsh = ((Get-Content -LiteralPath $nshPath) | Where-Object { $_ -notmatch '^\s*;' }) -join "`n"
if ($nsh -match 'ReadRegStr|DeleteRegKey|OpenLessIme-\*|regsvr32|\$TEMP|\$PLUGINSDIR|ExecWait .+"\$INSTDIR.*\.exe"' -or
    !$nsh.Contains('GetTempFileName $R8 "$COMMONFILES64"') -or
    !$nsh.Contains('File /oname=$R8 "$%OPENLESS_IME_SETUP_EXE%"') -or
    !$nsh.Contains('ExecWait ''"$R8" ${ACTION}') -or !$nsh.Contains('Delete "$R8"')) {
  throw 'NSIS must extract a fresh trusted helper for both setup and removal'
}
if ($nsh -notmatch 'RunningX64' -or $nsh -notmatch 'Delete /REBOOTOK' -or
    $nsh -notmatch 'RMDir /REBOOTOK' -or !$nsh.Contains('!insertmacro OPENLESS_IME_APPLY install') -or
    !$nsh.Contains('!insertmacro OPENLESS_IME_APPLY uninstall')) {
  throw 'NSIS requires both transactions and delayed removal of locked DLLs'
}
Write-Host "windows-ime-install-smoke.test.ps1 passed: exit codes, registration, uninstall, rollback and installer ordering"
