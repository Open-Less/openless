param([string]$InstallDir = $(
    if (Test-Path -LiteralPath (Join-Path $PSScriptRoot '.openless-iced-probe.json')) { $PSScriptRoot }
    else { Join-Path $env:LOCALAPPDATA 'Programs\OpenLess-Iced-Probe' }
))
$ErrorActionPreference = 'Stop'
$product = 'OpenLess.Iced.Windows.Probe'
$InstallDir = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
$markerPath = Join-Path $InstallDir '.openless-iced-probe.json'
$exe = Join-Path $InstallDir 'openless-iced-probe.exe'
$registryPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLessIcedProbe'
if (!(Test-Path -LiteralPath $InstallDir)) { Write-Host 'Demo is already uninstalled.'; exit 0 }
if ((Get-Item -LiteralPath $InstallDir).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Installation directory must not be a link.' }
if (!(Test-Path -LiteralPath $markerPath)) { throw 'Demo ownership marker missing; no files removed.' }
$marker = Get-Content -LiteralPath $markerPath -Raw | ConvertFrom-Json
if ($marker.product -ne $product -or $marker.directory -ne $InstallDir) { throw 'Demo ownership marker mismatch; no files removed.' }
$previous = Get-ItemProperty -LiteralPath $registryPath -ErrorAction SilentlyContinue
if ($previous -and ($previous.ProbeOwner -ne $product -or $previous.InstallLocation -ne $InstallDir)) {
    throw 'Another installation owns the uninstall entry; no files removed.'
}
Get-Process -Name openless-iced-probe -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe } | ForEach-Object { $_ | Stop-Process -Force; $_.WaitForExit() }

$shell = New-Object -ComObject Shell.Application
function Get-ProbeShortcut([string]$path) {
    return $shell.NameSpace((Split-Path -Parent $path)).ParseName((Split-Path -Leaf $path)).GetLink
}
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenLess Iced Probe'
foreach ($path in @((Join-Path $menu 'OpenLess Iced Probe.lnk'),
                    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenLess Iced Probe.lnk'))) {
    if ((Test-Path -LiteralPath $path) -and (Get-ProbeShortcut $path).Path -eq $exe) {
        Remove-Item -LiteralPath $path -Force
    }
}
$uninstallShortcut = Join-Path $menu 'Uninstall OpenLess Iced Probe.lnk'
if (Test-Path -LiteralPath $uninstallShortcut) {
    $expectedArgs = '-NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $InstallDir 'uninstall.ps1') + '"'
    if ((Get-ProbeShortcut $uninstallShortcut).Arguments -eq $expectedArgs) { Remove-Item -LiteralPath $uninstallShortcut -Force }
}
if ((Test-Path -LiteralPath $menu) -and !(Get-ChildItem -LiteralPath $menu -Force)) { Remove-Item -LiteralPath $menu }
if ($previous) { Remove-Item -LiteralPath $registryPath }
foreach ($file in @('openless-iced-probe.exe','README.md','TEST-MATRIX.md','run.ps1',
        'install.ps1','uninstall.ps1','install.cmd','uninstall.cmd','source-sha.txt','exe-sha256.txt')) {
    $path = Join-Path $InstallDir $file
    if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path -Force }
}
Remove-Item -LiteralPath $markerPath -Force
if (!(Get-ChildItem -LiteralPath $InstallDir -Force)) { Remove-Item -LiteralPath $InstallDir }
else { Write-Host "Test reports or additional files were kept in: $InstallDir" }
Write-Host 'OpenLess Iced Probe uninstalled.'
