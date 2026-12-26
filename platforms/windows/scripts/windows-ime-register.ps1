param(
  [ValidateSet("Debug", "Release")]
  [string]$Configuration = "Release"
)

$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot "windows-ime-registration.ps1")
if (-not (Test-IsAdministrator)) { throw "Use an elevated Administrator PowerShell for TSF registration." }

# Finish both builds before changing either COM view.
$staging = Join-Path $registrationRoot ("{0:yyyyMMddHHmmss}-{1}" -f (Get-Date), $PID)
$dlls = @{}
foreach ($platform in @("x64", "Win32")) {
  $folder = if ($platform -eq "Win32") { "x86" } else { "x64" }
  $output = Join-Path $staging "$folder\$Configuration"
  & (Join-Path $PSScriptRoot "windows-ime-build.ps1") `
    -Configuration $Configuration -Platform $platform -OutputDirectory $output `
    -IntermediateDirectory (Join-Path $staging "obj\$folder\$Configuration")
  $dlls[$platform] = Join-Path $output "OpenLessIme.dll"
}
Set-DevImeRegistration $dlls
Write-Host "[ok] Registered both OpenLess IME architectures from $staging"
