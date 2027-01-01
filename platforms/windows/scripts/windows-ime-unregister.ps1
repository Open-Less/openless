param(
  [ValidateSet("Debug", "Release")]
  [string]$Configuration = "Release"
)

$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot "windows-ime-registration.ps1")
if (-not (Test-IsAdministrator)) { throw "Use an elevated Administrator PowerShell for TSF registration." }

$owners = Get-DevImeOwners
foreach ($platform in @("x64", "Win32")) {
  $dll = $owners[$platform]
  if (-not $dll) { continue }
  if ((Get-ImeOwner $platform) -ne $dll) { throw "Registration changed for $platform" }
  Invoke-DevIme $platform $dll -Unregister
  Write-Host "[ok] Unregistered $platform IME from $dll"
}
