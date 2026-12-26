function Get-Regsvr32ForPlatform {
  param(
    [ValidateSet("x64", "Win32")]
    [string]$Platform
  )

  if ($Platform -eq "Win32") {
    $syswow64 = Join-Path $env:WINDIR "SysWOW64\regsvr32.exe"
    if (Test-Path $syswow64) {
      return $syswow64
    }
    return (Join-Path $env:WINDIR "System32\regsvr32.exe")
  }

  $sysnative = Join-Path $env:WINDIR "Sysnative\regsvr32.exe"
  if (Test-Path $sysnative) {
    return $sysnative
  }

  return (Join-Path $env:WINDIR "System32\regsvr32.exe")
}

function Test-IsAdministrator {
  $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
  $principal = [Security.Principal.WindowsPrincipal]::new($identity)
  return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$registrationRoot = Join-Path $repoRoot "apps\desktop\target\windows-ime-register"
$legacyImeRoot = Join-Path $repoRoot "platforms\windows\ime"

# The machine COM views are authoritative even after a crash or an older
# installation. Never select a DLL from a writable JSON file or its mtime.
function Get-ImeOwner([string]$Platform) {
  $view = if ($Platform -eq "Win32") { "Registry32" } else { "Registry64" }
  $path = "Software\Classes\CLSID\{6B9F3F4F-5EE7-42D6-9C61-9F80B03A5D7D}\InprocServer32"
  $machine = [Microsoft.Win32.RegistryKey]::OpenBaseKey("LocalMachine", $view)
  try {
    $key = $machine.OpenSubKey($path, $false)
    if ($null -eq $key) { return $null }
    try {
      $owner = [string]$key.GetValue("")
      if ([string]::IsNullOrWhiteSpace($owner)) { throw "Empty $Platform IME registration" }
      return $owner
    } finally { $key.Dispose() }
  } finally { $machine.Dispose() }
}

function Test-DevImePath([string]$Platform, [string]$Dll) {
  if (-not $Dll -or -not [IO.Path]::IsPathRooted($Dll) -or $Dll.Contains('"')) { return $false }
  $path = [IO.Path]::GetFullPath($Dll)
  $folder = if ($Platform -eq 'Win32') { 'x86' } else { 'x64' }
  $owned = $path.StartsWith("$registrationRoot$([IO.Path]::DirectorySeparatorChar)", [StringComparison]::OrdinalIgnoreCase)
  if ($owned) {
    $tail = $path.Substring($registrationRoot.Length + 1).Replace('\', '/')
    if ($tail -notmatch "^\d{14}-\d+/$folder/(Debug|Release)/OpenLessIme\.dll$") { return $false }
  } elseif ($path -ne (Join-Path $legacyImeRoot "$Platform\$Configuration\OpenLessIme.dll")) {
    return $false
  }
  # Do not follow a junction from a build directory into another installation.
  while ($path -and $path -ne $repoRoot) {
    if (-not (Test-Path -LiteralPath $path)) { return $false }
    if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) { return $false }
    $path = [IO.Path]::GetDirectoryName($path)
  }
  return $path -eq $repoRoot
}

function Invoke-DevIme([string]$Platform, [string]$Dll, [switch]$Unregister) {
  if (-not (Test-DevImePath $Platform $Dll)) { throw "Missing or foreign $Platform IME: $Dll" }
  $program = Get-Regsvr32ForPlatform $Platform
  $arguments = if ($Unregister) { "/u /s `"$Dll`"" } else { "/s `"$Dll`"" }
  $process = Start-Process -FilePath $program -ArgumentList $arguments -Wait -PassThru
  if ($null -eq $process -or $process.ExitCode -ne 0) {
    throw "$Platform regsvr32 failed for $Dll (exit $($process.ExitCode))"
  }
}

function Get-DevImeOwners {
  $owners = @{}
  foreach ($platform in @("x64", "Win32")) {
    $dll = Get-ImeOwner $platform
    if (-not $dll) { continue }
    if (-not (Test-DevImePath $platform $dll)) {
      throw "Registration is missing or belongs to another installation ($platform): $dll"
    }
    $owners[$platform] = $dll
  }
  return $owners
}

function Set-DevImeRegistration($Dlls) {
  $previous = Get-DevImeOwners
  $attempted = @()
  try {
    foreach ($platform in @("x64", "Win32")) {
      $attempted = @($platform) + $attempted
      Invoke-DevIme $platform $Dlls[$platform]
    }
  } catch {
    $failure = $_
    foreach ($platform in $attempted) {
      try {
        $current = Get-ImeOwner $platform
        if ($current -and $current -ne $Dlls[$platform]) { continue }
        if ($previous[$platform]) {
          Invoke-DevIme $platform $previous[$platform]
        } elseif ($current) {
          Invoke-DevIme $platform $current -Unregister
        }
      } catch {
        Write-Warning "Rollback failed for $platform. Keep the staged DLLs for recovery. $_"
      }
    }
    throw $failure
  }
}
