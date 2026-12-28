param(
  [Parameter(Mandatory = $true)]
  [string]$InstallerPath,
  [Parameter(Mandatory = $true)]
  [ValidateSet("nsis", "msi")]
  [string]$InstallerKind,
  [switch]$SkipUninstall,
  [string]$InstallerLogPath
)

$ErrorActionPreference = "Stop"

$TextServiceClsid = "{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}"
$ProfileGuid = "{9B5F5E04-23F6-47DA-9A26-D221F6C3F02E}"
$LangId = "0x0000ffff"
$LegacyKeyboardLangId = "0x00000804"
$SpeechCategoryGuid = "{B5A73CD1-8355-426B-A161-259808F26B14}"
$ImmersiveCategoryGuid = "{13A016DF-560B-46CD-947A-4C3AF1E0E35D}"
$SystrayCategoryGuid = "{25504FB4-7BAB-4BC1-9C69-CF81890F0EF5}"
$KeyboardCategoryGuid = "{34745C63-B2F0-4784-8B67-5E12C8701A31}"

function Test-IsAdministrator {
  $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
  $principal = [Security.Principal.WindowsPrincipal]::new($identity)
  return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Join-ProcessArguments {
  param(
    [string[]]$ArgumentList = @()
  )

  $quoted = foreach ($argument in $ArgumentList) {
    if ($argument.Length -eq 0) {
      '""'
    } elseif ($argument.StartsWith('_?=')) {
      # NSIS requires _?= to remain unquoted as the final argument, even with spaces.
      $argument
    } elseif ($argument -notmatch '[\s"]') {
      $argument
    } elseif ($argument -notmatch '"') {
      '"' + $argument + '"'
    } else {
      $argument
    }
  }
  return ($quoted -join " ")
}

function Invoke-CheckedProcess {
  param(
    [Parameter(Mandatory = $true)]
    [string]$FilePath,
    [string[]]$ArgumentList = @(),
    [Parameter(Mandatory = $true)]
    [string]$Label,
    [int[]]$SuccessExitCodes = @(0)
  )

  $commandLine = Join-ProcessArguments $ArgumentList
  Write-Host "[run] $Label`: $FilePath $commandLine"
  $process = Start-Process -FilePath $FilePath -ArgumentList $commandLine -Wait -PassThru
  if ($process.ExitCode -notin $SuccessExitCodes) {
    if ($Label -like 'NSIS *' -and $process.ExitCode -ge 0x10000 -and $process.ExitCode -lt 0x50000) {
      $phase = @('', 'preflight', 'registration', 'unregistration', 'staging')[$process.ExitCode -shr 16]
      $status = $process.ExitCode -band 0xffff
      $detail = switch ($status) {
        65535 { 'temporary file creation' }
        65534 { 'helper extraction' }
        65533 { 'helper process creation' }
        default { "status $status" }
      }
      throw "$Label failed during TSF $phase ($detail), exit code $($process.ExitCode)"
    }
    throw "$Label failed with exit code $($process.ExitCode)"
  }
  if ($process.ExitCode -eq 3010) {
    Write-Host "[ok] $Label succeeded; Windows requested a reboot (3010). Continuing payload/registry verification without rebooting."
  }
}

function Write-InstallerDiagnostics {
  if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    return
  }
  $root = Join-Path $env:ProgramW6432 'OpenLess'
  $paths = @($env:ProgramW6432, $env:CommonProgramW6432, $root, "$root\windows-ime")
  foreach ($arch in @('x64', 'x86')) {
    $dir = "$root\windows-ime\$arch"
    $paths += $dir
    $paths += @(Get-ChildItem -LiteralPath $dir -File -Filter 'OpenLessIme-*.dll' -ErrorAction SilentlyContinue |
        ForEach-Object { $_.FullName })
  }
  foreach ($path in $paths) {
    if ([string]::IsNullOrWhiteSpace($path)) { continue }
    $item = Get-Item -LiteralPath $path -ErrorAction SilentlyContinue
    if ($null -eq $item) {
      Write-Host "[diagnostic] absent $path"
      continue
    }
    $acl = Get-Acl -LiteralPath $path
    Write-Host "[diagnostic] $path attributes=$($item.Attributes) owner=$($acl.Owner)"
    foreach ($rule in $acl.Access) {
      if ($rule.AccessControlType -eq 'Allow' -and ($rule.FileSystemRights -band 0x000d0156)) {
        Write-Host "[diagnostic] $($rule.IdentityReference) $($rule.FileSystemRights) $($rule.PropagationFlags)"
      }
    }
  }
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

  $baseKey = [Microsoft.Win32.RegistryKey]::OpenBaseKey($Hive, $View)
  try {
    return $baseKey.OpenSubKey($SubKey, $false)
  } finally {
    $baseKey.Dispose()
  }
}

function Assert-RegistryKey {
  param(
    [Parameter(Mandatory = $true)]
    [Microsoft.Win32.RegistryView]$View,
    [Parameter(Mandatory = $true)]
    [string]$SubKey,
    [Parameter(Mandatory = $true)]
    [string]$Label
  )

  $key = Open-RegistrySubKey -Hive LocalMachine -View $View -SubKey $SubKey
  if ($null -eq $key) {
    throw "Missing $Label registry key ($View): HKLM\$SubKey"
  }
  try {
    Write-Host "[ok] $Label registry key present ($View)"
  } finally {
    $key.Close()
  }
}

function Assert-RegistryKeyAbsent {
  param(
    [Parameter(Mandatory = $true)]
    [Microsoft.Win32.RegistryHive]$Hive,
    [Parameter(Mandatory = $true)]
    [Microsoft.Win32.RegistryView]$View,
    [Parameter(Mandatory = $true)]
    [string]$SubKey,
    [Parameter(Mandatory = $true)]
    [string]$Label
  )

  $key = Open-RegistrySubKey -Hive $Hive -View $View -SubKey $SubKey
  if ($null -ne $key) {
    $key.Close()
    $hiveName = switch ($Hive) {
      ([Microsoft.Win32.RegistryHive]::LocalMachine) { "HKLM" }
      ([Microsoft.Win32.RegistryHive]::CurrentUser) { "HKCU" }
      default { $Hive.ToString() }
    }
    throw "Unexpected $Label registry key present ($View): $hiveName\$SubKey"
  }
  Write-Host "[ok] $Label registry key absent ($View)"
}

function Get-DefaultRegistryValue {
  param(
    [Parameter(Mandatory = $true)]
    [Microsoft.Win32.RegistryView]$View,
    [Parameter(Mandatory = $true)]
    [string]$SubKey,
    [Parameter(Mandatory = $true)]
    [string]$Label
  )

  $key = Open-RegistrySubKey -Hive LocalMachine -View $View -SubKey $SubKey
  if ($null -eq $key) {
    throw "Missing $Label registry key ($View): HKLM\$SubKey"
  }
  try {
    $value = [string]$key.GetValue("")
    if ([string]::IsNullOrWhiteSpace($value)) {
      throw "$Label default registry value is empty ($View): HKLM\$SubKey"
    }
    return $value
  } finally {
    $key.Close()
  }
}

function Assert-OpenLessImeInstalled {
  $clsidKey = "Software\Classes\CLSID\$TextServiceClsid"
  $comKey = "$clsidKey\InprocServer32"
  $x64Dll = Get-DefaultRegistryValue -View Registry64 -SubKey $comKey -Label "x64 COM"
  $x86Dll = Get-DefaultRegistryValue -View Registry32 -SubKey $comKey -Label "x86 COM"

  foreach ($dll in @($x64Dll, $x86Dll)) {
    if (-not (Test-Path -LiteralPath $dll -PathType Leaf)) {
      throw "Registered IME DLL path does not exist: $dll"
    }
  }

  $installRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $x64Dll))
  $expectedX64Directory = Join-Path (Join-Path $installRoot "windows-ime") "x64"
  $expectedX86Directory = Join-Path (Join-Path $installRoot "windows-ime") "x86"
  foreach ($registered in @(
      @{ Path = $x64Dll; Directory = $expectedX64Directory; Label = "x64" },
      @{ Path = $x86Dll; Directory = $expectedX86Directory; Label = "x86" }
    )) {
    if ((Split-Path -Parent $registered.Path) -ne $registered.Directory -or
        (Split-Path -Leaf $registered.Path) -notmatch '^OpenLessIme-.+\.dll$') {
      throw "$($registered.Label) COM DLL path is not a versioned installed IME DLL: $($registered.Path)"
    }
  }
  if (-not (Test-Path -LiteralPath (Join-Path $installRoot "openless.exe") -PathType Leaf)) {
    throw "Installed OpenLess executable not found under $installRoot"
  }

  $tipKey = "Software\Microsoft\CTF\TIP\$TextServiceClsid"
  Assert-RegistryKey -View Registry64 -SubKey "$tipKey\LanguageProfile\$LangId\$ProfileGuid" -Label "TSF language profile"
  Assert-RegistryKey -View Registry64 -SubKey "$tipKey\Category\Category\$SpeechCategoryGuid\$TextServiceClsid" -Label "TSF speech category"
  Assert-RegistryKey -View Registry64 -SubKey "$tipKey\Category\Category\$ImmersiveCategoryGuid\$TextServiceClsid" -Label "TSF immersive category"
  Assert-RegistryKey -View Registry64 -SubKey "$tipKey\Category\Category\$SystrayCategoryGuid\$TextServiceClsid" -Label "TSF systray category"
  Assert-RegistryKeyAbsent -Hive LocalMachine -View Registry64 -SubKey "$tipKey\LanguageProfile\$LegacyKeyboardLangId\$ProfileGuid" -Label "legacy 0x0804 TSF language profile"
  Assert-RegistryKeyAbsent -Hive LocalMachine -View Registry64 -SubKey "$tipKey\Category\Category\$KeyboardCategoryGuid\$TextServiceClsid" -Label "legacy GUID_TFCAT_TIP_KEYBOARD category"

  # Read-only check: per-user CLSID entries shadow HKLM during COM activation.
  # Never modify HKCU user settings here (and leave per-user CTF preferences alone).
  foreach ($view in @([Microsoft.Win32.RegistryView]::Registry64, [Microsoft.Win32.RegistryView]::Registry32)) {
    Assert-RegistryKeyAbsent -Hive CurrentUser -View $view -SubKey $clsidKey -Label "user-specific CLSID shadowing HKLM"
  }

  Write-Host "[ok] Windows IME backend would report installed"
  return $installRoot
}

function Assert-OpenLessImeUninstalled {
  $clsidKey = "Software\Classes\CLSID\$TextServiceClsid"
  $tipKey = "Software\Microsoft\CTF\TIP\$TextServiceClsid"
  foreach ($view in @([Microsoft.Win32.RegistryView]::Registry64, [Microsoft.Win32.RegistryView]::Registry32)) {
    Assert-RegistryKeyAbsent -Hive LocalMachine -View $view -SubKey $clsidKey -Label "uninstalled COM CLSID"
  }
  Assert-RegistryKeyAbsent -Hive LocalMachine -View Registry64 -SubKey $tipKey -Label "uninstalled TSF TIP"
  Write-Host "[ok] Windows IME machine registrations removed"
}

function Uninstall-OpenLess {
  param(
    [Parameter(Mandatory = $true)]
    [string]$InstallRoot
  )

  if ($InstallerKind -eq "nsis") {
    $uninstaller = Join-Path $InstallRoot "uninstall.exe"
    if (-not (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
      throw "NSIS uninstaller not found: $uninstaller"
    }
    # Passing unquoted trailing _?= prevents NSIS from self-copying to %TEMP% and exiting early.
    Invoke-CheckedProcess -FilePath $uninstaller -ArgumentList @("/S", "_?=$InstallRoot") -Label "NSIS uninstall"
    if (-not (Test-Path -LiteralPath (Join-Path $InstallRoot "openless.exe") -PathType Leaf) -and
        (Test-Path -LiteralPath $uninstaller -PathType Leaf)) {
      Remove-Item -LiteralPath $uninstaller -Force -ErrorAction SilentlyContinue
    }
  } else {
    Invoke-CheckedProcess -FilePath "msiexec.exe" -ArgumentList @("/x", $InstallerPath, "/qn", "/norestart", "MSIRESTARTMANAGERCONTROL=Disable") -Label "MSI uninstall" -SuccessExitCodes @(0, 3010)
  }
}

if (-not (Test-IsAdministrator)) {
  throw "Windows IME install smoke must run from an elevated Administrator PowerShell."
}

$InstallerPath = (Resolve-Path -LiteralPath $InstallerPath).Path
if ($InstallerKind -eq "nsis") {
  $nsisArguments = @("/S", "/AllUsers")
  $logDirectory = $null
  if (-not [string]::IsNullOrWhiteSpace($InstallerLogPath)) {
    $logDirectory = Split-Path -Parent $InstallerLogPath
    if (-not [string]::IsNullOrWhiteSpace($logDirectory)) {
      New-Item -ItemType Directory -Path $logDirectory -Force | Out-Null
    }
    $nsisArguments += "/LOG=`"$InstallerLogPath`""
  }
  try {
    Invoke-CheckedProcess -FilePath $InstallerPath -ArgumentList $nsisArguments -Label "NSIS install"
  } catch {
    try { Write-InstallerDiagnostics } catch { Write-Warning "Could not collect NSIS path diagnostics" }
    if (-not [string]::IsNullOrWhiteSpace($InstallerLogPath)) {
      $logPresent = Test-Path -LiteralPath $InstallerLogPath -PathType Leaf
      Write-Host "[diagnostic] NSIS log path present: $logPresent"
      if ($logPresent) {
        Write-Host "[diagnostic] NSIS installer log (last 200 lines):"
        Get-Content -LiteralPath $InstallerLogPath -Tail 200 | ForEach-Object { Write-Host $_ }
      } else {
        $logDirectories = @(
          $logDirectory,
          $env:TEMP,
          $env:TMP,
          (Split-Path -Parent $InstallerPath)
        ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) } | Select-Object -Unique
        foreach ($directory in $logDirectories) {
          if (-not (Test-Path -LiteralPath $directory -PathType Container)) {
            continue
          }
          $candidates = @(
            Get-ChildItem -LiteralPath $directory -Filter '*.log' -File -ErrorAction SilentlyContinue |
              Sort-Object LastWriteTime -Descending |
              Select-Object -First 20
          )
          Write-Host "[diagnostic] NSIS log candidates in ${directory}: $($candidates.Count)"
          foreach ($candidate in $candidates) {
            Write-Host "[diagnostic] candidate=$($candidate.Name) bytes=$($candidate.Length)"
          }
        }
      }
    }
    throw
  }
} else {
  Invoke-CheckedProcess -FilePath "msiexec.exe" -ArgumentList @("/i", $InstallerPath, "/qn", "/norestart", "MSIRESTARTMANAGERCONTROL=Disable") -Label "MSI install" -SuccessExitCodes @(0, 3010)
}

$installRoot = Assert-OpenLessImeInstalled
if ($InstallerKind -eq "nsis" -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted') {
  $comKey = "Software\Classes\CLSID\$TextServiceClsid\InprocServer32"
  $installed = @(
    $installRoot
    (Join-Path $installRoot 'openless.exe')
    (Get-DefaultRegistryValue -View Registry64 -SubKey $comKey -Label "x64 COM")
    (Get-DefaultRegistryValue -View Registry32 -SubKey $comKey -Label "x86 COM")
  )
  foreach ($path in $installed) {
    $owner = (Get-Acl -LiteralPath $path).GetOwner([System.Security.Principal.SecurityIdentifier])
    if ($owner.Value -ne 'S-1-5-32-544') {
      throw "New NSIS object does not belong to the Administrators group: $path"
    }
  }
  Write-Host "[ok] Administrators own the fresh install root, executable and both registered DLLs"
}
if (-not $SkipUninstall) {
  Uninstall-OpenLess -InstallRoot $installRoot
  Assert-OpenLessImeUninstalled
}
